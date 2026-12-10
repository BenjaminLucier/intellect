//! Giving up on slow calls.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use intellect::{
    Agent, Assistant, Delta, DeltaSink, Embed, Error, FnTool, Message, Model, One, Request,
    Response, Retry, Thread, Timeout, ToolCall,
};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

mod common;

use common::Script;

/// A model that writes "At five." a word at a time, waiting before each word. The waits are
/// taken from the front of `waits`, in milliseconds; the last one is used again when they run
/// out.
struct Typist {
    waits: &'static [u64],
    calls: AtomicU32,
}

impl Typist {
    fn new(waits: &'static [u64]) -> Self {
        Self {
            waits,
            calls: AtomicU32::new(0),
        }
    }

    async fn wait(&self, word: usize) {
        let wait = self.waits.get(word).or(self.waits.last()).unwrap();
        sleep(Duration::from_millis(*wait)).await;
    }
}

impl Model for Typist {
    async fn complete(&self, _: &Request) -> Result<Response, Error> {
        // A call's number picks its wait, so a second attempt can be quicker than the first.
        let call = self.calls.fetch_add(1, Ordering::Relaxed);
        self.wait(call as usize).await;
        Ok(Assistant::text("At five.").into())
    }

    async fn stream(&self, _: &Request, sink: &mut impl DeltaSink) -> Result<Response, Error> {
        for (word, text) in ["At ", "five."].into_iter().enumerate() {
            self.wait(word).await;
            sink.delta(Delta::Text(text.into())).await?;
        }
        Ok(Assistant::text("At five.").into())
    }
}

impl Embed for Typist {
    async fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        self.wait(0).await;
        Ok(vec![vec![1.0]; texts.len()])
    }
}

const LIMIT: Duration = Duration::from_millis(100);

#[tokio::test(start_paused = true)]
async fn a_call_within_the_limit_goes_through() {
    let model = Timeout::new(Typist::new(&[99]), LIMIT);

    let response = model.complete(&Request::default()).await.unwrap();
    assert_eq!(response.message.text, "At five.");
    assert_eq!(model.embed(&["a"]).await.unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_call_past_the_limit_is_given_up_on_at_the_limit() {
    let model = Timeout::new(Typist::new(&[5000]), LIMIT);
    let start = Instant::now();

    let error = model.complete(&Request::default()).await.unwrap_err();

    assert!(matches!(error, Error::Timeout(limit) if limit == LIMIT));
    assert_eq!(error.to_string(), "the call took longer than 100ms");
    assert_eq!(start.elapsed(), LIMIT);
    assert!(matches!(model.embed(&["a"]).await, Err(Error::Timeout(_))));
}

#[tokio::test(start_paused = true)]
async fn a_stream_may_take_longer_than_the_limit_as_long_as_it_keeps_coming() {
    let model = Timeout::new(Typist::new(&[80, 80]), LIMIT);
    let start = Instant::now();
    let mut deltas = Vec::new();

    let response = model
        .stream(&Request::default(), &mut deltas)
        .await
        .unwrap();

    assert_eq!(response.message.text, "At five.");
    assert_eq!(deltas.len(), 2);
    assert_eq!(start.elapsed(), Duration::from_millis(160));
}

#[tokio::test(start_paused = true)]
async fn a_stream_that_stops_coming_is_given_up_on_a_limit_after_its_last_piece() {
    let model = Timeout::new(Typist::new(&[80, 5000]), LIMIT);
    let start = Instant::now();
    let mut deltas = Vec::new();

    let error = model
        .stream(&Request::default(), &mut deltas)
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Timeout(_)));
    assert_eq!(deltas, [Delta::Text("At ".into())]);
    assert_eq!(start.elapsed(), Duration::from_millis(80 + 100));
}

#[tokio::test(start_paused = true)]
async fn the_model_is_told_about_a_tool_that_ran_out_of_time() {
    let nap = || {
        FnTool::new(
            "nap",
            "Sleeps.",
            json!({"type": "object"}),
            async |_: Value| {
                sleep(Duration::from_secs(5)).await;
                Ok::<_, Error>("rested")
            },
        )
    };
    let script = || {
        Script::new([
            Assistant::calls([ToolCall::new("1", "nap", json!({}))]),
            Assistant::text("No luck."),
        ])
    };

    for set in [false, true] {
        let mut thread = Thread::new();
        thread.user("Take a nap.");
        if set {
            let tools = Timeout::new(vec![One(nap())], LIMIT);
            Agent::new(script()).tools(tools).run(&mut thread).await
        } else {
            let tool = Timeout::new(nap(), LIMIT);
            Agent::new(script()).tool(tool).run(&mut thread).await
        }
        .unwrap();

        let Message::Tool(result) = &thread.messages[2] else {
            panic!("not a tool result");
        };
        assert!(result.is_error);
        assert!(
            result.content.contains("longer than 100ms"),
            "{}",
            result.content
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_retry_outside_gives_each_attempt_the_limit_and_one_inside_shares_it() {
    // Slow the first time, quick the second.
    let waits: &[u64] = &[5000, 10];

    let each = Retry::new(Timeout::new(Typist::new(waits), LIMIT));
    assert!(each.complete(&Request::default()).await.is_ok());

    let shared = Timeout::new(Retry::new(Typist::new(waits)), LIMIT);
    assert!(matches!(
        shared.complete(&Request::default()).await,
        Err(Error::Timeout(_))
    ));
}
