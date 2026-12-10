use std::fmt::Write as _;
use std::future::ready;

use crate::{Error, Hook, Message, Model, Request, Thread};

/// What [`DropOldest`] leaves in place of the messages it drops.
const DROPPED: &str = "(Earlier messages were dropped to save space.)";

/// What [`Summarize`] writes above a summary.
const SUMMARIZED: &str = "The conversation so far was summarized to save space:";

/// What [`Summarize`] tells its model, unless [`Summarize::instructions`] says otherwise.
const INSTRUCTIONS: &str = "Summarize the conversation below so that the work can go on without \
    it. Keep what the person asked for, the decisions made, the facts found, the state of the \
    work and what is left to do. Reply with the summary only.";

/// Where to cut `messages` when there are more than `limit` of them: everything before the
/// index goes. What is kept is at most half the limit where that can be, so that a thread is
/// cut once in a while and not before every call. It starts with something the person said or,
/// in a long run of tool calls, with a step of that run: never with a tool's result, which
/// would be left without its call, nor with the reply to a message that went.
fn cut(limit: usize, messages: &[Message]) -> Option<usize> {
    if messages.len() <= limit {
        return None;
    }
    // The note that takes the place of what goes is a message too.
    let room = (limit / 2).saturating_sub(1);
    let mut cut = None;
    for (index, message) in messages.iter().enumerate().skip(1).rev() {
        let between_steps = matches!(messages[index - 1], Message::Tool(_));
        let here = match message {
            Message::User { .. } => true,
            Message::Assistant(_) => between_steps,
            Message::Tool(_) => false,
        };
        if !here {
            continue;
        }
        // The newest place to cut is taken even when more follows it than there is room for.
        if cut.is_some() && messages.len() - index > room {
            break;
        }
        cut = Some(index);
    }
    cut
}

/// Whether the thread's first message is a note that starts with `note`, and the cut would
/// take nothing else. Cutting there would only write the same note again.
fn only_the_note<S>(thread: &Thread<S>, cut: usize, note: &str) -> bool {
    cut == 1 && matches!(&thread.messages[0], Message::User { text } if text.starts_with(note))
}

/// The [`Hook`] that keeps a thread within a size by dropping its oldest messages.
///
/// Before each model call it counts the thread's messages. Over the limit, it drops the
/// oldest messages until about half the limit is left, and puts a short note in their place
/// that says so. It cuts once in a while, not before every call, which keeps a provider's
/// prompt cache useful between cuts.
///
/// The messages are dropped from the thread itself, so a [`Store`](crate::Store) saves the
/// shorter thread. The model forgets what was dropped, the first request included:
/// [`Summarize`] keeps the gist.
///
/// A tool call and its result stay together, and so do a message and the reply to it, so a
/// long run of tool calls is cut between its steps.
///
/// The limit counts messages, not their size: one very long tool result is still one message.
/// A tool that can return a lot should cut its own output short.
///
/// ```
/// use intellect::{Agent, DropOldest};
/// # use intellect::{Assistant, Error, Model, Request, Response};
/// # struct Fixed;
/// # impl Model for Fixed {
/// #     async fn complete(&self, _: &Request) -> Result<Response, Error> {
/// #         Ok(Assistant::text("Paris").into())
/// #     }
/// # }
/// # let model = Fixed;
///
/// let agent = Agent::new(model).hook(DropOldest::new(40));
/// # let _ = agent;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DropOldest {
    limit: usize,
}

impl DropOldest {
    /// Drops the oldest messages once the thread has more than `limit` of them.
    #[must_use]
    pub const fn new(limit: usize) -> Self {
        Self { limit }
    }
}

