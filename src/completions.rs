use std::fmt;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::{
    Assistant, Delta, DeltaSink, Embed, Error, Message, Model, Reasoning, Request, Response,
    ToolCall, Usage,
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
///
/// # Errors
///
/// A failure status from the server is an [`Error::Status`], with the `retry-after` header's
/// seconds where the server sent them. Anything else that goes wrong is an [`Error::Model`].
///
/// # Structured output
///
/// A request's [`Output`](crate::Output) is sent as a strict `json_schema` response format, so
/// the server holds the reply to the schema. Strict schemas have rules of their own: every
/// object needs `"additionalProperties": false` and all its properties listed as required.
/// [`Agent::extract`](crate::Agent::extract) writes such a schema; one you pass to
/// [`Agent::extract_with`](crate::Agent::extract_with) must follow them itself.
///
/// # Streaming
///
/// [`Model::stream`] asks the server for server-sent events and for the usage at the end
/// (`stream_options.include_usage`). [`Model::complete`] asks for the reply in one piece.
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

    /// Posts `body` and returns the reply once the server has answered with a success status.
    async fn send(&self, path: &str, body: &Value) -> Result<reqwest::Response, Error> {
        let mut call = self
            .client
            .post(format!("{}{path}", self.base_url))
            .json(body);
        if let Some(api_key) = &self.api_key {
            call = call.bearer_auth(api_key);
        }
        let reply = call.send().await.map_err(Error::model)?;
        let status = reply.status();
        if !status.is_success() {
            // Only the number of seconds is read; a date is rare from these servers.
            let retry_after = reply
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse().ok())
                .map(std::time::Duration::from_secs);
            return Err(Error::Status {
                status: status.as_u16(),
                message: reply.text().await.map_err(Error::model)?,
                retry_after,
            });
        }
        Ok(reply)
    }

    async fn post<O: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<O, Error> {
        let reply = self.send(path, body).await?;
        let text = reply.text().await.map_err(Error::model)?;
        let reply: Value = serde_json::from_str(&text).map_err(Error::model)?;
        // Some servers answer 200 and put a failure in the body, after a long wait in particular.
        if let Some(error) = reply.get("error").filter(|error| !error.is_null()) {
            return Err(Error::model(format!("the server sent an error: {error}")));
        }
        serde_json::from_value(reply).map_err(Error::model)
    }

    /// The streaming form of the call: the reply comes as server-sent events, one line of JSON
    /// for each piece.
    async fn read_stream(
        &self,
        request: &Request,
        sink: &mut impl DeltaSink,
    ) -> Result<Response, Error> {
        let mut body = chat_body(&self.model, request);
        body["stream"] = true.into();
        body["stream_options"] = json!({"include_usage": true});
        let mut reply = self.send("/chat/completions", &body).await?;

        let mut stream = Stream::default();
        // Bytes that don't yet end a line. A line is only read whole, so a character that is
        // split between two chunks is never read in half.
        let mut waiting = Vec::new();
        while let Some(bytes) = reply.chunk().await.map_err(Error::model)? {
            waiting.extend_from_slice(&bytes);
            while let Some(end) = waiting.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = waiting.drain(..=end).collect();
                stream.line(&line, sink).await?;
            }
        }
        stream.line(&waiting, sink).await?;
        stream.finish()
    }
}

/// A streamed reply as it builds up.
#[derive(Default)]
struct Stream {
    /// Whether any event has come.
    started: bool,
    text: String,
    reasoning: String,
    details: Vec<Value>,
    /// The tool calls by their index in the reply: id, name, and the arguments' JSON so far.
    calls: Vec<(String, String, String)>,
    usage: WireUsage,
}

