//! Streaming: a model that writes its reply in pieces, and a hook that shows them as they come.
//! Run with `cargo run --example streaming`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::sync::Mutex;

use intellect::{
    Agent, Assistant, Delta, DeltaSink, Error, Hook, Model, Request, Response, Thread,
};

// ANCHOR: model
/// Stands in for a model that streams: it writes its reply a word at a time.
struct Words(&'static str);

impl Model for Words {
    async fn complete(&self, _: &Request) -> Result<Response, Error> {
        Ok(Assistant::text(self.0).into())
    }

    async fn stream(&self, _: &Request, sink: &mut impl DeltaSink) -> Result<Response, Error> {
        for word in self.0.split_inclusive(' ') {
            sink.delta(Delta::Text(word.into())).await?;
        }
        Ok(Assistant::text(self.0).into())
    }
}
// ANCHOR_END: model

// ANCHOR: hook
/// Keeps each piece of text, as a screen would show it.
#[derive(Default)]
struct Show(Mutex<Vec<String>>);

impl<S> Hook<S> for Show {
    async fn on_delta(&self, _: &Thread<S>, delta: &Delta) -> Result<(), Error> {
        if let Delta::Text(text) = delta {
            self.0.lock().unwrap().push(text.clone());
        }
        Ok(())
    }
}
// ANCHOR_END: hook

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: run
    let show = Show::default();
    let agent = Agent::new(Words("The office closes at five."))
        .streaming()
        .hook(&show);

    let mut thread = Thread::new();
    thread.user("When does the office close?");
    let answer = agent.run(&mut thread).await?.done()?;

    let pieces = show.0.lock().unwrap().clone();
    assert_eq!(pieces, ["The ", "office ", "closes ", "at ", "five."]);
    assert_eq!(pieces.concat(), answer);
    // ANCHOR_END: run

    // ANCHOR: whole
    let show = Show::default();
    let agent = Agent::new(Words("The office closes at five.")).hook(&show);

    let mut thread = Thread::new();
    thread.user("When does the office close?");
    agent.run(&mut thread).await?;

    assert_eq!(*show.0.lock().unwrap(), ["The office closes at five."]);
    // ANCHOR_END: whole
    Ok(())
}
