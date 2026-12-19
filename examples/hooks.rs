//! Hooks: watching a run, adding context to a request, refusing a call and pausing for a
//! person. Run with `cargo run --example hooks`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::VecDeque;
use std::future::{Future, ready};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use intellect::{
    Agent, Assistant, Decision, Error, FnTool, Hook, Message, Model, Outcome, Request, Response,
    Thread, Tool, ToolCall, ToolResult,
};
use serde_json::{Value, json};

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

// ANCHOR: log
/// Writes down each message a run adds, by its role.
#[derive(Default)]
struct Log(Mutex<Vec<&'static str>>);

impl<S> Hook<S> for Log {
    async fn on_message(&self, _: &Thread<S>, message: &Message) -> Result<(), Error> {
        let role = match message {
            Message::User { .. } => "user",
            Message::Assistant(_) => "assistant",
            Message::Tool(_) => "tool",
        };
        self.0.lock().unwrap().push(role);
        Ok(())
    }
}
// ANCHOR_END: log

// ANCHOR: retrieve
/// Gives the model a document with every call, without saving it in the thread.
struct Retrieve;

impl<S> Hook<S> for Retrieve {
    async fn before_model(&self, _: &mut Thread<S>, request: &mut Request) -> Result<(), Error> {
        request.add_context("document", "The office closes at five.");
        Ok(())
    }
}
// ANCHOR_END: retrieve

// ANCHOR: ready
/// Counts the model calls. It never waits, so it returns a ready future in place of being an
/// `async fn`.
#[derive(Default)]
struct Calls(AtomicUsize);

impl<S> Hook<S> for Calls {
    fn after_model(
        &self,
        _: &mut Thread<S>,
        _: &mut Response,
    ) -> impl Future<Output = Result<(), Error>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        ready(Ok(()))
    }
}
// ANCHOR_END: ready

// ANCHOR: guard
/// Refuses to delete anything, and pauses before a payment until a person approves it.
struct Guard;

/// The thread's state: the ids of the calls a person has approved.
type Approved = Vec<String>;

impl Hook<Approved> for Guard {
    async fn before_tool(
        &self,
        thread: &mut Thread<Approved>,
        call: &mut ToolCall,
    ) -> Result<Decision, Error> {
        match call.name.as_str() {
            "delete" => Ok(Decision::Refuse("deleting is not allowed".into())),
            "pay" if !thread.state.get_mut().contains(&call.id) => Ok(Decision::Pause),
            _ => Ok(Decision::Run),
        }
    }
}
// ANCHOR_END: guard

/// A tool called `name` that answers "done".
fn done<S>(name: &str) -> impl Tool<S> {
    FnTool::new(
        name,
        "Does it.",
        json!({"type": "object"}),
        async |_: Value| Ok::<_, Error>("done"),
    )
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: watch
    let model = Script::new([Assistant::text("At five.")]);
    let log = Log::default();
    let agent = Agent::new(&model)
        .system("Answer from the documents.")
        .hook(&log)
        .hook(Retrieve);

    let mut thread = Thread::new();
    thread.user("When does the office close?");
    agent.run(&mut thread).await?;

    // The run added one message: the reply.
    assert_eq!(*log.0.lock().unwrap(), ["assistant"]);
    let requests = model.requests();
    assert_eq!(
        requests[0].system,
        "Answer from the documents.\n\n<document>\nThe office closes at five.\n</document>"
    );
    // ANCHOR_END: watch

    // ANCHOR: pause
    let model = Script::new([
        Assistant::calls([
            ToolCall::new("call-1", "delete", json!({"file": "ledger.csv"})),
            ToolCall::new("call-2", "pay", json!({"amount": 40})),
        ]),
        Assistant::text("Paid; I may not delete the ledger."),
    ]);
    let agent = Agent::new(&model)
        .tool(done("delete"))
        .tool(done("pay"))
        .hook(Guard);

    let mut thread = Thread::new().with_state(Approved::new());
    thread.user("Delete the ledger and pay the invoice.");
    let outcome = agent.run(&mut thread).await?;

    let Outcome::Paused(waiting) = outcome else {
        panic!("the run pauses before the payment");
    };
    // Nothing in the batch ran, the refused call included.
    let names: Vec<&str> = waiting.iter().map(|call| call.name.as_str()).collect();
    assert_eq!(names, ["delete", "pay"]);
    assert_eq!(thread.pending_calls(), waiting);
    // The call to put to a person, found by the hook's rule.
    let approved = thread.state.get(Clone::clone);
    let to_decide: Vec<&str> = waiting
        .iter()
        .filter(|call| call.name == "pay" && !approved.contains(&call.id))
        .map(|call| call.id.as_str())
        .collect();
    assert_eq!(to_decide, ["call-2"]);
    // ANCHOR_END: pause

    // ANCHOR: resume
    // A person approves the payment, and the run goes on where it stopped.
    thread
        .state
        .update(|approved| approved.push("call-2".into()));
    let outcome = agent.run(&mut thread).await?;

    assert_eq!(
        outcome,
        Outcome::Done("Paid; I may not delete the ledger.".into())
    );
    let results: Vec<&ToolResult> = thread
        .messages
        .iter()
        .filter_map(|message| match message {
            Message::Tool(result) => Some(result),
            _ => None,
        })
        .collect();
    assert_eq!(
        results,
        [
            &ToolResult::error("call-1", "deleting is not allowed"),
            &ToolResult::ok("call-2", "done"),
        ]
    );
    // ANCHOR_END: resume

    let model = Script::new([Assistant::text("At five.")]);
    let calls = Calls::default();
    let agent = Agent::new(&model).hook(&calls);
    let mut thread = Thread::new();
    thread.user("When does the office close?");
    agent.run(&mut thread).await?;
    assert_eq!(calls.0.load(Ordering::Relaxed), 1);
    Ok(())
}
