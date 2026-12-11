//! The agent's loop: what each request holds, how a run ends, and the step limit.
//! Run with `cargo run --example agent_loop`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::VecDeque;
use std::sync::Mutex;

use intellect::{
    Agent, Assistant, Error, FnTool, Message, Model, Outcome, Request, Response, Thread, ToolCall,
};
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

#[derive(Deserialize)]
struct Add {
    a: i64,
    b: i64,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let add = || {
        FnTool::new(
            "add",
            "Adds two whole numbers.",
            json!({
                "type": "object",
                "properties": {"a": {"type": "integer"}, "b": {"type": "integer"}},
                "required": ["a", "b"]
            }),
            async |Add { a, b }| Ok::<_, Error>(a + b),
        )
    };

    // ANCHOR: run
    let model = Script::new([
        Assistant::calls([ToolCall::new("call-1", "add", json!({"a": 2, "b": 3}))]),
        Assistant::text("5"),
    ]);
    let agent = Agent::new(&model)
        .system("You are a careful calculator.")
        .extra("temperature", 0.0)
        .tool(add());

    let mut thread = Thread::new();
    thread.user("What is 2 + 3?");
    let outcome = agent.run(&mut thread).await?;

    assert_eq!(outcome, Outcome::Done("5".into()));
    assert_eq!(thread.messages.len(), 4);
    // ANCHOR_END: run

    // ANCHOR: requests
    let requests = model.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].system, "You are a careful calculator.");
    assert_eq!(requests[0].tools[0].name, "add");
    assert_eq!(requests[0].extra["temperature"], 0.0);
    assert_eq!(requests[0].messages.len(), 1);
    // The second call sees the tool call and its result.
    assert_eq!(requests[1].messages.len(), 3);
    // ANCHOR_END: requests

    // ANCHOR: limit
    let again = || Assistant::calls([ToolCall::new("call-1", "add", json!({"a": 1, "b": 1}))]);
    let model = Script::new([again(), again(), again()]);
    let agent = Agent::new(&model).tool(add()).max_steps(2);

    let mut thread = Thread::new();
    thread.user("Keep adding.");
    let outcome = agent.run(&mut thread).await?;

    assert_eq!(outcome, Outcome::StepLimit(2));
    assert!(matches!(outcome.done(), Err(Error::StepLimit(2))));
    // ANCHOR_END: limit
    assert!(
        thread.pending_calls().is_empty(),
        "the last calls were run before the run ended"
    );
    assert!(matches!(thread.messages.last(), Some(Message::Tool(_))));

    // ANCHOR: failure
    let model = Script::new([]);
    let mut thread = Thread::new();
    thread.user("Hello?");
    let error = Agent::new(&model).run(&mut thread).await.unwrap_err();
    assert!(matches!(error, Error::Model(_)));
    // ANCHOR_END: failure
    Ok(())
}
