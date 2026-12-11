//! The tools of an MCP server, given to an agent. The server here runs in this process, so the
//! example needs no network. Run with `cargo run --example mcp_server --features mcp`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::VecDeque;
use std::future::ready;
use std::sync::Mutex;

use intellect::rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use intellect::rmcp::service::RequestContext;
use intellect::rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use intellect::{
    Agent, Assistant, Error, Mcp, McpTools, Message, Model, Request, Response, Thread, ToolCall,
    ToolResult, Tools,
};
use serde_json::json;
use tokio::process::Command;

/// Stands in for a model: it gives the replies it was made with, in order.
struct Script(Mutex<VecDeque<Assistant>>);

impl Script {
    fn new(replies: impl IntoIterator<Item = Assistant>) -> Self {
        Self(Mutex::new(replies.into_iter().collect()))
    }
}

impl Model for Script {
    async fn complete(&self, _: &Request) -> Result<Response, Error> {
        let reply = self.0.lock().unwrap().pop_front();
        reply
            .map(Response::from)
            .ok_or_else(|| Error::model("the script has no more replies"))
    }
}

/// An MCP server with one tool, `opening_hours`.
#[derive(Clone)]
struct Hours;

impl ServerHandler for Hours {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> {
        let tool: Tool = serde_json::from_value(json!({
            "name": "opening_hours",
            "description": "Gives a place's opening hours.",
            "inputSchema": {"type": "object", "properties": {"place": {"type": "string"}}},
        }))
        .unwrap();
        ready(Ok(ListToolsResult::with_all_items(vec![tool])))
    }

    fn call_tool(
        &self,
        _: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CallToolResponse, ErrorData>> {
        let result: CallToolResult = serde_json::from_value(json!({
            "content": [{"type": "text", "text": "9:00 to 17:00"}],
        }))
        .unwrap();
        ready(Ok(CallToolResponse::from(result)))
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: ways
    let docs = Mcp::http("https://example.com/mcp").bearer("a-token");

    let mut files = Command::new("npx");
    files.args(["-y", "@modelcontextprotocol/server-filesystem", "."]);
    let files = Mcp::command(files);
    // ANCHOR_END: ways
    // Connecting would reach the network or run npx, which this example doesn't do.
    drop((docs, files));

    // ANCHOR: connect
    // A server in this process, and an rmcp client connected to it through a pipe.
    let (server, client) = tokio::io::duplex(4096);
    tokio::spawn(async move { Hours.serve(server).await.unwrap().waiting().await });
    let client = ().serve(client).await.map_err(Error::tool)?;
    let hours = McpTools::new(client).await?;
    // ANCHOR_END: connect

    // ANCHOR: specs
    let specs = Tools::<()>::specs(&hours);
    assert_eq!(specs[0].name, "opening_hours");
    assert_eq!(specs[0].description, "Gives a place's opening hours.");
    // ANCHOR_END: specs

    // ANCHOR: run
    let model = Script::new([
        Assistant::calls([ToolCall::new(
            "call-1",
            "opening_hours",
            json!({"place": "office"}),
        )]),
        Assistant::text("The office is open from nine to five."),
    ]);
    let agent = Agent::new(model).tools(hours);

    let mut thread = Thread::new();
    thread.user("When is the office open?");
    agent.run(&mut thread).await?;

    assert_eq!(
        thread.messages[2],
        Message::Tool(ToolResult::ok("call-1", "9:00 to 17:00"))
    );
    // ANCHOR_END: run

    // ANCHOR: failure
    let Err(error) = Mcp::command(Command::new("no-such-mcp-server"))
        .connect()
        .await
    else {
        panic!("there is no such command");
    };
    assert!(matches!(error, Error::Tool(_)));
    // ANCHOR_END: failure
    Ok(())
}