impl<S> Hook<S> for DropOldest {
    fn before_model(
        &self,
        thread: &mut Thread<S>,
        request: &mut Request,
    ) -> impl Future<Output = Result<(), Error>> {
        if let Some(cut) = cut(self.limit, &thread.messages)
            && !only_the_note(thread, cut, DROPPED)
        {
            thread.messages.splice(..cut, [Message::user(DROPPED)]);
            request.messages.clone_from(&thread.messages);
        }
        ready(Ok(()))
    }
}

/// The [`Hook`] that keeps a thread within a size by having a model summarize its oldest
/// messages.
///
/// It cuts where [`DropOldest`] does, and with the same limit, but asks `model` for a summary
/// of what it takes out and puts that in its place. The model can be the agent's own or a
/// cheaper one. A later summary takes in the one before it.
///
/// The summary replaces the messages in the thread itself, so a [`Store`](crate::Store) saves
/// the shorter thread.
///
/// ```
/// use intellect::{Agent, Summarize};
/// # use intellect::{Assistant, Error, Model, Request, Response};
/// # struct Fixed;
/// # impl Model for Fixed {
/// #     async fn complete(&self, _: &Request) -> Result<Response, Error> {
/// #         Ok(Assistant::text("Paris").into())
/// #     }
/// # }
/// # let (model, cheap_model) = (Fixed, Fixed);
///
/// let agent = Agent::new(model).hook(Summarize::new(cheap_model, 40));
/// # let _ = agent;
/// ```
#[derive(Debug, Clone)]
pub struct Summarize<M> {
    model: M,
    limit: usize,
    instructions: String,
}

impl<M> Summarize<M> {
    /// Has `model` summarize the oldest messages once the thread has more than `limit` of
    /// them.
    pub fn new(model: M, limit: usize) -> Self {
        Self {
            model,
            limit,
            instructions: INSTRUCTIONS.into(),
        }
    }

    /// Sets what the model is told to do with the messages it is given: what to keep, and how
    /// long the summary may be.
    #[must_use]
    pub fn instructions(mut self, instructions: impl Into<String>) -> Self {
        self.instructions = instructions.into();
        self
    }
}

impl<S, M: Model> Hook<S> for Summarize<M> {
    async fn before_model(
        &self,
        thread: &mut Thread<S>,
        request: &mut Request,
    ) -> Result<(), Error> {
        let Some(cut) = cut(self.limit, &thread.messages) else {
            return Ok(());
        };
        if only_the_note(thread, cut, SUMMARIZED) {
            return Ok(());
        }

        let ask = Request {
            system: self.instructions.clone(),
            messages: vec![Message::user(transcript(&thread.messages[..cut]))],
            ..Request::default()
        };
        let summary = self.model.complete(&ask).await?.message.text;
        if summary.trim().is_empty() {
            return Err(Error::hook("the model gave an empty summary"));
        }

        let note = format!("{SUMMARIZED}\n\n<summary>\n{}\n</summary>", summary.trim());
        thread.messages.splice(..cut, [Message::user(note)]);
        request.messages.clone_from(&thread.messages);
        Ok(())
    }
}

/// The messages as one text for a model to read, each in a tag that says what it is.
fn transcript(messages: &[Message]) -> String {
    let mut text = String::new();
    for message in messages {
        match message {
            Message::User { text: said } => tagged(&mut text, "user", said),
            Message::Assistant(assistant) => {
                if !assistant.text.is_empty() {
                    tagged(&mut text, "assistant", &assistant.text);
                }
                for call in &assistant.tool_calls {
                    let body = format!("{} {}", call.name, call.arguments);
                    tagged(&mut text, "tool_call", &body);
                }
            }
            Message::Tool(result) if result.is_error => {
                tagged(&mut text, "tool_error", &result.content);
            }
            Message::Tool(result) => tagged(&mut text, "tool_result", &result.content),
        }
    }
    text
}

fn tagged(text: &mut String, tag: &str, body: &str) {
    if !text.is_empty() {
        text.push('\n');
    }
    write!(text, "<{tag}>\n{body}\n</{tag}>").expect("writing to a String");
}
