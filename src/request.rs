use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Assistant, Message, ToolSpec};

/// Everything one model call is given.
///
/// The agent builds a new one for every call, from the system prompt, the thread's messages and
/// the tools, and throws it away afterwards. A hook's change to it lasts for that one call.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Request {
    /// The system prompt.
    pub system: String,
    /// The conversation so far.
    pub messages: Vec<Message>,
    /// The tools the model may call.
    pub tools: Vec<ToolSpec>,
    /// The shape the reply must have, for structured output.
    pub output: Option<Output>,
    /// Parameters only some providers know, such as a temperature or a reasoning effort. A
    /// [`Model`](crate::Model) sends the ones it understands.
    pub extra: Map<String, Value>,
}

impl Request {
    /// Adds text to the system prompt for this call only, in a block tagged `label`.
    ///
    /// This is how retrieved text reaches the model without being saved in the thread.
    ///
    /// ```
    /// use intellect::Request;
    ///
    /// let mut request = Request {
    ///     system: "Answer from the documents.".into(),
    ///     ..Request::default()
    /// };
    /// request.add_context("document", "The office closes at five.");
    ///
    /// assert_eq!(
    ///     request.system,
    ///     "Answer from the documents.\n\n<document>\nThe office closes at five.\n</document>"
    /// );
    /// ```
    pub fn add_context(&mut self, label: &str, text: &str) {
        if !self.system.is_empty() {
            self.system.push_str("\n\n");
        }
        write!(self.system, "<{label}>\n{text}\n</{label}>").expect("writing to a String");
    }
}

/// The shape a structured reply must have.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// A name for the shape. Some providers require one.
    pub name: String,
    /// The JSON Schema the reply must fit.
    pub schema: Value,
}

/// What one model call returned.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Response {
    /// The model's reply.
    pub message: Assistant,
    /// What the call used.
    pub usage: Usage,
}

impl From<Assistant> for Response {
    fn from(message: Assistant) -> Self {
        Self {
            message,
            usage: Usage::default(),
        }
    }
}

/// The tokens one model call used. Zero when the provider didn't say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Tokens read.
    pub input_tokens: u64,
    /// Tokens written, thinking included.
    pub output_tokens: u64,
}
