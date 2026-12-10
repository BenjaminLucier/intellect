use crate::{Assistant, Error, Request, Response};

/// A piece of a reply, as it arrives from a model that streams.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Delta {
    /// The next piece of the reply's text.
    Text(String),
    /// The next piece of a reasoning model's thinking.
    Reasoning(String),
}

/// Where a model that streams puts the pieces of its reply.
///
/// An [`Agent`](crate::Agent) passes one that hands each piece to its hooks. A `Vec<Delta>` is
/// one too, and keeps them, for calling [`Model::stream`] yourself.
pub trait DeltaSink {
    /// Takes the next piece.
    ///
    /// # Errors
    ///
    /// Any error. The model stops reading and returns it.
    #[expect(
        async_fn_in_trait,
        reason = "requiring Send would rule out single-threaded runtimes"
    )]
    async fn delta(&mut self, delta: Delta) -> Result<(), Error>;
}

impl DeltaSink for Vec<Delta> {
    fn delta(&mut self, delta: Delta) -> impl Future<Output = Result<(), Error>> {
        self.push(delta);
        std::future::ready(Ok(()))
    }
}

/// Gives `sink` a whole reply as two deltas at most: its reasoning, then its text.
pub(crate) async fn whole(message: &Assistant, sink: &mut impl DeltaSink) -> Result<(), Error> {
    let reasoning = message.reasoning.as_ref().map_or("", |it| it.text.as_str());
    if !reasoning.is_empty() {
        sink.delta(Delta::Reasoning(reasoning.to_owned())).await?;
    }
    if !message.text.is_empty() {
        sink.delta(Delta::Text(message.text.clone())).await?;
    }
    Ok(())
}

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

    /// Asks the model for its next reply and gives `sink` each piece as it arrives. The reply
    /// returned at the end is the whole of it, as [`Model::complete`] would give.
    ///
    /// A model that can't stream needs nothing here: the reply is then given to `sink` in one
    /// piece.
    ///
    /// # Errors
    ///
    /// [`Error::Model`] when there is no reply, and any error `sink` returns, after which the
    /// model stops reading.
    #[expect(
        async_fn_in_trait,
        reason = "requiring Send would rule out single-threaded runtimes"
    )]
    async fn stream(
        &self,
        request: &Request,
        sink: &mut impl DeltaSink,
    ) -> Result<Response, Error> {
        let response = self.complete(request).await?;
        whole(&response.message, sink).await?;
        Ok(response)
    }
}

impl<M: Model> Model for &M {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        (**self).complete(request).await
    }

    async fn stream(
        &self,
        request: &Request,
        sink: &mut impl DeltaSink,
    ) -> Result<Response, Error> {
        (**self).stream(request, sink).await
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

impl<E: Embed> Embed for &E {
    async fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        (**self).embed(texts).await
    }
}
