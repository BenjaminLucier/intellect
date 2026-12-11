//! An agent as a tool of another agent.
//! Run with `cargo run --example sub_agents`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::VecDeque;
use std::sync::Mutex;

use intellect::{
    Agent, Assistant, Error, Message, Model, Request, Response, Thread, ToolCall, ToolResult,
};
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

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: sub_agent
    let researcher_model = Script::new([Assistant::text("The office closes at five.")]);
    let researcher = Agent::new(&researcher_model)
        .system("Find the answer in the handbook.")
        .into_tool("research", "Looks a question up in the staff handbook.");

    let model = Script::new([
        Assistant::calls([ToolCall::new(
            "call-1",
            "research",
            json!({"prompt": "When does the office close?"}),
        )]),
        Assistant::text("It closes at five."),
    ]);
    let agent = Agent::new(&model).tool(researcher);

    let mut thread = Thread::new();
    thread.user("Can I drop by at six?");
    let answer = agent.run(&mut thread).await?.done()?;

    assert_eq!(answer, "It closes at five.");
    assert_eq!(
        thread.messages[2],
        Message::Tool(ToolResult::ok("call-1", "The office closes at five."))
    );
    // ANCHOR_END: sub_agent

    // ANCHOR: own_thread
    let asked = &researcher_model.requests()[0];
    assert_eq!(asked.system, "Find the answer in the handbook.");
    assert_eq!(
        asked.messages,
        [Message::user("When does the office close?")]
    );
    // ANCHOR_END: own_thread

    // ANCHOR: spec
    let spec = &model.requests()[0].tools[0];
    assert_eq!(spec.name, "research");
    assert_eq!(spec.parameters["required"], json!(["prompt"]));
    // ANCHOR_END: spec
    Ok(())
}
