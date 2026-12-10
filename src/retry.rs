use std::time::Duration;

use serde_json::Value;

use crate::{
    Context, Delta, DeltaSink, Embed, Error, Model, Request, Response, Tool, ToolSpec, Tools,
};

/// Tries a failed call again, waiting longer each time.
///
/// It wraps a [`Model`], an [`Embed`], a [`Tool`] or a set of [`Tools`], and is one itself, so
/// each can have its own rule: a model call retried three times, one flaky tool five times, the
/// rest not at all. An agent turned into a tool ([`Agent::into_tool`](crate::Agent::into_tool))
/// is retried as a whole the same way.
///
/// By default a call is made three times at most, with one second before the second attempt and
/// twice as long before each one after ([`Doubling`]). [`Error::Model`], [`Error::Tool`] and
/// [`Error::Timeout`] are tried again, and so is an [`Error::Status`] of 408, 429 or 500 and
/// above; where the server said how long to wait, the wait is at least that long. It needs a
/// Tokio runtime to wait on.
///
/// Where many callers may fail at the same moment, as when a provider is overloaded, add
/// [`Retry::jitter`] so that they don't all come back at the same moment too.
///
/// ```
/// use std::time::Duration;
///
/// use intellect::{Agent, Error, Model, Retry, Timeout};
///
/// fn agent(model: impl Model) -> Agent<impl Model> {
///     // Each attempt gets 30 seconds, and there are up to five of them.
///     let model = Retry::new(Timeout::new(model, Duration::from_secs(30)))
///         .attempts(5)
///         .delay(Duration::from_millis(200))
///         .jitter()
///         .when(|error| !matches!(error, Error::Timeout(_)));
///     Agent::new(model)
/// }
/// ```
///
/// # Other waits
///
/// [`Retry::backoff`] takes any [`Backoff`] in place of the doubling one: a function that
/// returns the waits of one call as an iterator. The call is made once more for each wait.
///
/// ```
/// use std::iter::repeat_n;
/// use std::time::Duration;
///
/// use intellect::{Model, Retry};
///
/// fn steady(model: impl Model) -> impl Model {
///     // Four more attempts, half a second apart.
///     Retry::new(model).backoff(|| repeat_n(Duration::from_millis(500), 4))
/// }
/// ```
///
/// The backoffs of the [backon](https://docs.rs/backon) crate are such iterators, for when you
/// want Fibonacci waits, a limit on the total wait or another kind of jitter. This crate
/// doesn't depend on it:
///
/// ```
/// use backon::{BackoffBuilder, ExponentialBuilder};
/// use intellect::{Model, Retry};
///
/// fn jittered(model: impl Model) -> impl Model {
///     Retry::new(model).backoff(|| ExponentialBuilder::default().with_jitter().build())
/// }
/// ```
///
/// # What is not tried again
///
/// - A streamed reply that fails after a piece of it has been handed on, since the pieces
///   can't be taken back.
/// - An error from a hook, which is a decision to stop.
///
/// A tool that is tried again runs again: wrap only tools for which that is safe.
#[derive(Debug, Clone)]
#[must_use]
pub struct Retry<T, B = Doubling, W = fn(&Error) -> bool> {
    inner: T,
    backoff: B,
    when: W,
}

/// How long a [`Retry`] waits before each further attempt.
///
/// A function that returns an iterator of waits is one, which is how to write your own; see
/// [`Retry::backoff`]. [`Doubling`] is the one a `Retry` starts with.
pub trait Backoff {
    /// The waits of one call, in order: before the second attempt, before the third, and so
    /// on. The call fails for good when a wait is needed and there are none left.
    fn waits(&self) -> impl Iterator<Item = Duration>;
}

impl<F: Fn() -> I, I: Iterator<Item = Duration>> Backoff for F {
    fn waits(&self) -> impl Iterator<Item = Duration> {
        self()
    }
}

/// The [`Backoff`] a [`Retry`] starts with: each wait is twice the one before, up to a longest
/// wait, for a set number of attempts. [`Retry::attempts`], [`Retry::delay`],
/// [`Retry::max_delay`] and [`Retry::jitter`] change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Doubling {
    attempts: u32,
    delay: Duration,
    max_delay: Duration,
    jitter: bool,
}

impl Backoff for Doubling {
    fn waits(&self) -> impl Iterator<Item = Duration> {
        let Self {
            attempts,
            delay,
            max_delay,
            jitter,
        } = *self;
        (0..attempts.saturating_sub(1)).map(move |wait| {
            let wait = delay
                .saturating_mul(2_u32.saturating_pow(wait))
                .min(max_delay);
            if jitter { jittered(wait) } else { wait }
        })
    }
}

/// A time picked at random between half of `wait` and the whole of it.
fn jittered(wait: Duration) -> Duration {
    use std::hash::{BuildHasher, Hasher, RandomState};

    let half = wait / 2;
    let Some(nanos) = u64::try_from(half.as_nanos())
        .ok()
        .filter(|nanos| *nanos > 0)
    else {
        return wait;
    };
    // Each `RandomState` has keys of its own, which makes its empty hash a random number
    // without a dependency for one.
    let random = RandomState::new().build_hasher().finish();
    wait.saturating_sub(half) + Duration::from_nanos(random % nanos)
}

