//! Trying failed calls again.

use std::future::ready;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use intellect::{
    Agent, Assistant, Delta, DeltaSink, Embed, Error, FnTool, Message, Model, One, Request,
    Response, Retry, Thread, ToolCall,
};
use serde_json::{Value, json};
use tokio::time::Instant;

mod common;

use common::Script;

/// A model that fails with `error` the first `failures` times it is called, then answers.
struct Flaky {
    failures: u32,
    calls: AtomicU32,
    error: fn() -> Error,
}

impl Flaky {
    fn new(failures: u32) -> Self {
        Self {
            failures,
            calls: AtomicU32::new(0),
            error: || Error::model("overloaded"),
        }
    }

    fn calls(&self) -> u32 {
        self.calls.load(Ordering::Relaxed)
    }

    fn next(&self) -> Result<(), Error> {
        if self.calls.fetch_add(1, Ordering::Relaxed) < self.failures {
            return Err((self.error)());
        }
        Ok(())
    }
}

impl Model for Flaky {
    fn complete(&self, _: &Request) -> impl Future<Output = Result<Response, Error>> {
        ready(self.next().map(|()| Assistant::text("At five.").into()))
    }
}

impl Embed for Flaky {
    fn embed(&self, texts: &[&str]) -> impl Future<Output = Result<Vec<Vec<f32>>, Error>> {
        ready(self.next().map(|()| vec![vec![1.0]; texts.len()]))
    }
}

/// A model whose stream gives one piece and then fails, every time.
struct Broken(AtomicU32);

impl Model for Broken {
    fn complete(&self, _: &Request) -> impl Future<Output = Result<Response, Error>> {
        ready(Err(Error::model("not used")))
    }

    async fn stream(&self, _: &Request, sink: &mut impl DeltaSink) -> Result<Response, Error> {
        self.0.fetch_add(1, Ordering::Relaxed);
        sink.delta(Delta::Text("At ".into())).await?;
        Err(Error::model("the connection dropped"))
    }
}

#[tokio::test(start_paused = true)]
async fn a_failed_call_is_made_again_after_a_wait_that_doubles() {
    let model = Flaky::new(2);
    let start = Instant::now();

    let response = Retry::new(&model)
        .complete(&Request::default())
        .await
        .unwrap();

    assert_eq!(response.message.text, "At five.");
    assert_eq!(model.calls(), 3);
    assert_eq!(start.elapsed(), Duration::from_secs(1 + 2));
}

#[tokio::test(start_paused = true)]
async fn the_last_error_comes_back_when_every_attempt_fails() {
    let model = Flaky::new(u32::MAX);

    let error = Retry::new(&model)
        .attempts(4)
        .complete(&Request::default())
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Model(_)));
    assert_eq!(model.calls(), 4);
}

#[tokio::test(start_paused = true)]
async fn the_wait_starts_at_the_delay_and_stops_growing_at_the_longest() {
    let model = Flaky::new(4);
    let start = Instant::now();

    Retry::new(&model)
        .attempts(5)
        .delay(Duration::from_millis(100))
        .max_delay(Duration::from_millis(250))
        .complete(&Request::default())
        .await
        .unwrap();

    assert_eq!(
        start.elapsed(),
        Duration::from_millis(100 + 200 + 250 + 250)
    );
}

#[tokio::test(start_paused = true)]
async fn a_busy_server_is_tried_again_and_a_bad_request_is_not() {
    fn status(status: u16) -> Error {
        Error::Status {
            status,
            message: String::new(),
            retry_after: None,
        }
    }
    let tried_again = async |error: fn() -> Error| {
        let model = Flaky {
            error,
            ..Flaky::new(1)
        };
        let result = Retry::new(&model).complete(&Request::default()).await;
        assert_eq!(result.is_ok(), model.calls() == 2);
        result.is_ok()
    };

    assert!(tried_again(|| status(408)).await);
    assert!(tried_again(|| status(429)).await);
    assert!(tried_again(|| status(500)).await);
    assert!(tried_again(|| status(503)).await);
    assert!(!tried_again(|| status(400)).await);
    assert!(!tried_again(|| status(401)).await);
    assert!(!tried_again(|| status(404)).await);
    assert!(!tried_again(|| status(422)).await);
}

