use std::fmt;
use std::time::Duration;

use rmcp::model::{CallToolRequestParams, CallToolResult, ProtocolVersion, Tool as Listed};
use rmcp::service::{RunningService, Service, ServiceError};
use rmcp::transport::streamable_http_client::{
    StreamableHttpClientTransportConfig, StreamableHttpError,
};
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{ClientLifecycleMode, ClientServiceExt, RoleClient};
use serde_json::Value;
use tokio::process::Command;

use crate::{Context, Error, ToolSpec, Tools};

/// The way to a [Model Context Protocol](https://modelcontextprotocol.io) server: a URL, or a
/// command that runs one.
///
/// [`connect`](Mcp::connect) starts a client and asks the server for its tools, which come
/// back as [`McpTools`], a set an [`Agent`](crate::Agent) can hold.
///
/// ```no_run
/// use intellect::{Agent, Completions, Mcp, Thread};
/// use tokio::process::Command;
///
/// # async fn example() -> Result<(), intellect::Error> {
/// # let (key, token) = (String::new(), String::new());
/// let docs = Mcp::http("https://example.com/mcp").bearer(token).connect().await?;
///
/// let mut files = Command::new("npx");
/// files.args(["-y", "@modelcontextprotocol/server-filesystem", "."]);
/// let files = Mcp::command(files).connect().await?;
///
/// let model = Completions::new("https://openrouter.ai/api/v1", "anthropic/claude-sonnet-5.5")
///     .api_key(key);
/// let agent = Agent::new(model).tools(docs).tools(files);
/// # Ok(())
/// # }
/// ```
///
/// # What is underneath
///
/// The client is [rmcp](https://docs.rs/rmcp), the official Rust SDK, which this crate
/// re-exports as `intellect::rmcp`. It runs on Tokio. A connection starts with the protocol's
/// `2026-07-28` revision, where each request stands alone, and falls back to the `initialize`
/// handshake of the older revisions for a server that doesn't speak it.
///
/// For anything these two constructors don't cover (an OAuth sign-in, other headers, a
/// transport of your own, a handler for what the server asks of the client), start the rmcp
/// client yourself and hand it to [`McpTools::new`].
pub struct Mcp {
    way: Way,
}

enum Way {
    Http { url: String, bearer: Option<String> },
    Command(Command),
}

impl Mcp {
    /// The server whose MCP endpoint is `url`, over the Streamable HTTP transport.
    pub fn http(url: impl Into<String>) -> Self {
        Self {
            way: Way::Http {
                url: url.into(),
                bearer: None,
            },
        }
    }

    /// The server that `command` runs, spoken to over its standard input and output. The
    /// process is stopped when the tools are closed or dropped.
    pub fn command(command: Command) -> Self {
        Self {
            way: Way::Command(command),
        }
    }

    /// Sends this token as a bearer token with every request. Only a server reached by
    /// [`http`](Mcp::http) gets it.
    #[must_use]
    pub fn bearer(mut self, token: impl Into<String>) -> Self {
        if let Way::Http { bearer, .. } = &mut self.way {
            *bearer = Some(token.into());
        }
        self
    }

    /// Starts the client and asks the server for its tools.
    ///
    /// # Errors
    ///
    /// [`Error::Tool`] when the command can't be run, the server can't be reached or it
    /// doesn't speak the protocol, and [`Error::Status`] when listing the tools fails with a
    /// status that says the server is busy.
    pub async fn connect(self) -> Result<McpTools, Error> {
        let lifecycle = ClientLifecycleMode::Auto {
            preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            legacy_version: Some(ProtocolVersion::V_2025_11_25),
        };
        let client = match self.way {
            Way::Http { url, bearer } => {
                let mut config = StreamableHttpClientTransportConfig::with_uri(url);
                if let Some(bearer) = bearer {
                    config = config.auth_header(bearer);
                }
                let transport = StreamableHttpClientTransport::from_config(config);
                ().serve_with_lifecycle(transport, lifecycle).await
            }
            Way::Command(command) => {
                let transport = TokioChildProcess::new(command).map_err(Error::tool)?;
                ().serve_with_lifecycle(transport, lifecycle).await
            }
        };
        McpTools::new(client.map_err(Error::tool)?).await
    }
}

impl fmt::Debug for Mcp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = formatter.debug_struct("Mcp");
        match &self.way {
            Way::Http { url, bearer } => shown
                .field("url", url)
                .field("bearer", &bearer.as_ref().map(|_| "<hidden>")),
            Way::Command(command) => shown.field("command", &command.as_std().get_program()),
        };
        shown.finish()
    }
}

/// The tools of an MCP server: what [`Mcp::connect`] returns.
///
/// It is a set of [`Tools`], with the names, descriptions and schemas the server gave when it
/// was asked. The list isn't read again later; connect again for a fresh one.
///
/// `H` is the rmcp handler that answers what the server asks of the client. [`Mcp::connect`]
/// uses `()`, which answers nothing.
///
/// # What the model reads
///
/// The text of a tool's result, with the parts joined by line breaks. An image or a sound
/// becomes a short note that it was left out, as this crate is text only. A result with no
/// such parts but with structured content is given as that content's JSON.
///
/// A result the server marks as a failure of the tool (`isError`) is given to the model as it
/// is, in an `Ok`, because its words are written for the model: it isn't tried again by a
/// `Retry`. A request that fails is an [`Error::Tool`], or an [`Error::Status`] when the
/// transport reports a status that says the server is busy (429 and 5xx).
///
/// # Composing
///
/// Wrap it in a `Timeout` or a `Retry` like any other set. Two servers may both have a tool
/// called `search`: the first set added to an agent that has the name gets the call.
pub struct McpTools<H: Service<RoleClient> = ()> {
    client: RunningService<RoleClient, H>,
    specs: Vec<ToolSpec>,
}

