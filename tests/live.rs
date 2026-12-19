//! The `OpenAI`-compatible client against a real provider. Every test is ignored unless asked for,
//! since each one costs money:
//!
//! ```sh
//! INTELLECT_LIVE_URL=https://api.anthropic.com/v1/ INTELLECT_LIVE_MODEL=claude-haiku-5-5 \
//!     INTELLECT_LIVE_KEY=... cargo nextest run --all-features --test live --run-ignored only
//! ```

use std::env;
use std::future::{Future, ready};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use intellect::{
    Agent, Completions, Delta, DropOldest, Error, Hook, Message, Model, Request, Response, Retry,
    Summarize, Thread, Timeout, tool,
};
use schemars::JsonSchema;
use serde::Deserialize;

/// The provider named by the `INTELLECT_LIVE_*` variables.
fn provider() -> Completions {
    let variable = |name: &str| env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    Completions::new(
        variable("INTELLECT_LIVE_URL"),
        variable("INTELLECT_LIVE_MODEL"),
    )
    .api_key(variable("INTELLECT_LIVE_KEY"))
}

/// An agent on the provider that can't write much.
fn agent() -> Agent<Completions> {
    Agent::new(provider()).extra("max_tokens", 2000)
}

/// Keeps the text and reasoning it is shown, each as a list of pieces.
#[derive(Default)]
struct Shown {
    text: Mutex<Vec<String>>,
    reasoning: Mutex<Vec<String>>,
}

impl<S> Hook<S> for Shown {
    fn on_delta(&self, _: &Thread<S>, delta: &Delta) -> impl Future<Output = Result<(), Error>> {
        match delta {
            Delta::Text(text) => self.text.lock().unwrap().push(text.clone()),
            Delta::Reasoning(text) => self.reasoning.lock().unwrap().push(text.clone()),
            _ => {}
        }
        ready(Ok(()))
    }
}

#[derive(Deserialize, JsonSchema)]
struct Add {
    /// The first number.
    a: i64,
    /// The second number.
    b: i64,
}

