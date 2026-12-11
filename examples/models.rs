//! A model of your own, a request and its reply, and a model that wraps two others.
//! Run with `cargo run --example models`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::VecDeque;
use std::sync::Mutex;

use intellect::{Assistant, Delta, Error, Message, Model, Request, Response, Usage};

// ANCHOR: script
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
        let message = reply.ok_or_else(|| Error::model("the script has no more replies"))?;
        Ok(Response {
            message,
            usage: Usage {
                input_tokens: 12,
                output_tokens: 3,
            },
        })
    }
}
// ANCHOR_END: script

// ANCHOR: fallback
/// Asks `first`, and `second` when `first` fails.
struct Fallback<A, B> {
    first: A,
    second: B,
}

impl<A: Model, B: Model> Model for Fallback<A, B> {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        match self.first.complete(request).await {
            Ok(response) => Ok(response),
            Err(_) => self.second.complete(request).await,
        }
    }
}
// ANCHOR_END: fallback

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: complete
    let model = Script::new([Assistant::text("Paris")]);
    let request = Request {
        system: "Answer in one word.".into(),
        messages: vec![Message::user("What is the capital of France?")],
        ..Request::default()
    };

    let response = model.complete(&request).await?;
    assert_eq!(response.message.text, "Paris");
    assert_eq!(response.message.tool_calls.len(), 0);
    assert_eq!(response.usage.input_tokens, 12);
    // ANCHOR_END: complete
    assert_eq!(model.requests()[0], request);

    // ANCHOR: json
    let message = Message::Assistant(response.message);
    let json = serde_json::to_string(&message).unwrap();
    println!("{json}");
    assert_eq!(json, r#"{"role":"assistant","text":"Paris"}"#);
    // ANCHOR_END: json

    // ANCHOR: stream
    let model = Script::new([Assistant::text("Paris")]);
    let mut deltas = Vec::new();
    model.stream(&request, &mut deltas).await?;
    assert_eq!(deltas, [Delta::Text("Paris".into())]);
    // ANCHOR_END: stream

    // ANCHOR: wrap
    let model = Fallback {
        first: Script::new([]),
        second: Script::new([Assistant::text("Paris")]),
    };
    let response = model.complete(&request).await?;
    assert_eq!(response.message.text, "Paris");
    // ANCHOR_END: wrap
    Ok(())
}