impl<H: Service<RoleClient>> McpTools<H> {
    /// The tools of the server that `client`, a running rmcp client, is connected to.
    ///
    /// ```no_run
    /// use intellect::McpTools;
    /// use intellect::rmcp::ServiceExt;
    /// use intellect::rmcp::transport::StreamableHttpClientTransport;
    ///
    /// # async fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let transport = StreamableHttpClientTransport::from_uri("https://example.com/mcp");
    /// let tools = McpTools::new(().serve(transport).await?).await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::Tool`] or [`Error::Status`] when listing the tools fails.
    pub async fn new(client: RunningService<RoleClient, H>) -> Result<Self, Error> {
        let listed = client.list_all_tools().await.map_err(failure)?;
        Ok(Self {
            specs: listed.into_iter().map(spec).collect(),
            client,
        })
    }

    /// The rmcp client, for the rest of the protocol: resources, prompts and so on.
    pub fn client(&self) -> &RunningService<RoleClient, H> {
        &self.client
    }

    /// Ends the connection, and with it the session or the process of the server. Dropping
    /// the tools does the same without waiting for it.
    ///
    /// # Errors
    ///
    /// [`Error::Tool`] when the client's task has failed.
    pub async fn close(self) -> Result<(), Error> {
        self.client.cancel().await.map_err(Error::tool)?;
        Ok(())
    }
}

impl<H: Service<RoleClient>> fmt::Debug for McpTools<H> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.specs.iter().map(|spec| &*spec.name).collect();
        formatter
            .debug_struct("McpTools")
            .field("tools", &names)
            .finish_non_exhaustive()
    }
}

impl<S, H: Service<RoleClient>> Tools<S> for McpTools<H> {
    fn specs(&self) -> Vec<ToolSpec> {
        self.specs.clone()
    }

    async fn call(
        &self,
        _: &Context<'_, S>,
        name: &str,
        arguments: &Value,
    ) -> Option<Result<String, Error>> {
        self.specs.iter().find(|spec| spec.name == name)?;
        let mut params = CallToolRequestParams::new(name.to_owned());
        params.arguments = arguments.as_object().cloned();
        let result = self.client.call_tool(params).await;
        Some(result.map(|result| text_of(&result)).map_err(failure))
    }
}

/// What the model is told about a tool the server listed.
fn spec(tool: Listed) -> ToolSpec {
    let description = tool
        .description
        .map(String::from)
        .or(tool.title)
        .unwrap_or_default();
    let parameters = Value::Object((*tool.input_schema).clone());
    ToolSpec::new(tool.name, description, parameters)
}

/// The error for a request that failed: an [`Error::Status`] when a failure status is the
/// cause, which lets a `Retry` tell a busy server from a refusal, and an [`Error::Tool`]
/// otherwise.
fn failure(error: ServiceError) -> Error {
    // The status is inside the HTTP transport's own error, not among the error's sources.
    let found = match &error {
        ServiceError::TransportSend(sent) => sent.error.downcast_ref(),
        _ => None,
    };
    let Some(StreamableHttpError::<reqwest::Error>::HttpStatus(found)) = found else {
        return Error::tool(error);
    };
    // Only the number of seconds is read, as in `Completions`.
    let seconds = found.retry_after.as_deref();
    let retry_after = seconds.and_then(|seconds| seconds.trim().parse().ok());
    Error::Status {
        status: found.status,
        message: error.to_string(),
        retry_after: retry_after.map(Duration::from_secs),
    }
}

/// What the model reads of a tool's result.
///
/// The result is read in the form it has on the wire, which the protocol fixes, so that this
/// doesn't depend on how rmcp lays out its types.
fn text_of(result: &CallToolResult) -> String {
    let result = serde_json::to_value(result).unwrap_or_default();
    let parts = result.get("content").and_then(Value::as_array);
    let texts: Vec<String> = parts
        .into_iter()
        .flatten()
        .filter_map(|part| {
            let text = |pointer: &str| part.pointer(pointer).and_then(Value::as_str);
            match text("/type")? {
                "text" => text("/text").map(str::to_owned),
                "resource" => text("/resource/text")
                    .map(str::to_owned)
                    .or_else(|| Some(format!("[resource left out: {}]", text("/resource/uri")?))),
                "resource_link" => Some(format!("[resource: {}]", text("/uri")?)),
                kind @ ("image" | "audio") => Some(format!("[{kind} left out]")),
                _ => None,
            }
        })
        .collect();
    match result.get("structuredContent") {
        Some(structured) if texts.is_empty() && !structured.is_null() => structured.to_string(),
        _ => texts.join("\n"),
    }
}
