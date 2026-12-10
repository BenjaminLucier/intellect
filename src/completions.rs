use std::fmt;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::{
    Assistant, Embed, Error, Message, Model, Reasoning, Request, Response, ToolCall, Usage,
};

/// A [`Model`] and [`Embed`] for any server that speaks the `OpenAI` chat completions and
/// embeddings formats: `OpenAI`, `OpenRouter`, Ollama, vLLM, llama.cpp and many more.
///
/// It needs a Tokio runtime, as reqwest does.
///
/// ```no_run
/// use intellect::{Agent, Completions, Thread};
///
/// # async fn example() -> Result<(), intellect::Error> {
/// # let key = String::new();
/// let model = Completions::new("https://openrouter.ai/api/v1", "anthropic/claude-sonnet-5.5")
///     .api_key(key);
///
/// let mut thread = Thread::new();
/// thread.user("What is the capital of France?");
/// let answer = Agent::new(model).run(&mut thread).await?.done()?;
/// # Ok(())
/// # }
/// ```
///
/// # Reasoning
///
/// A reply's `reasoning` or `reasoning_content` text becomes [`Reasoning::text`], and its
/// `reasoning_details`, where a server sends them, become [`Reasoning::data`] and are sent back
/// with the message on later calls. The text alone is never sent back.
#[derive(Clone)]
pub struct Completions {
    client: reqwest::Client,
    base_url: String,
    api_key: Option<String>,
    model: String,
    embedding_model: Option<String>,
}

impl Completions {
    /// A client for the server at `base_url` (the part before `/chat/completions`) that asks
    /// for `model`.
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            api_key: None,
            model: model.into(),
            embedding_model: None,
        }
    }

    /// Sends this key as a bearer token.
    #[must_use]
    pub fn api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    /// Sets the model [`Embed::embed`] asks for.
    #[must_use]
    pub fn embedding_model(mut self, model: impl Into<String>) -> Self {
        self.embedding_model = Some(model.into());
        self
    }

    async fn post<O: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<O, Error> {
        let mut call = self
            .client
            .post(format!("{}{path}", self.base_url))
            .json(body);
        if let Some(api_key) = &self.api_key {
            call = call.bearer_auth(api_key);
        }
        let reply = call.send().await.map_err(Error::model)?;
        let status = reply.status();
        let text = reply.text().await.map_err(Error::model)?;
        if !status.is_success() {
            return Err(Error::model(format!(
                "the server answered {status}: {text}"
            )));
        }
        serde_json::from_str(&text).map_err(Error::model)
    }
}

/// Leaves the key out.
impl fmt::Debug for Completions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Completions")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("embedding_model", &self.embedding_model)
            .finish_non_exhaustive()
    }
}

impl Model for Completions {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        let body = chat_body(&self.model, request);
        let reply: ChatReply = self.post("/chat/completions", &body).await?;
        let usage = reply.usage.unwrap_or_default();
        let choice = reply
            .choices
            .into_iter()
            .next()
            .ok_or_else(|| Error::model("the reply has no choices"))?;
        Ok(Response {
            message: choice.message.into(),
            usage: Usage {
                input_tokens: usage.prompt_tokens,
                output_tokens: usage.completion_tokens,
            },
        })
    }
}

impl Embed for Completions {
    async fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        let model = self
            .embedding_model
            .as_deref()
            .ok_or_else(|| Error::model("no embedding model was set"))?;
        let body = json!({"model": model, "input": texts});
        let mut reply: EmbeddingReply = self.post("/embeddings", &body).await?;
        if reply.data.len() != texts.len() {
            return Err(Error::model(format!(
                "{} texts were sent and {} vectors came back",
                texts.len(),
                reply.data.len()
            )));
        }
        reply.data.sort_by_key(|item| item.index);
        Ok(reply.data.into_iter().map(|item| item.embedding).collect())
    }
}

