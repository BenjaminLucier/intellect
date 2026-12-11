//! Retry and Timeout: trying a failed call again, and giving up on a slow one.
//! Run with `cargo run --example retries --features tokio`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use intellect::{
    Agent, Assistant, Error, FnTool, Message, Model, Request, Response, Retry, Thread, Timeout,
    ToolCall, ToolResult,
};
use serde_json::{Value, json};
use tokio::time::Instant;

// ANCHOR: busy
/// Stands in for a provider that fails with `status` for the first `failures` calls, then
/// answers.
struct Busy {
    failures: u32,
    status: u16,
    calls: AtomicU32,
}

impl Model for Busy {
    async fn complete(&self, _: &Request) -> Result<Response, Error> {
        if self.calls.fetch_add(1, Ordering::Relaxed) < self.failures {
            return Err(Error::Status {
                status: self.status,
                message: "try again later".into(),
                retry_after: None,
            });
        }
        Ok(Assistant::text("Paris").into())
    }
}
// ANCHOR_END: busy

/// Stands in for a model that calls `search` once, then answers.
struct Searcher(AtomicU32);

impl Model for Searcher {
    async fn complete(&self, _: &Request) -> Result<Response, Error> {
        if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
            let call = ToolCall::new("call-1", "search", json!({"query": "office hours"}));
            return Ok(Assistant::calls([call]).into());
        }
        Ok(Assistant::text("The search took too long.").into())
    }
}

// The clock starts paused, so the waits below pass at once and the example runs in no time.
#[tokio::main(flavor = "current_thread", start_paused = true)]
async fn main() -> Result<(), Error> {
    let request = Request::default();

    // ANCHOR: retry
    let model = Retry::new(Busy {
        failures: 2,
        status: 503,
        calls: AtomicU32::new(0),
    });

    let start = Instant::now();
    let response = model.complete(&request).await?;

    assert_eq!(response.message.text, "Paris");
    // Two failures: a wait of one second, then of two.
    assert_eq!(start.elapsed().as_secs(), 3);
    // ANCHOR_END: retry

    // ANCHOR: bad_request
    let busy = Busy {
        failures: 2,
        status: 400,
        calls: AtomicU32::new(0),
    };
    let error = Retry::new(&busy).complete(&request).await.unwrap_err();

    assert!(matches!(error, Error::Status { status: 400, .. }));
    assert_eq!(busy.calls.load(Ordering::Relaxed), 1);
    // ANCHOR_END: bad_request

    // ANCHOR: options
    let busy = Busy {
        failures: 10,
        status: 429,
        calls: AtomicU32::new(0),
    };
    let model = Retry::new(&busy)
        .attempts(5)
        .delay(Duration::from_millis(200))
        .max_delay(Duration::from_secs(1))
        .jitter();
    let error = model.complete(&request).await.unwrap_err();

    assert!(matches!(error, Error::Status { status: 429, .. }));
    assert_eq!(busy.calls.load(Ordering::Relaxed), 5);
    // ANCHOR_END: options

    // ANCHOR: backoff
    let busy = Busy {
        failures: 10,
        status: 503,
        calls: AtomicU32::new(0),
    };
    let model = Retry::new(&busy).backoff(|| std::iter::repeat_n(Duration::from_millis(500), 2));
    model.complete(&request).await.unwrap_err();
    assert_eq!(busy.calls.load(Ordering::Relaxed), 3);
    // ANCHOR_END: backoff

    // ANCHOR: timeout
    let search = FnTool::new(
        "search",
        "Searches the web.",
        json!({"type": "object"}),
        async |_: Value| {
            tokio::time::sleep(Duration::from_secs(60)).await;
            Ok::<_, Error>("nothing found")
        },
    );
    let agent =
        Agent::new(Searcher(AtomicU32::new(0))).tool(Timeout::new(search, Duration::from_secs(10)));

    let mut thread = Thread::new();
    thread.user("When does the office open?");
    agent.run(&mut thread).await?;

    assert_eq!(
        thread.messages[2],
        Message::Tool(ToolResult::error("call-1", "the call took longer than 10s"))
    );
    // ANCHOR_END: timeout

    // ANCHOR: both
    let busy = Busy {
        failures: 1,
        status: 503,
        calls: AtomicU32::new(0),
    };
    let model = Retry::new(Timeout::new(&busy, Duration::from_secs(30)))
        .attempts(5)
        .jitter();
    assert_eq!(model.complete(&request).await?.message.text, "Paris");
    // ANCHOR_END: both
    Ok(())
}