/// Whether `error` is one that may not happen the next time.
fn passing(error: &Error) -> bool {
    match error {
        Error::Model(_) | Error::Tool(_) | Error::Timeout(_) => true,
        // Too slow, too many requests, or the server's own fault. Any other status is the
        // request's fault and would fail the same way again.
        Error::Status { status, .. } => matches!(status, 408 | 429 | 500..=599),
        _ => false,
    }
}

impl<T> Retry<T> {
    /// Wraps `inner` with the default rule.
    pub fn new(inner: T) -> Self {
        Self {
            inner,
            backoff: Doubling {
                attempts: 3,
                delay: Duration::from_secs(1),
                max_delay: Duration::from_secs(30),
                jitter: false,
            },
            when: passing,
        }
    }
}

impl<T, W> Retry<T, Doubling, W> {
    /// How many times a call is made at most, the first included. One means no retries.
    pub fn attempts(mut self, attempts: u32) -> Self {
        self.backoff.attempts = attempts;
        self
    }

    /// The wait before the second attempt. Each wait after is twice the one before.
    pub fn delay(mut self, delay: Duration) -> Self {
        self.backoff.delay = delay;
        self
    }

    /// The longest a wait gets.
    pub fn max_delay(mut self, max_delay: Duration) -> Self {
        self.backoff.max_delay = max_delay;
        self
    }

    /// Shortens each wait by a random amount, up to half of it, so that callers who failed
    /// together don't all try again together.
    pub fn jitter(mut self) -> Self {
        self.backoff.jitter = true;
        self
    }
}

impl<T, B, W> Retry<T, B, W> {
    /// Which waits there are between attempts, and so how many attempts, in place of
    /// [`Doubling`].
    pub fn backoff<X: Backoff>(self, backoff: X) -> Retry<T, X, W> {
        Retry {
            inner: self.inner,
            backoff,
            when: self.when,
        }
    }

    /// Which errors are tried again, in place of the default.
    pub fn when<X: Fn(&Error) -> bool>(self, when: X) -> Retry<T, B, X> {
        Retry {
            inner: self.inner,
            backoff: self.backoff,
            when,
        }
    }
}

impl<T, B, W: Fn(&Error) -> bool> Retry<T, B, W> {
    /// Takes the next of a call's `waits` and returns `true`, or returns `false` when `error`
    /// ends the call.
    async fn again(&self, waits: &mut impl Iterator<Item = Duration>, error: &Error) -> bool {
        if !(self.when)(error) {
            return false;
        }
        let Some(wait) = waits.next() else {
            return false;
        };
        // A server that says how long to wait is not asked again sooner.
        let wait = match error {
            Error::Status {
                retry_after: Some(after),
                ..
            } => wait.max(*after),
            _ => wait,
        };
        tokio::time::sleep(wait).await;
        true
    }
}

impl<M: Model, B: Backoff, W: Fn(&Error) -> bool> Model for Retry<M, B, W> {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        let mut waits = self.backoff.waits();
        loop {
            match self.inner.complete(request).await {
                Err(error) if self.again(&mut waits, &error).await => {}
                result => return result,
            }
        }
    }

    async fn stream(
        &self,
        request: &Request,
        sink: &mut impl DeltaSink,
    ) -> Result<Response, Error> {
        let mut sink = Counted { sink, sent: false };
        let mut waits = self.backoff.waits();
        loop {
            match self.inner.stream(request, &mut sink).await {
                Err(error) if !sink.sent && self.again(&mut waits, &error).await => {}
                result => return result,
            }
        }
    }
}

/// A sink that notes whether anything went through it.
struct Counted<'a, D> {
    sink: &'a mut D,
    sent: bool,
}

impl<D: DeltaSink> DeltaSink for Counted<'_, D> {
    async fn delta(&mut self, delta: Delta) -> Result<(), Error> {
        self.sent = true;
        self.sink.delta(delta).await
    }
}

impl<E: Embed, B: Backoff, W: Fn(&Error) -> bool> Embed for Retry<E, B, W> {
    async fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        let mut waits = self.backoff.waits();
        loop {
            match self.inner.embed(texts).await {
                Err(error) if self.again(&mut waits, &error).await => {}
                result => return result,
            }
        }
    }
}

impl<S, T: Tool<S>, B: Backoff, W: Fn(&Error) -> bool> Tool<S> for Retry<T, B, W> {
    fn spec(&self) -> ToolSpec {
        self.inner.spec()
    }

    async fn call(&self, context: &Context<'_, S>, arguments: Value) -> Result<String, Error> {
        let mut waits = self.backoff.waits();
        loop {
            match self.inner.call(context, arguments.clone()).await {
                Err(error) if self.again(&mut waits, &error).await => {}
                result => return result,
            }
        }
    }
}

impl<S, T: Tools<S>, B: Backoff, W: Fn(&Error) -> bool> Tools<S> for Retry<T, B, W> {
    fn specs(&self) -> Vec<ToolSpec> {
        self.inner.specs()
    }

    async fn call(
        &self,
        context: &Context<'_, S>,
        name: &str,
        arguments: &Value,
    ) -> Option<Result<String, Error>> {
        let mut waits = self.backoff.waits();
        loop {
            match self.inner.call(context, name, arguments).await {
                Some(Err(error)) if self.again(&mut waits, &error).await => {}
                result => return result,
            }
        }
    }
}