/// The body of a chat completions call. [`Request::extra`] goes in first, so the request's own
/// fields win.
fn chat_body(model: &str, request: &Request) -> Value {
    let mut body = request.extra.clone();
    body.insert("model".into(), model.into());

    let mut messages = Vec::with_capacity(request.messages.len() + 1);
    if !request.system.is_empty() {
        messages.push(json!({"role": "system", "content": request.system}));
    }
    messages.extend(request.messages.iter().map(wire_message));
    body.insert("messages".into(), messages.into());

    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.parameters,
                    }
                })
            })
            .collect();
        body.insert("tools".into(), tools.into());
    }

    if let Some(output) = &request.output {
        body.insert(
            "response_format".into(),
            json!({
                "type": "json_schema",
                "json_schema": {"name": output.name, "schema": output.schema}
            }),
        );
    }
    Value::Object(body)
}

fn wire_message(message: &Message) -> Value {
    match message {
        Message::User { text } => json!({"role": "user", "content": text}),
        Message::Tool(result) => json!({
            "role": "tool",
            "tool_call_id": result.call_id,
            "content": result.content,
        }),
        Message::Assistant(assistant) => {
            let mut wire = Map::new();
            wire.insert("role".into(), "assistant".into());
            wire.insert("content".into(), assistant.text.as_str().into());
            if !assistant.tool_calls.is_empty() {
                let calls: Vec<Value> = assistant
                    .tool_calls
                    .iter()
                    .map(|call| {
                        json!({
                            "id": call.id,
                            "type": "function",
                            "function": {
                                "name": call.name,
                                "arguments": call.arguments.to_string(),
                            }
                        })
                    })
                    .collect();
                wire.insert("tool_calls".into(), calls.into());
            }
            if let Some(data) = assistant
                .reasoning
                .as_ref()
                .and_then(|reasoning| reasoning.data.as_ref())
            {
                wire.insert("reasoning_details".into(), data.clone());
            }
            Value::Object(wire)
        }
    }
}

#[derive(Deserialize)]
struct ChatReply {
    choices: Vec<Choice>,
    usage: Option<WireUsage>,
}

#[derive(Deserialize)]
struct Choice {
    message: WireAssistant,
}

#[derive(Deserialize)]
struct WireAssistant {
    content: Option<String>,
    tool_calls: Option<Vec<WireCall>>,
    reasoning: Option<Value>,
    reasoning_content: Option<Value>,
    reasoning_details: Option<Value>,
}

#[derive(Deserialize)]
struct WireCall {
    id: String,
    function: WireFunction,
}

#[derive(Deserialize)]
struct WireFunction {
    name: String,
    arguments: Value,
}

#[derive(Deserialize, Default)]
struct WireUsage {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
}

#[derive(Deserialize)]
struct EmbeddingReply {
    data: Vec<Embedding>,
}

#[derive(Deserialize)]
struct Embedding {
    index: usize,
    embedding: Vec<f32>,
}

impl From<WireAssistant> for Assistant {
    fn from(wire: WireAssistant) -> Self {
        let text = [wire.reasoning, wire.reasoning_content]
            .into_iter()
            .flatten()
            .find_map(|value| value.as_str().map(str::to_owned));
        let data = wire.reasoning_details.filter(|data| !data.is_null());
        let reasoning = (text.is_some() || data.is_some()).then(|| Reasoning {
            text: text.unwrap_or_default(),
            data,
        });

        let tool_calls = wire
            .tool_calls
            .unwrap_or_default()
            .into_iter()
            .map(|call| {
                // The format says a string of JSON; some servers send the object itself. What
                // doesn't parse is passed on as it came, so the tool's own error reaches the model.
                let arguments = match call.function.arguments {
                    Value::String(text) => {
                        serde_json::from_str(&text).unwrap_or(Value::String(text))
                    }
                    other => other,
                };
                ToolCall::new(call.id, call.function.name, arguments)
            })
            .collect();

        Self {
            text: wire.content.unwrap_or_default(),
            tool_calls,
            reasoning,
        }
    }
}
