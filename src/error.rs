type Cause = Box<dyn std::error::Error + Send + Sync>;

/// What can go wrong in a run.
///
/// ```
/// use intellect::Error;
///
/// fn parse(reply: &str) -> Result<u32, Error> {
///     reply.parse().map_err(Error::tool)
/// }
///
/// assert!(matches!(parse("forty-two"), Err(Error::Tool(_))));
/// ```
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The model gave no reply, for a reason other than a failure status: the connection
    /// failed, or the reply couldn't be read. The cause is the error's [`source`](std::error::Error::source).
    #[error("the model call failed")]
    Model(#[source] Cause),

    /// The model's server answered with a failure status. A [`Model`](crate::Model) of your own
    /// can return this too, which lets a `Retry` tell a busy server from a bad request.
    #[error("the server answered {status}: {message}")]
    Status {
        /// The HTTP status code.
        status: u16,
        /// What the server said, as it said it.
        message: String,
        /// How long the server asked callers to wait before trying again, where it did.
        retry_after: Option<std::time::Duration>,
    },

    /// A tool failed. Inside a run the agent tells the model about it instead of stopping, so a
    /// caller of [`Agent::run`](crate::Agent::run) doesn't see this.
    #[error("the tool failed")]
    Tool(#[source] Cause),

    /// A hook stopped the run.
    #[error("a hook stopped the run")]
    Hook(#[source] Cause),

    /// A thread couldn't be saved or loaded.
    #[error("the store failed")]
    Store(#[source] Cause),

    /// The model's reply, or a tool's arguments, didn't fit the type asked for.
    #[error("the JSON did not fit the type asked for")]
    Json(#[source] Cause),

    /// The check given to [`Agent::extract`](crate::Agent::extract) refused the answer, for this
    /// reason, and no re-asks were left.
    #[error("the answer was rejected: {0}")]
    Rejected(String),

    /// The run made this many model calls without finishing.
    #[error("the run did not finish in {0} steps")]
    StepLimit(usize),

    /// A call took longer than this, and was given up on: see `Timeout`.
    #[error("the call took longer than {0:?}")]
    Timeout(std::time::Duration),

    /// A hook paused the run where a finished one was needed.
    #[error("the run was paused")]
    Paused,
}

impl Error {
    /// An [`Error::Model`] caused by `cause`: any error, or a message.
    pub fn model(cause: impl Into<Cause>) -> Self {
        Self::Model(cause.into())
    }

    /// An [`Error::Tool`] caused by `cause`: any error, or a message.
    pub fn tool(cause: impl Into<Cause>) -> Self {
        Self::Tool(cause.into())
    }

    /// An [`Error::Hook`] caused by `cause`: any error, or a message.
    pub fn hook(cause: impl Into<Cause>) -> Self {
        Self::Hook(cause.into())
    }

    /// An [`Error::Store`] caused by `cause`: any error, or a message.
    pub fn store(cause: impl Into<Cause>) -> Self {
        Self::Store(cause.into())
    }

    /// An [`Error::Json`] caused by `cause`: any error, or a message.
    pub fn json(cause: impl Into<Cause>) -> Self {
        Self::Json(cause.into())
    }

    /// The error and its causes on one line, for a reader who can't follow
    /// [`source`](std::error::Error::source): the model, when a tool fails.
    pub(crate) fn chain(&self) -> String {
        let mut text = self.to_string();
        let mut source = std::error::Error::source(self);
        while let Some(cause) = source {
            text.push_str(": ");
            text.push_str(&cause.to_string());
            source = cause.source();
        }
        text
    }
}
