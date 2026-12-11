//! Saving threads: the in-memory store, the agent that saves as it runs, and a store of your own.
//! Run with `cargo run --example stores`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::HashMap;
use std::sync::Mutex;

use intellect::{Agent, Assistant, Error, MemoryStore, Model, Request, Response, Store, Thread};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Stands in for a model: it answers with how many messages it was sent.
struct Counter;

impl Model for Counter {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        let count = request.messages.len();
        Ok(Assistant::text(format!("{count} messages so far.")).into())
    }
}

// ANCHOR: json_store
/// Keeps each thread as a JSON text, as a database column or a file would.
#[derive(Default)]
struct JsonStore(Mutex<HashMap<String, String>>);

impl<S: Serialize + DeserializeOwned> Store<S> for JsonStore {
    async fn load(&self, id: &str) -> Result<Option<Thread<S>>, Error> {
        let texts = self.0.lock().unwrap();
        let Some(text) = texts.get(id) else {
            return Ok(None);
        };
        serde_json::from_str(text).map(Some).map_err(Error::store)
    }

    async fn save(&self, thread: &Thread<S>) -> Result<(), Error> {
        let text = serde_json::to_string(thread).map_err(Error::store)?;
        self.0.lock().unwrap().insert(thread.id.clone(), text);
        Ok(())
    }
}
// ANCHOR_END: json_store

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: memory
    let store = MemoryStore::new();
    let agent = Agent::new(Counter).store(&store);

    let mut thread = Thread::with_id("chat-1");
    thread.user("Hello.");
    agent.run(&mut thread).await?;
    drop(thread);

    // Later, perhaps for the person's next message:
    let mut thread = store.load("chat-1").await?.expect("it was saved");
    assert_eq!(thread.messages.len(), 2);
    thread.user("Are you still there?");
    let answer = agent.run(&mut thread).await?.done()?;
    assert_eq!(answer, "3 messages so far.");
    // ANCHOR_END: memory
    assert_eq!(store.load("chat-1").await?.unwrap().messages.len(), 4);

    // ANCHOR: own
    let store = JsonStore::default();
    let agent = Agent::new(Counter).store(&store);

    let mut thread = Thread::with_id("chat-2").with_state(vec!["likes tea".to_owned()]);
    thread.user("Hello.");
    agent.run(&mut thread).await?;

    let loaded: Thread<Vec<String>> = store.load("chat-2").await?.expect("it was saved");
    assert_eq!(loaded.messages.len(), 2);
    assert_eq!(loaded.state.into_inner(), ["likes tea"]);
    // ANCHOR_END: own
    assert!(Store::<()>::load(&store, "chat-3").await?.is_none());
    Ok(())
}
