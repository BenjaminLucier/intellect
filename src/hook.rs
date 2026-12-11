use std::sync::Arc;

use crate::{Delta, Error, Message, Outcome, Request, Response, Thread, ToolCall, ToolResult};

/// What a hook decides about a tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Run it.
    Run,
    /// Don't run it, and tell the model why. The run goes on.
    Refuse(String),
    /// Stop the run here and return [`Outcome::Paused`], so that a person can decide.
    ///
    /// Running the thread again asks the hook again, so record the person's answer where the
    /// hook can read it: in the thread's state, say.
    Pause,
}

/// Something that watches a run and can steer it. Every method does nothing unless you write
/// it.
///
/// Hooks are how logging, permissions, budgets, saving ([`Persist`](crate::Persist)), keeping a
/// long thread within the model's window ([`DropOldest`](crate::DropOldest),
/// [`Summarize`](crate::Summarize)) and retrieval are added. They run one at a time and hold the thread alone,
/// so they can change its messages and its state freely. An error from any method stops the
/// run.
///
/// `()` is the hook that does nothing, and a pair `(A, B)` runs `A` then `B`.
/// [`Agent::hook`](crate::Agent::hook) puts them together for you.
///
/// ```
/// use intellect::{Decision, Error, Hook, Thread, ToolCall};
///
/// /// Lets the shell run only after a person has said yes.
/// struct AskFirst;
///
/// /// The state: the ids of the calls a person has approved.
/// type Approved = Vec<String>;
///
/// impl Hook<Approved> for AskFirst {
///     async fn before_tool(
///         &self,
///         thread: &mut Thread<Approved>,
///         call: &mut ToolCall,
///     ) -> Result<Decision, Error> {
///         if call.name == "shell" && !thread.state.get_mut().contains(&call.id) {
///             return Ok(Decision::Pause);
///         }
///         Ok(Decision::Run)
///     }
/// }
/// ```
#[expect(
    async_fn_in_trait,
    reason = "requiring Send would rule out single-threaded runtimes"
)]
pub trait Hook<S = ()> {
    /// The run is starting.
    ///
    /// # Errors
    ///
    /// Any error stops the run.
    async fn on_start(&self, thread: &mut Thread<S>) -> Result<(), Error> {
        let _ = thread;
        Ok(())
    }

    /// The model is about to be called with `request`. A change to the request lasts for this
    /// call only; a change to the thread stays.
    ///
    /// # Errors
    ///
    /// Any error stops the run.
    async fn before_model(
        &self,
        thread: &mut Thread<S>,
        request: &mut Request,
    ) -> Result<(), Error> {
        let _ = (thread, request);
        Ok(())
    }

    /// A piece of the model's reply arrived: text to show as it is written.
    ///
    /// The pieces come one by one from an agent built with
    /// [`Agent::streaming`](crate::Agent::streaming), when its model can stream. Otherwise each
    /// reply comes in one piece, so a hook that prints deltas works either way.
    ///
    /// # Errors
    ///
    /// Any error stops the run.
    async fn on_delta(&self, thread: &Thread<S>, delta: &Delta) -> Result<(), Error> {
        let _ = (thread, delta);
        Ok(())
    }

    /// The model replied. The reply is added to the thread after this, as the hook leaves it.
    ///
    /// # Errors
    ///
    /// Any error stops the run.
    async fn after_model(
        &self,
        thread: &mut Thread<S>,
        response: &mut Response,
    ) -> Result<(), Error> {
        let _ = (thread, response);
        Ok(())
    }

    /// The model asked for `call`. The hook may change the call, and decides whether it runs.
    ///
    /// # Errors
    ///
    /// Any error stops the run.
    async fn before_tool(
        &self,
        thread: &mut Thread<S>,
        call: &mut ToolCall,
    ) -> Result<Decision, Error> {
        let _ = (thread, call);
        Ok(Decision::Run)
    }

    /// A tool call finished, or was refused. The result is added to the thread after this, as
    /// the hook leaves it.
    ///
    /// # Errors
    ///
    /// Any error stops the run.
    async fn after_tool(
        &self,
        thread: &mut Thread<S>,
        call: &ToolCall,
        result: &mut ToolResult,
    ) -> Result<(), Error> {
        let _ = (thread, call, result);
        Ok(())
    }

    /// `message` was just added to the thread by the run.
    ///
    /// # Errors
    ///
    /// Any error stops the run.
    async fn on_message(&self, thread: &Thread<S>, message: &Message) -> Result<(), Error> {
        let _ = (thread, message);
        Ok(())
    }

    /// The run ended with `outcome`.
    ///
    /// # Errors
    ///
    /// Any error is returned in place of the outcome.
    async fn on_end(&self, thread: &mut Thread<S>, outcome: &Outcome) -> Result<(), Error> {
        let _ = (thread, outcome);
        Ok(())
    }

    /// The run stopped with `error`.
    async fn on_error(&self, thread: &mut Thread<S>, error: &Error) {
        let _ = (thread, error);
    }
}

impl<S> Hook<S> for () {}

impl<S, H: Hook<S>> Hook<S> for &H {
    async fn on_start(&self, thread: &mut Thread<S>) -> Result<(), Error> {
        (**self).on_start(thread).await
    }

