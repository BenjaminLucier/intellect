//! Saving threads, to a store and as JSON.

mod common;

use common::{Script, call};
use intellect::{Agent, Assistant, Error, FnTool, MemoryStore, Store, Thread};
use serde_json::{Value, json};

#[tokio::test]
async fn a_run_saves_the_thread_and_its_state() {
    let store = MemoryStore::new();
    let model = Script::new([
        Assistant::calls([call("1", "noop", json!({}))]),
        Assistant::text("done"),
    ]);
    let noop = FnTool::new(
        "noop",
        "Does nothing.",
        json!({"type": "object"}),
        async |_: Value| Ok::<_, Error>(""),
    );
    let agent = Agent::new(&model).tool(noop).store(&store);

    let mut thread = Thread::with_id("t1").with_state(7_u32);
    thread.user("Go.");
    agent.run(&mut thread).await.unwrap();

    let saved = store
        .load("t1")
        .await
        .unwrap()
        .expect("the thread was saved");
    assert_eq!(saved.messages, thread.messages);
    assert_eq!(saved.messages.len(), 4);
    assert_eq!(saved.state.get(|state| *state), 7);
    assert!(Store::<u32>::load(&store, "t2").await.unwrap().is_none());
}

#[tokio::test]
async fn a_thread_reads_back_from_json_as_it_was() {
    let model = Script::new([
        Assistant::calls([call("1", "noop", json!({"a": 1}))]),
        Assistant::text("done"),
    ]);
    let noop = FnTool::new(
        "noop",
        "Does nothing.",
        json!({"type": "object"}),
        async |_: Value| Err::<String, _>("it broke"),
    );
    let agent = Agent::new(&model).tool(noop);
    let mut thread = Thread::with_id("t1").with_state(vec!["a".to_owned()]);
    thread.user("Go.");
    agent.run(&mut thread).await.unwrap();

    let json = serde_json::to_string(&thread).unwrap();
    let read: Thread<Vec<String>> = serde_json::from_str(&json).unwrap();

    assert_eq!(read.id, "t1");
    assert_eq!(read.messages, thread.messages);
    assert_eq!(read.state.into_inner(), ["a"]);
}
