//! The program from Getting started: an agent with one tool, run on a stand-in for a model.
//! Run with `cargo run --example getting_started --features schemars`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::VecDeque;
use std::sync::Mutex;

use intellect::{
    Agent, Assistant, Error, Message, Model, Request, Response, Thread, ToolCall, ToolResult, tool,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

// ANCHOR: script
/// Stands in for a model: it gives the replies it was made with, in order.
struct Script(Mutex<VecDeque<Assistant>>);

impl Model for Script {
    async fn complete(&self, _: &Request) -> Result<Response, Error> {
        let reply = self.0.lock().unwrap().pop_front();
        reply
            .map(Response::from)
            .ok_or_else(|| Error::model("the script has no more replies"))
    }
}
// ANCHOR_END: script

// ANCHOR: arguments
/// The arguments of the `add` tool.
#[derive(Deserialize, JsonSchema)]
struct Add {
    /// The first number.
    a: i64,
    /// The second number.
    b: i64,
}
// ANCHOR_END: arguments

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: replies
    let model = Script(Mutex::new(VecDeque::from([
        Assistant::calls([ToolCall::new("call-1", "add", json!({"a": 2, "b": 3}))]),
        Assistant::text("2 + 3 = 5."),
    ])));
    // ANCHOR_END: replies

    // ANCHOR: run
    let add = tool("add", "Adds two whole numbers.", async |Add { a, b }| {
        Ok::<_, Error>(a + b)
    });
    let agent = Agent::new(model)
        .system("You are a careful calculator.")
        .tool(add);

    let mut thread = Thread::new();
    thread.user("What is 2 + 3?");
    let answer = agent.run(&mut thread).await?.done()?;
    println!("{answer}");
    // ANCHOR_END: run

    // ANCHOR: messages
    for message in &thread.messages {
        println!("{}", serde_json::to_string(message).unwrap());
    }
    // ANCHOR_END: messages

    assert_eq!(answer, "2 + 3 = 5.");
    assert_eq!(thread.messages.len(), 4);
    assert_eq!(
        thread.messages[2],
        Message::Tool(ToolResult::ok("call-1", "5"))
    );
    Ok(())
}
