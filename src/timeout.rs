use std::future::poll_fn;
use std::pin::pin;
use std::sync::{Mutex, PoisonError};
use std::task::Poll;
use std::time::Duration;

use serde_json::Value;
use tokio::time::{Instant, sleep_until, timeout};

use crate::{
    Context, Delta, DeltaSink, Embed, Error, Model, Request, Response, Tool, ToolSpec, Tools,
};

/// Gives up on a call that takes too long, with [`Error::Timeout`].
///
/// It wraps a [`Model`], an [`Embed`], a [`Tool`] or a set of [`Tools`], and is one itself. The
/// call is dropped where it stands, so whatever it was waiting for is let go of. It needs a
/// Tokio runtime to keep time on.
///
/// For a streamed reply the limit is on the wait for the next piece, not on the whole reply: a
/// long answer that keeps coming is never cut off.
///
/// A tool that runs out of time is, like any failed tool, something the model is told about.
/// Put a [`Retry`](crate::Retry) around a `Timeout` to give each attempt its own limit, or a
/// `Timeout` around a `Retry` to limit all the attempts together.
///
/// ```
/// use std::time::Duration;
///
/// use intellect::{Agent, Error, FnTool, Model, Timeout, Tools};
/// use serde_json::{Value, json};
///
/// fn agent(model: impl Model) -> Agent<impl Model, impl Tools> {
///     let search = FnTool::new(
///         "search",
///         "Searches the web.",
///         json!({"type": "object"}),
///         async |_: Value| Ok::<_, Error>("nothing found"),
///     );
///     Agent::new(Timeout::new(model, Duration::from_secs(60)))
///         .tool(Timeout::new(search, Duration::from_secs(10)))
/// }
/// ```
#[derive(Debug, Clone)]
#[must_use]
pub struct Timeout<T> {
    inner: T,
    limit: Duration,
}

impl<T> Timeout<T> {
    /// Wraps `inner`, whose calls get `limit` each.
    pub fn new(inner: T, limit: Duration) -> Self {
        Self { inner, limit }
    }

    async fn within<R>(&self, call: impl Future<Output = R>) -> Result<R, Error> {
        timeout(self.limit, call)
            .await
            .map_err(|_| Error::Timeout(self.limit))
    }
}

impl<M: Model> Model for Timeout<M> {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        self.within(self.inner.complete(request)).await?
    }

    async fn stream(
        &self,
        request: &Request,
        sink: &mut impl DeltaSink,
    ) -> Result<Response, Error> {
        // When the last piece came. The sink writes it and the wait below reads it.
        let last = Mutex::new(Instant::now());
        let mut sink = Timed { sink, last: &last };
        let mut call = pin!(self.inner.stream(request, &mut sink));
        let mut wait = pin!(sleep_until(Instant::now() + self.limit));

        poll_fn(|context| {
            if let Poll::Ready(result) = call.as_mut().poll(context) {
                return Poll::Ready(result);
            }
            // The wait may be over only because it was set before the last piece came.
            while wait.as_mut().poll(context).is_ready() {
                let end = *last.lock().unwrap_or_else(PoisonError::into_inner) + self.limit;
                if end <= Instant::now() {
                    return Poll::Ready(Err(Error::Timeout(self.limit)));
                }
                wait.as_mut().reset(end);
            }
            Poll::Pending
        })
        .await
    }
}

/// A sink that notes when each piece came, once the piece has been taken.
struct Timed<'a, D> {
    sink: &'a mut D,
    last: &'a Mutex<Instant>,
}

impl<D: DeltaSink> DeltaSink for Timed<'_, D> {
    async fn delta(&mut self, delta: Delta) -> Result<(), Error> {
        let result = self.sink.delta(delta).await;
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        result
    }
}

impl<E: Embed> Embed for Timeout<E> {
    async fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        self.within(self.inner.embed(texts)).await?
    }
}

impl<S, T: Tool<S>> Tool<S> for Timeout<T> {
    fn spec(&self) -> ToolSpec {
        self.inner.spec()
    }

    async fn call(&self, context: &Context<'_, S>, arguments: Value) -> Result<String, Error> {
        self.within(self.inner.call(context, arguments)).await?
    }
}

impl<S, T: Tools<S>> Tools<S> for Timeout<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        self.inner.specs()
    }

    async fn call(
        &self,
        context: &Context<'_, S>,
        name: &str,
        arguments: &Value,
    ) -> Option<Result<String, Error>> {
        match self.within(self.inner.call(context, name, arguments)).await {
            Ok(result) => result,
            Err(error) => Some(Err(error)),
        }
    }
}
