//! The `Completions` client: how to set it up, and what a failed call returns. It makes no call
//! that leaves this machine. Run with `cargo run --example completions_client --features
//! completions`.

use intellect::{Agent, Completions, Embed, Error, Model, Request};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    let key = "sk-example";

    // ANCHOR: setup
    let model = Completions::new(
        "https://openrouter.ai/api/v1",
        "anthropic/claude-sonnet-5.5",
    )
    .api_key(key)
    .embedding_model("openai/text-embedding-3-small");
    let agent = Agent::new(model)
        .system("Answer in one sentence.")
        .extra("temperature", 0.2);
    // ANCHOR_END: setup
    // Building the client and the agent sends nothing; a run would.
    drop(agent);

    // ANCHOR: debug
    // ANCHOR: new
    let model = Completions::new(
        "https://openrouter.ai/api/v1",
        "anthropic/claude-sonnet-5.5",
    )
    .api_key(key);
    // ANCHOR_END: new
    assert!(!format!("{model:?}").contains(key));
    // ANCHOR_END: debug

    // ANCHOR: unreachable
    // Nothing listens on this port, so the call fails before any reply.
    let model = Completions::new("http://127.0.0.1:9", "any-model");
    let error = model.complete(&Request::default()).await.unwrap_err();
    assert!(matches!(error, Error::Model(_)));

    // Embedding needs an embedding model.
    let error = model.embed(&["text"]).await.unwrap_err();
    assert!(matches!(error, Error::Model(_)));
    // ANCHOR_END: unreachable
    Ok(())
}