#[tokio::test(start_paused = true)]
async fn the_wait_is_at_least_as_long_as_the_server_asked_for() {
    fn busy(seconds: u64) -> Error {
        Error::Status {
            status: 429,
            message: String::new(),
            retry_after: Some(Duration::from_secs(seconds)),
        }
    }

    // Longer than the one second the backoff would wait.
    let model = Flaky {
        error: || busy(7),
        ..Flaky::new(1)
    };
    let start = Instant::now();
    Retry::new(&model)
        .complete(&Request::default())
        .await
        .unwrap();
    assert_eq!(start.elapsed(), Duration::from_secs(7));

    // Shorter than it: the backoff's own wait stands.
    let model = Flaky {
        error: || busy(0),
        ..Flaky::new(1)
    };
    let start = Instant::now();
    Retry::new(&model)
        .complete(&Request::default())
        .await
        .unwrap();
    assert_eq!(start.elapsed(), Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn jitter_shortens_each_wait_by_up_to_half() {
    let mut waited = Vec::new();
    for _ in 0..20 {
        let model = Flaky::new(2);
        let start = Instant::now();
        Retry::new(&model)
            .jitter()
            .complete(&Request::default())
            .await
            .unwrap();
        waited.push(start.elapsed());
    }

    // Without jitter the waits are 1s and 2s.
    let (least, most) = (Duration::from_millis(1500), Duration::from_secs(3));
    assert!(
        waited.iter().all(|wait| (least..most).contains(wait)),
        "{waited:?}"
    );
    waited.dedup();
    assert!(waited.len() > 1, "every wait was the same: {waited:?}");
}

#[tokio::test(start_paused = true)]
async fn another_backoff_sets_the_waits_and_how_many_attempts_there_are() {
    let waits = || [30, 10, 20].into_iter().map(Duration::from_millis);

    let model = Flaky::new(3);
    let start = Instant::now();
    Retry::new(&model)
        .backoff(waits)
        .complete(&Request::default())
        .await
        .unwrap();
    assert_eq!(model.calls(), 4);
    assert_eq!(start.elapsed(), Duration::from_millis(60));

    // The waits start over for each call, and a call fails when it has used them up.
    let model = Flaky::new(u32::MAX);
    let retry = Retry::new(&model).backoff(waits);
    assert!(retry.complete(&Request::default()).await.is_err());
    assert!(retry.complete(&Request::default()).await.is_err());
    assert_eq!(model.calls(), 8);
}

#[tokio::test(start_paused = true)]
async fn the_backoffs_of_backon_fit() {
    use backon::{BackoffBuilder, FibonacciBuilder};

    let model = Flaky::new(4);
    let start = Instant::now();
    Retry::new(&model)
        .backoff(|| {
            FibonacciBuilder::default()
                .with_min_delay(Duration::from_millis(100))
                .with_max_times(4)
                .build()
        })
        .complete(&Request::default())
        .await
        .unwrap();

    assert_eq!(model.calls(), 5);
    assert_eq!(
        start.elapsed(),
        Duration::from_millis(100 + 100 + 200 + 300)
    );
}

#[tokio::test(start_paused = true)]
async fn only_the_errors_asked_for_are_tried_again() {
    let model = Flaky::new(1);
    let error = Retry::new(&model)
        .when(|error| !matches!(error, Error::Model(_)))
        .complete(&Request::default())
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Model(_)));
    assert_eq!(model.calls(), 1);

    // A hook's error is a decision to stop, so the default leaves it alone.
    let model = Flaky {
        error: || Error::hook("stop"),
        ..Flaky::new(1)
    };
    let error = Retry::new(&model)
        .complete(&Request::default())
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Hook(_)));
    assert_eq!(model.calls(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_stream_is_tried_again_only_while_nothing_has_been_handed_on() {
    let model = Flaky::new(1);
    let mut deltas = Vec::new();
    Retry::new(&model)
        .stream(&Request::default(), &mut deltas)
        .await
        .unwrap();
    assert_eq!(deltas, [Delta::Text("At five.".into())]);
    assert_eq!(model.calls(), 2);

    let model = Broken(AtomicU32::new(0));
    let mut deltas = Vec::new();
    let error = Retry::new(&model)
        .stream(&Request::default(), &mut deltas)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Model(_)));
    assert_eq!(deltas, [Delta::Text("At ".into())]);
    assert_eq!(model.0.load(Ordering::Relaxed), 1);
}

#[tokio::test(start_paused = true)]
async fn embedding_is_tried_again() {
    let model = Flaky::new(1);

    let vectors = Retry::new(&model).embed(&["a", "b"]).await.unwrap();

    assert_eq!(vectors.len(), 2);
    assert_eq!(model.calls(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_retried_tool_fails_out_of_the_models_sight() {
    let calls = AtomicU32::new(0);
    let lookup = || {
        FnTool::new(
            "lookup",
            "Looks up the hours.",
            json!({"type": "object"}),
            async |_: Value| {
                if calls.fetch_add(1, Ordering::Relaxed).is_multiple_of(2) {
                    return Err(Error::tool("the database was busy"));
                }
                Ok("Open until five.")
            },
        )
    };
    let script = || {
        Script::new([
            Assistant::calls([ToolCall::new("1", "lookup", json!({}))]),
            Assistant::text("At five."),
        ])
    };
    let result = |thread: &Thread| match &thread.messages[2] {
        Message::Tool(result) => result.clone(),
        other => panic!("not a tool result: {other:?}"),
    };

    // One tool, wrapped on its own.
    let mut thread = Thread::new();
    thread.user("When does the office close?");
    Agent::new(script())
        .tool(Retry::new(lookup()))
        .run(&mut thread)
        .await
        .unwrap();
    assert_eq!(result(&thread).content, "Open until five.");
    assert!(!result(&thread).is_error);
    assert_eq!(calls.swap(0, Ordering::Relaxed), 2);

    // A whole set, wrapped together.
    let mut thread = Thread::new();
    thread.user("When does the office close?");
    Agent::new(script())
        .tools(Retry::new(vec![One(lookup())]))
        .run(&mut thread)
        .await
        .unwrap();
    assert!(!result(&thread).is_error);
    assert_eq!(calls.swap(0, Ordering::Relaxed), 2);

    // Without a retry the model is told.
    let mut thread = Thread::new();
    thread.user("When does the office close?");
    Agent::new(script())
        .tool(lookup())
        .run(&mut thread)
        .await
        .unwrap();
    assert!(result(&thread).is_error);
}

#[test]
fn a_run_with_retries_and_timeouts_is_send() {
    fn assert_send<T: Send>(_: &T) {}

    let model = Flaky::new(0);
    let echo = FnTool::new(
        "echo",
        "Says it back.",
        json!({"type": "object"}),
        async |arguments: Value| Ok::<_, Error>(arguments),
    );
    let limit = Duration::from_secs(1);
    let waits = || std::iter::repeat_n(limit, 2);
    let agent = Agent::new(Retry::new(intellect::Timeout::new(&model, limit)).backoff(waits))
        .tool(Retry::new(intellect::Timeout::new(echo, limit)))
        .streaming();
    let mut thread = Thread::new();

    assert_send(&agent.run(&mut thread));
}
