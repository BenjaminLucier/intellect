use crate::{Error, Request, Response};

/// A language model: one request in, one reply out.
///
/// This is the only thing the crate needs from a provider. Implement it for a client of yours,
/// or wrap another `Model` to add retries, caching or a fallback.
///
/// ```
/// use intellect::{Assistant, Error, Model, Request, Response};
///
/// /// Repeats the system prompt. Stands in for a real model in tests.
/// struct Echo;
///
/// impl Model for Echo {
///     async fn complete(&self, request: &Request) -> Result<Response, Error> {
///         Ok(Assistant::text(&request.system).into())
///     }
/// }
/// ```
pub trait Model {
    /// Asks the model for its next reply.
    ///
    /// # Errors
    ///
    /// [`Error::Model`] when there is no reply.
    #[expect(
        async_fn_in_trait,
        reason = "requiring Send would rule out single-threaded runtimes"
    )]
    async fn complete(&self, request: &Request) -> Result<Response, Error>;
}

impl<M: Model> Model for &M {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        (**self).complete(request).await
    }
}

/// An embedding model: texts in, one vector for each out.
///
/// What is done with the vectors (storing them, searching them) is up to the caller, usually
/// inside a tool or a hook.
pub trait Embed {
    /// Embeds each text. The vectors come back in the order of `texts`.
    ///
    /// # Errors
    ///
    /// [`Error::Model`] when the call fails.
    #[expect(
        async_fn_in_trait,
        reason = "requiring Send would rule out single-threaded runtimes"
    )]
    async fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error>;
}