#[derive(Deserialize, JsonSchema, Debug)]
struct City {
    /// The city's name.
    name: String,
    /// The country it is in.
    country: String,
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_answers() {
    let mut thread = Thread::new();
    thread.user("Reply with the single word: pong");
    let answer = agent().run(&mut thread).await.unwrap().done().unwrap();

    assert!(answer.to_lowercase().contains("pong"), "{answer}");
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_reports_a_model_that_does_not_exist_as_a_failure_status() {
    let variable = |name: &str| env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let model = Completions::new(variable("INTELLECT_LIVE_URL"), "no-such-model-0")
        .api_key(variable("INTELLECT_LIVE_KEY"));
    let mut thread = Thread::new();
    thread.user("Reply with the single word: pong");

    let error = Agent::new(model).run(&mut thread).await.unwrap_err();

    let Error::Status {
        status, message, ..
    } = &error
    else {
        panic!("not a status error: {error:?}");
    };
    assert!((400..500).contains(status), "{status}: {message}");
    eprintln!("{error}");
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_streams_the_same_text_it_returns() {
    let shown = Shown::default();
    let mut thread = Thread::new();
    thread.user("Count from one to twenty in words, separated by commas.");
    let answer = agent()
        .hook(&shown)
        .streaming()
        .run(&mut thread)
        .await
        .unwrap()
        .done()
        .unwrap();

    let pieces = shown.text.lock().unwrap();
    assert!(pieces.len() > 1, "one piece: {pieces:?}");
    assert_eq!(pieces.concat(), answer);
    assert!(answer.contains("twenty"), "{answer}");
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_calls_a_tool() {
    for streaming in [false, true] {
        let calls = Mutex::new(0);
        let add = tool("add", "Adds two whole numbers.", async |Add { a, b }| {
            *calls.lock().unwrap() += 1;
            Ok::<_, Error>(a + b)
        });
        let agent = agent().tool(add);
        let agent = if streaming { agent.streaming() } else { agent };

        let mut thread = Thread::new();
        thread.user("Use the add tool to work out 1234 + 4321, then tell me the result.");
        let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

        assert_eq!(*calls.lock().unwrap(), 1, "streaming: {streaming}");
        assert!(answer.replace(',', "").contains("5555"), "{answer}");
    }
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_calls_two_tools_in_one_reply() {
    for streaming in [false, true] {
        let calls = Mutex::new(Vec::new());
        let add = tool("add", "Adds two whole numbers.", async |Add { a, b }| {
            calls.lock().unwrap().push((a, b));
            Ok::<_, Error>(a + b)
        });
        let agent = agent().tool(add);
        let agent = if streaming { agent.streaming() } else { agent };

        let mut thread = Thread::new();
        thread.user(
            "Work out 11 + 22 and 33 + 44 with the add tool. Call it twice in the same reply, \
             then give me both results.",
        );
        let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

        let mut calls = calls.lock().unwrap().clone();
        calls.sort_unstable();
        assert_eq!(calls, [(11, 22), (33, 44)], "streaming: {streaming}");
        assert!(answer.contains("33") && answer.contains("77"), "{answer}");
        let Message::Assistant(first) = &thread.messages[1] else {
            panic!("no reply");
        };
        eprintln!(
            "streaming {streaming}: {} calls in the first reply",
            first.tool_calls.len()
        );
    }
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_extracts_a_typed_answer() {
    let mut thread = Thread::new();
    thread.user("Which city is the Eiffel Tower in?");
    let city: City = agent().extract(&mut thread, |_| Ok(())).await.unwrap();

    assert_eq!(city.name, "Paris");
    assert_eq!(city.country, "France");
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_asks_a_sub_agent() {
    let calls = Mutex::new(0);
    let add = tool("add", "Adds two whole numbers.", async |Add { a, b }| {
        *calls.lock().unwrap() += 1;
        Ok::<_, Error>(a + b)
    });
    let calculator = agent()
        .system("You do arithmetic. Always use the add tool; never add in your head.")
        .tool(add)
        .into_tool(
            "calculator",
            "Does arithmetic. Give it the sum to work out.",
        );
    let lead = agent()
        .system("You can't do arithmetic yourself. Ask the calculator.")
        .tool(calculator);

    let mut thread = Thread::new();
    thread.user("What is 1234 + 4321?");
    let answer = lead.run(&mut thread).await.unwrap().done().unwrap();

    assert_eq!(*calls.lock().unwrap(), 1);
    assert!(answer.replace(',', "").contains("5555"), "{answer}");
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_remembers_through_a_summary_and_forgets_what_was_dropped() {
    let talk = |thread: &mut Thread| {
        thread.user("My dog is called Biscuit. Reply with: noted");
        thread
            .messages
            .push(Message::Assistant(intellect::Assistant::text("noted")));
        for filler in ["apples", "bridges", "clouds"] {
            thread.user(format!("Give me one short sentence about {filler}."));
            thread
                .messages
                .push(Message::Assistant(intellect::Assistant::text(format!(
                    "Some {filler} are large."
                ))));
        }
        thread.user("What is my dog called? If you don't know, reply with: unknown");
    };

    let mut thread = Thread::new();
    talk(&mut thread);
    let summarizing = agent().hook(Summarize::new(provider(), 6));
    let answer = summarizing.run(&mut thread).await.unwrap().done().unwrap();
    assert!(answer.contains("Biscuit"), "{answer}");
    assert!(thread.messages.len() <= 5, "{:?}", thread.messages);
    eprintln!("summary: {:?}", thread.messages[0]);

    let mut thread = Thread::new();
    talk(&mut thread);
    let dropping = agent().hook(DropOldest::new(6));
    let answer = dropping.run(&mut thread).await.unwrap().done().unwrap();
    assert!(!answer.contains("Biscuit"), "{answer}");
    assert!(thread.messages.len() <= 5, "{:?}", thread.messages);
}

/// Counts the calls made to the model inside, and gives the first of them no time at all.
struct ImpatientOnce {
    hurried: Timeout<Completions>,
    patient: Timeout<Completions>,
    calls: AtomicU32,
}

impl ImpatientOnce {
    fn new() -> Self {
        Self {
            hurried: Timeout::new(provider(), Duration::from_millis(1)),
            patient: Timeout::new(provider(), Duration::from_secs(60)),
            calls: AtomicU32::new(0),
        }
    }
}

impl Model for ImpatientOnce {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        if self.calls.fetch_add(1, Ordering::Relaxed) == 0 {
            self.hurried.complete(request).await
        } else {
            self.patient.complete(request).await
        }
    }
}

/// Counts the calls made to the model inside.
struct Counted<M>(M, AtomicU32);

impl<M: Model> Model for Counted<M> {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        self.1.fetch_add(1, Ordering::Relaxed);
        self.0.complete(request).await
    }
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_gives_up_on_a_call_that_takes_too_long() {
    for streaming in [false, true] {
        let agent = Agent::new(Timeout::new(provider(), Duration::from_millis(1)));
        let agent = if streaming { agent.streaming() } else { agent };
        let mut thread = Thread::new();
        thread.user("Reply with the single word: pong");

        let error = agent.run(&mut thread).await.unwrap_err();

        assert!(
            matches!(error, Error::Timeout(limit) if limit == Duration::from_millis(1)),
            "streaming {streaming}: {error:?}"
        );
        assert_eq!(thread.messages.len(), 1, "nothing was added");
    }
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_answers_within_a_limit_streamed_or_not() {
    for streaming in [false, true] {
        let agent =
            Agent::new(Timeout::new(provider(), Duration::from_secs(60))).extra("max_tokens", 2000);
        let agent = if streaming { agent.streaming() } else { agent };
        let mut thread = Thread::new();
        thread.user("Reply with the single word: pong");

        let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

        assert!(answer.to_lowercase().contains("pong"), "{answer}");
    }
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_tries_again_after_a_call_that_ran_out_of_time() {
    let model = ImpatientOnce::new();
    let agent =
        Agent::new(Retry::new(&model).delay(Duration::from_millis(100))).extra("max_tokens", 2000);
    let mut thread = Thread::new();
    thread.user("Reply with the single word: pong");

    let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

    assert!(answer.to_lowercase().contains("pong"), "{answer}");
    assert_eq!(model.calls.load(Ordering::Relaxed), 2);
}

#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_does_not_try_a_bad_request_again() {
    let variable = |name: &str| env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let model = Counted(
        Completions::new(variable("INTELLECT_LIVE_URL"), "no-such-model-0")
            .api_key(variable("INTELLECT_LIVE_KEY")),
        AtomicU32::new(0),
    );
    let agent = Agent::new(Retry::new(&model).delay(Duration::from_millis(100)));
    let mut thread = Thread::new();
    thread.user("Reply with the single word: pong");

    let error = agent.run(&mut thread).await.unwrap_err();

    assert!(
        matches!(error, Error::Status { status, .. } if (400..500).contains(&status)),
        "{error:?}"
    );
    assert_eq!(model.1.load(Ordering::Relaxed), 1);
}

/// Reasoning, where the provider gives it: set `INTELLECT_LIVE_REASONING` to the JSON to send as
/// the request's `reasoning` field.
#[tokio::test]
#[ignore = "calls a real provider"]
async fn it_keeps_reasoning_across_a_tool_call() {
    let Ok(reasoning) = env::var("INTELLECT_LIVE_REASONING") else {
        eprintln!("INTELLECT_LIVE_REASONING is not set; skipped");
        return;
    };
    let reasoning: serde_json::Value = serde_json::from_str(&reasoning).unwrap();

    for streaming in [false, true] {
        let shown = Shown::default();
        let add = tool("add", "Adds two whole numbers.", async |Add { a, b }| {
            Ok::<_, Error>(a + b)
        });
        let agent = agent()
            .extra("reasoning", reasoning.clone())
            .tool(add)
            .hook(&shown);
        let agent = if streaming { agent.streaming() } else { agent };

        let mut thread = Thread::new();
        thread.user(
            "Think about which two numbers below 100 are the largest primes, then add them with \
             the add tool and tell me the sum.",
        );
        let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

        assert!(answer.contains("186"), "{answer}");
        let Message::Assistant(first) = &thread.messages[1] else {
            panic!("no reply");
        };
        let kept = first.reasoning.as_ref();
        eprintln!(
            "streaming {streaming}: reasoning text {} chars, data {}, {} reasoning deltas",
            kept.map_or(0, |reasoning| reasoning.text.len()),
            kept.and_then(|reasoning| reasoning.data.as_ref())
                .map_or_else(|| "none".to_owned(), ToString::to_string),
            shown.reasoning.lock().unwrap().len(),
        );
        assert!(kept.is_some(), "no reasoning kept; streaming: {streaming}");
    }
}
