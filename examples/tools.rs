//! Tools: one written by hand, one made from a closure, and what the model reads when a call
//! fails. Run with `cargo run --example tools --features schemars`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::VecDeque;
use std::sync::Mutex;

use intellect::{
    Agent, Assistant, Context, Error, FnTool, Message, Model, Request, Response, Thread, Tool,
    ToolCall, ToolResult, ToolSpec, tool,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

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

// ANCHOR: count
/// Counts its own calls in the thread's state.
struct Count;

impl Tool<u32> for Count {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            "count",
            "Adds one to the counter and returns it.",
            json!({"type": "object"}),
        )
    }

    async fn call(&self, context: &Context<'_, u32>, _: Value) -> Result<String, Error> {
        let count = context.state.update(|count| {
            *count += 1;
            *count
        });
        Ok(count.to_string())
    }
}
// ANCHOR_END: count

// ANCHOR: weather_arguments
/// The arguments of the `weather` tool.
#[derive(Deserialize, JsonSchema)]
struct Weather {
    /// The city, in English.
    city: String,
}
// ANCHOR_END: weather_arguments

/// The results the thread holds, in order.
fn results<S>(thread: &Thread<S>) -> Vec<ToolResult> {
    thread
        .messages
        .iter()
        .filter_map(|message| match message {
            Message::Tool(result) => Some(result.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: state
    let model = Script::new([
        Assistant::calls([
            ToolCall::new("call-1", "count", json!({})),
            ToolCall::new("call-2", "count", json!({})),
        ]),
        Assistant::text("Counted twice."),
    ]);
    let agent = Agent::new(model).tool(Count);

    let mut thread = Thread::new().with_state(0_u32);
    thread.user("Count twice.");
    agent.run(&mut thread).await?;

    assert_eq!(thread.state.get(|count| *count), 2);
    // ANCHOR_END: state

    // ANCHOR: fn_tool
    let shout = FnTool::new(
        "shout",
        "Returns the text in capitals.",
        json!({
            "type": "object",
            "properties": {"text": {"type": "string"}},
            "required": ["text"]
        }),
        async |arguments: Value| {
            let text = arguments["text"].as_str().ok_or("no text was given")?;
            Ok::<_, &str>(text.to_uppercase())
        },
    );
    // ANCHOR_END: fn_tool
    let _ = Tool::<()>::spec(&shout);

    // ANCHOR: tool_fn
    let weather = tool(
        "weather",
        "Gives today's weather in a city.",
        async |Weather { city }| match city.as_str() {
            "Paris" => Ok(json!({"sky": "clear", "celsius": 21})),
            _ => Err(format!("no forecast for {city}")),
        },
    );

    let spec = Tool::<()>::spec(&weather);
    assert_eq!(spec.parameters["required"], json!(["city"]));
    assert_eq!(
        spec.parameters["properties"]["city"]["description"],
        "The city, in English."
    );
    // ANCHOR_END: tool_fn

    // ANCHOR: failures
    let model = Script::new([
        Assistant::calls([
            ToolCall::new("call-1", "weather", json!({"city": "Paris"})),
            ToolCall::new("call-2", "weather", json!({"city": "Atlantis"})),
            ToolCall::new("call-3", "weather", json!({"town": "Paris"})),
            ToolCall::new("call-4", "forecast", json!({"city": "Paris"})),
        ]),
        Assistant::text("Clear in Paris; I couldn't find the rest."),
    ]);
    let agent = Agent::new(model).tool(weather).tool(shout);

    let mut thread = Thread::new();
    thread.user("What's the weather in Paris and Atlantis?");
    agent.run(&mut thread).await?;
    // ANCHOR_END: failures

    let results = results(&thread);
    for result in &results {
        println!(
            "{}: {} (error: {})",
            result.call_id, result.content, result.is_error
        );
    }
    assert_eq!(
        results[0],
        ToolResult::ok("call-1", r#"{"celsius":21,"sky":"clear"}"#)
    );
    assert_eq!(
        results[1],
        ToolResult::error("call-2", "the tool failed: no forecast for Atlantis")
    );
    assert!(results[2].is_error);
    assert!(
        results[2]
            .content
            .starts_with("the JSON did not fit the type asked for: ")
    );
    assert_eq!(
        results[3],
        ToolResult::error("call-4", r#"no tool is called "forecast""#)
    );
    Ok(())
}
