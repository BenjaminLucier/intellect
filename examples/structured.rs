//! Structured answers: the model is told the shape of a type and its answer is read into one.
//! Run with `cargo run --example structured --features schemars`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::VecDeque;
use std::sync::Mutex;

use intellect::{Agent, Assistant, Error, Message, Model, Request, Response, Thread};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

/// Stands in for a model: it gives the replies it was made with, in order, and keeps the
/// requests it was sent.
struct Script {
    replies: Mutex<VecDeque<Assistant>>,
    requests: Mutex<Vec<Request>>,
}

impl Script {
    fn new(replies: impl IntoIterator<Item = Assistant>) -> Self {
        Self {
            replies: Mutex::new(replies.into_iter().collect()),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }
}

impl Model for Script {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        self.requests.lock().unwrap().push(request.clone());
        let reply = self.replies.lock().unwrap().pop_front();
        reply
            .map(Response::from)
            .ok_or_else(|| Error::model("the script has no more replies"))
    }
}

// ANCHOR: type
/// A meeting, as far as the text says.
#[derive(Debug, Deserialize, JsonSchema)]
struct Meeting {
    /// What the meeting is about.
    topic: String,
    /// The day, as YYYY-MM-DD.
    day: String,
    /// Where it is, when the text says.
    room: Option<String>,
}
// ANCHOR_END: type

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: extract
    let model = Script::new([Assistant::text(
        r#"{"topic": "budget review", "day": "2026-12-14", "room": null}"#,
    )]);
    let agent = Agent::new(&model).system("Report the meeting the text describes.");

    let mut thread = Thread::new();
    thread.user("Budget review moved to Monday the 14th of December 2026.");
    let meeting: Meeting = agent.extract(&mut thread, |_| Ok(())).await?;

    assert_eq!(meeting.topic, "budget review");
    assert_eq!(meeting.day, "2026-12-14");
    assert_eq!(meeting.room, None);
    // ANCHOR_END: extract

    // ANCHOR: schema
    let output = model.requests()[0].output.clone().unwrap();
    assert_eq!(output.name, "output");
    assert_eq!(output.schema["required"], json!(["day", "room", "topic"]));
    assert_eq!(output.schema["additionalProperties"], false);
    // ANCHOR_END: schema
    println!("{:#}", output.schema);

    // ANCHOR: extract_with
    let model = Script::new([Assistant::text("[3, 1, 2]")]);
    let mut thread = Thread::new();
    thread.user("Rank the three drafts.");
    let schema = json!({"type": "array", "items": {"type": "integer"}});
    let ranks: Vec<u32> = Agent::new(&model)
        .extract_with(&mut thread, schema, |_| Ok(()))
        .await?;
    assert_eq!(ranks, [3, 1, 2]);
    // ANCHOR_END: extract_with

    // ANCHOR: check
    let model = Script::new([
        Assistant::text(r#"{"topic": "budget review", "day": "Monday", "room": null}"#),
        Assistant::text(r#"{"topic": "budget review", "day": "2026-12-14", "room": null}"#),
    ]);
    let mut thread = Thread::new();
    thread.user("Budget review moved to Monday the 14th of December 2026.");
    let meeting: Meeting = Agent::new(&model)
        .extract(&mut thread, |meeting: &Meeting| {
            let digits = meeting.day.bytes().filter(u8::is_ascii_digit).count();
            if digits == 8 && meeting.day.len() == 10 {
                Ok(())
            } else {
                Err(format!("\"{}\" isn't a day as YYYY-MM-DD", meeting.day))
            }
        })
        .await?;

    assert_eq!(meeting.day, "2026-12-14");
    // The problem went to the model as a user message, between its two answers.
    assert_eq!(
        thread.messages[2],
        Message::user(
            "Your answer was not accepted: \"Monday\" isn't a day as YYYY-MM-DD\n\
             Answer again, in full."
        )
    );
    // ANCHOR_END: check

    // ANCHOR: wrong_shape
    let model = Script::new([Assistant::text("It's on Monday.")]);
    let mut thread = Thread::new();
    thread.user("When is the budget review?");
    let error = Agent::new(&model)
        .max_reasks(0)
        .extract::<_, Meeting, _>(&mut thread, |_| Ok(()))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Json(_)));
    // ANCHOR_END: wrong_shape
    Ok(())
}
