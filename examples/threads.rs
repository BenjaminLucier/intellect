//! A thread: its messages, your own state, saving it as JSON and the calls it is waiting on.
//! Run with `cargo run --example threads`.

use intellect::{Assistant, Message, Thread, ToolCall, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::json;

// ANCHOR: state
/// What the program keeps about one conversation.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Notes {
    facts: Vec<String>,
}
// ANCHOR_END: state

fn main() {
    // ANCHOR: new
    let mut thread = Thread::with_id("support-1042").with_state(Notes::default());
    thread.user("My order hasn't arrived.");

    thread
        .state
        .update(|notes| notes.facts.push("order is late".into()));
    assert_eq!(thread.state.get(|notes| notes.facts.len()), 1);
    // ANCHOR_END: new

    // ANCHOR: json
    let json = serde_json::to_string(&thread).unwrap();
    println!("{json}");
    let loaded: Thread<Notes> = serde_json::from_str(&json).unwrap();
    assert_eq!(loaded.id, "support-1042");
    assert_eq!(loaded.messages, thread.messages);
    assert_eq!(loaded.state.into_inner().facts, ["order is late"]);
    // ANCHOR_END: json

    // ANCHOR: pending
    let lookup = ToolCall::new("call-1", "find_order", json!({"customer": "c-77"}));
    let refund = ToolCall::new("call-2", "refund", json!({"order": "o-9"}));
    thread.messages.push(Message::Assistant(Assistant::calls([
        lookup,
        refund.clone(),
    ])));
    thread.messages.push(Message::Tool(ToolResult::ok(
        "call-1",
        "order o-9, shipped",
    )));

    assert_eq!(thread.pending_calls(), [refund]);
    // ANCHOR_END: pending

    // Two threads made with `new` get different ids.
    assert_ne!(Thread::new().id, Thread::new().id);
}