impl Stream {
    async fn line(&mut self, line: &[u8], sink: &mut impl DeltaSink) -> Result<(), Error> {
        let line = std::str::from_utf8(line).map_err(Error::model)?.trim();
        let Some(data) = line.strip_prefix("data:").map(str::trim_start) else {
            return Ok(());
        };
        if data == "[DONE]" {
            return Ok(());
        }
        let event: StreamEvent = serde_json::from_str(data).map_err(Error::model)?;
        if let Some(error) = event.error {
            return Err(Error::model(format!("the server sent an error: {error}")));
        }
        self.started = true;
        if let Some(usage) = event.usage {
            self.usage = usage;
        }

        let Some(delta) = event.choices.into_iter().next().map(|choice| choice.delta) else {
            return Ok(());
        };
        let reasoning = [delta.reasoning, delta.reasoning_content]
            .into_iter()
            .flatten()
            .find_map(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default();
        if !reasoning.is_empty() {
            self.reasoning.push_str(&reasoning);
            sink.delta(Delta::Reasoning(reasoning)).await?;
        }
        if let Some(Value::Array(details)) = delta.reasoning_details {
            for detail in details {
                add_detail(&mut self.details, detail);
            }
        }
        let text = delta.content.unwrap_or_default();
        if !text.is_empty() {
            self.text.push_str(&text);
            sink.delta(Delta::Text(text)).await?;
        }
        for call in delta.tool_calls.unwrap_or_default() {
            if self.calls.len() <= call.index {
                self.calls.resize_with(call.index + 1, Default::default);
            }
            let (id, name, arguments) = &mut self.calls[call.index];
            id.push_str(&call.id.unwrap_or_default());
            if let Some(function) = call.function {
                name.push_str(&function.name.unwrap_or_default());
                arguments.push_str(&function.arguments.unwrap_or_default());
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<Response, Error> {
        if !self.started {
            return Err(Error::model("the stream ended before any reply came"));
        }
        let calls = self
            .calls
            .into_iter()
            .map(|(id, name, arguments)| WireCall {
                id,
                function: WireFunction {
                    name,
                    arguments: Value::String(arguments),
                },
            });
        let wire = WireAssistant {
            content: Some(self.text),
            tool_calls: Some(calls.collect()),
            reasoning: (!self.reasoning.is_empty()).then_some(Value::String(self.reasoning)),
            reasoning_content: None,
            reasoning_details: (!self.details.is_empty()).then_some(Value::Array(self.details)),
        };
        Ok(Response {
            message: wire.into(),
            usage: Usage {
                input_tokens: self.usage.prompt_tokens,
                output_tokens: self.usage.completion_tokens,
            },
        })
    }
}

/// Adds a streamed piece of `reasoning_details` to those so far. A stream sends one detail in
/// many pieces, each with the detail's `type` and `index`: the pieces' `text`, `summary` and
/// `data` join up, and any other field keeps the first value it is given. The result is the
/// detail as it would have come in a reply that wasn't streamed.
fn add_detail(details: &mut Vec<Value>, piece: Value) {
    let same = |detail: &Value| {
        !piece["index"].is_null()
            && detail["index"] == piece["index"]
            && detail["type"] == piece["type"]
    };
    let Some(Value::Object(detail)) = details.iter_mut().find(|detail| same(detail)) else {
        details.push(piece);
        return;
    };
    let Value::Object(piece) = piece else {
        return;
    };
    for (name, value) in piece {
        match (detail.get_mut(&name), value) {
            (Some(Value::String(so_far)), Value::String(more))
                if matches!(name.as_str(), "text" | "summary" | "data") =>
            {
                so_far.push_str(&more);
            }
            (Some(Value::Null) | None, value) => {
                detail.insert(name, value);
            }
            _ => {}
        }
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

    async fn stream(
        &self,
        request: &Request,
        sink: &mut impl DeltaSink,
    ) -> Result<Response, Error> {
        self.read_stream(request, sink).await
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
                "json_schema": {"name": output.name, "strict": true, "schema": output.schema}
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
struct StreamEvent {
    #[serde(default)]
    choices: Vec<StreamChoice>,
    usage: Option<WireUsage>,
    error: Option<Value>,
}

#[derive(Deserialize)]
struct StreamChoice {
    #[serde(default)]
    delta: WireDelta,
}

#[derive(Deserialize, Default)]
struct WireDelta {
    content: Option<String>,
    tool_calls: Option<Vec<DeltaCall>>,
    reasoning: Option<Value>,
    reasoning_content: Option<Value>,
    reasoning_details: Option<Value>,
}

#[derive(Deserialize)]
struct DeltaCall {
    #[serde(default)]
    index: usize,
    id: Option<String>,
    function: Option<DeltaFunction>,
}

#[derive(Deserialize)]
struct DeltaFunction {
    name: Option<String>,
    arguments: Option<String>,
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
                    Value::String(text) if text.trim().is_empty() => json!({}),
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
