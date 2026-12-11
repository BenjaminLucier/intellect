//! The `#[tool]` attribute: tools from functions.
//! Run with `cargo run --example tool_attribute --features macros`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::VecDeque;
use std::sync::Mutex;

use intellect::{
    Agent, Assistant, Context, Error, Model, Request, Response, Thread, Tool, ToolCall, tool,
};
use serde_json::json;

/// Stands in for a model: it gives the replies it was made with, in order.
struct Script(Mutex<VecDeque<Assistant>>);

impl Script {
    fn new(replies: impl IntoIterator<Item = Assistant>) -> Self {
        Self(Mutex::new(replies.into_iter().collect()))
    }
}

impl Model for Script {
    async fn complete(&self, _: &Request) -> Result<Response, Error> {
        let reply = self.0.lock().unwrap().pop_front();
        reply
            .map(Response::from)
            .ok_or_else(|| Error::model("the script has no more replies"))
    }
}

// ANCHOR: add
/// Adds two whole numbers.
#[tool]
fn add(
    /// The first number.
    a: i64,
    /// The second number.
    b: i64,
) -> i64 {
    a + b
}
// ANCHOR_END: add

// ANCHOR: total
/// Adds to the running total and returns it.
#[tool(name = "add_to_total", sequential)]
fn running_total(
    context: &Context<'_, i64>,
    /// How much to add.
    amount: i64,
) -> i64 {
    context.state.update(|sum| {
        *sum += amount;
        *sum
    })
}
// ANCHOR_END: total

// ANCHOR: greet
/// Greets someone by name.
#[tool]
fn greet(
    /// Who to greet.
    name: String,
    /// A title to put before the name, such as "Dr".
    title: Option<String>,
) -> Result<String, String> {
    if name.is_empty() {
        return Err("the name is empty".into());
    }
    Ok(match title {
        Some(title) => format!("Hello, {title} {name}!"),
        None => format!("Hello, {name}!"),
    })
}
// ANCHOR_END: greet

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: spec
    let spec = Tool::<()>::spec(&AddTool);
    assert_eq!(spec.name, "add");
    assert_eq!(spec.description, "Adds two whole numbers.");
    assert_eq!(
        spec.parameters["properties"]["a"]["description"],
        "The first number."
    );
    assert_eq!(spec.parameters["required"], json!(["a", "b"]));
    // ANCHOR_END: spec

    // ANCHOR: call
    // The function is still there, and its name is free for a binding.
    assert_eq!(add(2, 3), 5);
    let add = add(4, 5);
    assert_eq!(add, 9);
    // ANCHOR_END: call

    let spec = Tool::<i64>::spec(&RunningTotalTool);
    assert_eq!(spec.name, "add_to_total");
    assert!(spec.sequential);
    let spec = Tool::<()>::spec(&GreetTool);
    assert_eq!(spec.parameters["required"], json!(["name"]));

    // ANCHOR: run
    let model = Script::new([
        Assistant::calls([
            ToolCall::new("call-1", "add_to_total", json!({"amount": 5})),
            ToolCall::new("call-2", "add_to_total", json!({"amount": 7})),
        ]),
        Assistant::text("The total is 12."),
    ]);
    let agent = Agent::new(model)
        .tool(AddTool)
        .tool(RunningTotalTool)
        .tool(GreetTool);

    let mut thread = Thread::new().with_state(0_i64);
    thread.user("Add 5, then 7.");
    agent.run(&mut thread).await?;

    assert_eq!(thread.state.get(|sum| *sum), 12);
    // ANCHOR_END: run
    Ok(())
}