    async fn before_model(
        &self,
        thread: &mut Thread<S>,
        request: &mut Request,
    ) -> Result<(), Error> {
        (**self).before_model(thread, request).await
    }

    async fn on_delta(&self, thread: &Thread<S>, delta: &Delta) -> Result<(), Error> {
        (**self).on_delta(thread, delta).await
    }

    async fn after_model(
        &self,
        thread: &mut Thread<S>,
        response: &mut Response,
    ) -> Result<(), Error> {
        (**self).after_model(thread, response).await
    }

    async fn before_tool(
        &self,
        thread: &mut Thread<S>,
        call: &mut ToolCall,
    ) -> Result<Decision, Error> {
        (**self).before_tool(thread, call).await
    }

    async fn after_tool(
        &self,
        thread: &mut Thread<S>,
        call: &ToolCall,
        result: &mut ToolResult,
    ) -> Result<(), Error> {
        (**self).after_tool(thread, call, result).await
    }

    async fn on_message(&self, thread: &Thread<S>, message: &Message) -> Result<(), Error> {
        (**self).on_message(thread, message).await
    }

    async fn on_end(&self, thread: &mut Thread<S>, outcome: &Outcome) -> Result<(), Error> {
        (**self).on_end(thread, outcome).await
    }

    async fn on_error(&self, thread: &mut Thread<S>, error: &Error) {
        (**self).on_error(thread, error).await;
    }
}

impl<S, H: Hook<S>> Hook<S> for Arc<H> {
    async fn on_start(&self, thread: &mut Thread<S>) -> Result<(), Error> {
        (**self).on_start(thread).await
    }

    async fn before_model(
        &self,
        thread: &mut Thread<S>,
        request: &mut Request,
    ) -> Result<(), Error> {
        (**self).before_model(thread, request).await
    }

    async fn on_delta(&self, thread: &Thread<S>, delta: &Delta) -> Result<(), Error> {
        (**self).on_delta(thread, delta).await
    }

    async fn after_model(
        &self,
        thread: &mut Thread<S>,
        response: &mut Response,
    ) -> Result<(), Error> {
        (**self).after_model(thread, response).await
    }

    async fn before_tool(
        &self,
        thread: &mut Thread<S>,
        call: &mut ToolCall,
    ) -> Result<Decision, Error> {
        (**self).before_tool(thread, call).await
    }

    async fn after_tool(
        &self,
        thread: &mut Thread<S>,
        call: &ToolCall,
        result: &mut ToolResult,
    ) -> Result<(), Error> {
        (**self).after_tool(thread, call, result).await
    }

    async fn on_message(&self, thread: &Thread<S>, message: &Message) -> Result<(), Error> {
        (**self).on_message(thread, message).await
    }

    async fn on_end(&self, thread: &mut Thread<S>, outcome: &Outcome) -> Result<(), Error> {
        (**self).on_end(thread, outcome).await
    }

    async fn on_error(&self, thread: &mut Thread<S>, error: &Error) {
        (**self).on_error(thread, error).await;
    }
}

impl<S, A: Hook<S>, B: Hook<S>> Hook<S> for (A, B) {
    async fn on_start(&self, thread: &mut Thread<S>) -> Result<(), Error> {
        self.0.on_start(thread).await?;
        self.1.on_start(thread).await
    }

    async fn before_model(
        &self,
        thread: &mut Thread<S>,
        request: &mut Request,
    ) -> Result<(), Error> {
        self.0.before_model(thread, request).await?;
        self.1.before_model(thread, request).await
    }

    async fn on_delta(&self, thread: &Thread<S>, delta: &Delta) -> Result<(), Error> {
        self.0.on_delta(thread, delta).await?;
        self.1.on_delta(thread, delta).await
    }

    async fn after_model(
        &self,
        thread: &mut Thread<S>,
        response: &mut Response,
    ) -> Result<(), Error> {
        self.0.after_model(thread, response).await?;
        self.1.after_model(thread, response).await
    }

    async fn before_tool(
        &self,
        thread: &mut Thread<S>,
        call: &mut ToolCall,
    ) -> Result<Decision, Error> {
        match self.0.before_tool(thread, call).await? {
            Decision::Run => self.1.before_tool(thread, call).await,
            decided => Ok(decided),
        }
    }

    async fn after_tool(
        &self,
        thread: &mut Thread<S>,
        call: &ToolCall,
        result: &mut ToolResult,
    ) -> Result<(), Error> {
        self.0.after_tool(thread, call, result).await?;
        self.1.after_tool(thread, call, result).await
    }

    async fn on_message(&self, thread: &Thread<S>, message: &Message) -> Result<(), Error> {
        self.0.on_message(thread, message).await?;
        self.1.on_message(thread, message).await
    }

    async fn on_end(&self, thread: &mut Thread<S>, outcome: &Outcome) -> Result<(), Error> {
        self.0.on_end(thread, outcome).await?;
        self.1.on_end(thread, outcome).await
    }

    async fn on_error(&self, thread: &mut Thread<S>, error: &Error) {
        self.0.on_error(thread, error).await;
        self.1.on_error(thread, error).await;
    }
}
