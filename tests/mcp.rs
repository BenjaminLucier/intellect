//! The MCP tools, against an rmcp server in this process and an HTTP server on this machine.

use std::collections::HashMap;
use std::future::ready;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use intellect::rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ListToolsResult,
    PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerConfig, Tool,
};
use intellect::rmcp::service::RequestContext;
use intellect::rmcp::{
    ClientLifecycleMode, ClientServiceExt, ErrorData, RoleServer, ServerHandler, ServiceExt,
};
use intellect::{Context, Error, Mcp, McpTools, State, Tools};
use serde_json::{Value, json};
use tokio::process::Command;

/// An MCP server with the tools it was given. A call of a tool is answered with the result
/// of the same name, and a call without one is refused.
#[derive(Clone, Default)]
struct Server {
    tools: Vec<Value>,
    results: HashMap<&'static str, Value>,
    /// The name and arguments of every call it got.
    calls: Arc<Mutex<Vec<(String, Value)>>>,
}

impl Server {
    fn tool(mut self, tool: Value) -> Self {
        self.tools.push(tool);
        self
    }

    fn result(mut self, name: &'static str, result: Value) -> Self {
        self.results.insert(name, result);
        self
    }

    /// Runs the server and a client that starts with the handshake of the older revisions.
    async fn connect(self) -> McpTools {
        let (server, client) = tokio::io::duplex(4096);
        tokio::spawn(async move { self.serve(server).await.unwrap().waiting().await });
        McpTools::new(().serve(client).await.unwrap())
            .await
            .unwrap()
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> {
        let tools: Vec<Tool> = serde_json::from_value(self.tools.clone().into()).unwrap();
        ready(Ok(ListToolsResult::with_all_items(tools)))
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CallToolResponse, ErrorData>> {
        let arguments = request.arguments.map_or(Value::Null, Value::Object);
        let name = request.name.to_string();
        self.calls.lock().unwrap().push((name, arguments));
        let result = self
            .results
            .get(&*request.name)
            .map(|result| serde_json::from_value::<CallToolResult>(result.clone()).unwrap())
            .ok_or_else(|| ErrorData::internal_error("It broke.", None));
        ready(result.map(CallToolResponse::from))
    }
}

/// A tool as a server lists it.
fn listed(name: &str) -> Value {
    json!({
        "name": name,
        "description": format!("Does {name}."),
        "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}},
    })
}

/// A result that holds this text.
fn text(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}]})
}

/// Calls `name` of `tools` with `arguments`.
async fn call(tools: &McpTools, name: &str, arguments: Value) -> Option<Result<String, Error>> {
    let state = State::new(());
    let context = Context {
        thread_id: "thread",
        call_id: "call",
        state: &state,
    };
    tools.call(&context, name, &arguments).await
}

/// The names of the tools in `tools`.
fn names(tools: &McpTools) -> Vec<String> {
    let specs = Tools::<()>::specs(tools);
    specs.into_iter().map(|spec| spec.name).collect()
}

#[tokio::test]
async fn it_tells_the_model_what_the_server_lists() {
    let untitled = json!({"name": "fetch", "title": "Fetch a page", "inputSchema": {
        "type": "object",
    }});
    let server = Server::default().tool(listed("search")).tool(untitled);

    let tools = server.connect().await;

    let specs = Tools::<()>::specs(&tools);
    assert_eq!(names(&tools), ["search", "fetch"]);
    assert_eq!(specs[0].description, "Does search.");
    assert_eq!(specs[0].parameters["properties"]["query"]["type"], "string");
    assert!(!specs[0].sequential);
    // A tool without a description is described by its title.
    assert_eq!(specs[1].description, "Fetch a page");
    assert_eq!(specs[1].parameters, json!({"type": "object"}));
}

#[tokio::test]
async fn a_call_sends_the_name_and_arguments_and_returns_the_text() {
    let result = json!({
        "content": [
            {"type": "text", "text": "First."},
            {"type": "image", "data": "AAAA", "mimeType": "image/png"},
            {"type": "resource", "resource": {"uri": "file:///a", "text": "Second."}},
            {"type": "resource_link", "uri": "file:///b", "name": "b"},
        ],
        "structuredContent": {"ignored": true},
    });
    let server = Server::default()
        .tool(listed("search"))
        .result("search", result);
    let tools = server.clone().connect().await;

    let read = call(&tools, "search", json!({"query": "office"})).await;

    assert_eq!(
        read.unwrap().unwrap(),
        "First.\n[image left out]\nSecond.\n[resource: file:///b]"
    );
    let calls = server.calls.lock().unwrap();
    assert_eq!(*calls, [("search".to_owned(), json!({"query": "office"}))]);
}

#[tokio::test]
async fn a_result_with_only_structured_content_is_given_as_json() {
    let server = Server::default().tool(listed("count")).result(
        "count",
        json!({"content": [], "structuredContent": {"count": 3}}),
    );
    let tools = server.connect().await;

    let read = call(&tools, "count", json!({})).await.unwrap().unwrap();

    assert_eq!(read, r#"{"count":3}"#);
}

#[tokio::test]
async fn a_tools_own_failure_is_text_for_the_model() {
    let failed = json!({
        "content": [{"type": "text", "text": "The date must be in the future."}],
        "isError": true,
    });
    let server = Server::default()
        .tool(listed("book"))
        .result("book", failed);
    let tools = server.connect().await;

    let read = call(&tools, "book", json!({})).await.unwrap().unwrap();

    assert_eq!(read, "The date must be in the future.");
}

#[tokio::test]
async fn a_refused_request_is_a_tool_error() {
    let tools = Server::default().tool(listed("search")).connect().await;

    let refused = call(&tools, "search", json!({}))
        .await
        .unwrap()
        .unwrap_err();

    let Error::Tool(cause) = refused else {
        panic!("not a tool error: {refused:?}");
    };
    assert!(cause.to_string().contains("It broke."), "{cause}");
}

#[tokio::test]
async fn a_tool_that_is_not_the_servers_is_not_called() {
    let server = Server::default().tool(listed("search"));
    let tools = server.clone().connect().await;

    assert!(call(&tools, "fetch", json!({})).await.is_none());
    assert_eq!(*server.calls.lock().unwrap(), []);
}

#[tokio::test]
async fn a_client_of_the_newest_revision_works_and_closes() {
    let server = Server::default()
        .tool(listed("search"))
        .result("search", text("found"));
    let (server_side, client_side) = tokio::io::duplex(4096);
    tokio::spawn(async move { server.serve(server_side).await.unwrap().waiting().await });
    let lifecycle = ClientLifecycleMode::Discover {
        preferred_versions: vec![ProtocolVersion::V_2026_07_28],
    };
    let client = ().serve_with_lifecycle(client_side, lifecycle).await;

    let tools = McpTools::new(client.unwrap()).await.unwrap();

    let read = call(&tools, "search", json!({})).await.unwrap().unwrap();
    assert_eq!(read, "found");
    assert!(!tools.client().is_closed());
    tools.close().await.unwrap();
}

/// What the HTTP server got in one request.
struct Got {
    /// The headers, with their names in lower case.
    headers: HashMap<String, String>,
    /// The body, or null where there was none.
    body: Value,
}

/// An MCP server over HTTP on this machine, of the kind that wants the handshake of the
/// older revisions. It has one tool, `search`, and answers a call of it with `status` and no
/// body. It reports each request it got.
fn serve_http(status: u16) -> (String, Receiver<Got>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/mcp", listener.local_addr().unwrap());
    let (sender, receiver) = channel();

    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let posted = line.starts_with("POST");

            let mut headers = HashMap::new();
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                let Some((name, value)) = line.trim_end().split_once(':') else {
                    break;
                };
                headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
            }
            let length = headers
                .get("content-length")
                .map_or(0, |length| length.parse().unwrap());
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);

            let result = |result: Value| {
                let answer = json!({"jsonrpc": "2.0", "id": body["id"], "result": result});
                (200, answer.to_string())
            };
            let (status, answer) = match body["method"].as_str() {
                // Only a POST is taken: no stream of the server's own, no end of session.
                _ if !posted => (405, String::new()),
                Some("initialize") => result(json!({
                    "protocolVersion": "2025-11-25",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "old", "version": "1.0.0"},
                })),
                Some("tools/list") => result(json!({"tools": [listed("search")]})),
                Some("tools/call") => (status, String::new()),
                Some(method) if method.starts_with("notifications/") => (202, String::new()),
                // Anything of the newer revisions, `server/discover` first of all.
                _ => (400, "Bad Request".to_owned()),
            };
            write!(
                reader.get_mut(),
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\nretry-after: 7\r\nconnection: close\r\n\r\n{answer}",
                answer.len(),
            )
            .unwrap();
            // The test may be over, and no longer listening.
            let _ = sender.send(Got { headers, body });
        }
    });
    (address, receiver)
}

#[tokio::test]
async fn it_connects_over_http_and_reports_a_busy_server_by_its_status() {
    let (address, got) = serve_http(503);

    let tools = Mcp::http(address).bearer("secret").connect().await.unwrap();
    assert_eq!(names(&tools), ["search"]);
    let busy = call(&tools, "search", json!({"query": "x"})).await;

    let busy = busy.unwrap().unwrap_err();
    let Error::Status {
        status,
        retry_after,
        ..
    } = busy
    else {
        panic!("not a status: {busy:?}");
    };
    assert_eq!(status, 503);
    assert_eq!(retry_after, Some(std::time::Duration::from_secs(7)));

    let got: Vec<Got> = got.try_iter().collect();
    assert!(
        got.iter().all(
            |got| got.headers.get("authorization").map(String::as_str) == Some("Bearer secret")
        )
    );
    let called = got.iter().find(|got| got.body["method"] == "tools/call");
    assert_eq!(
        called.unwrap().body["params"]["arguments"],
        json!({"query": "x"})
    );
}

#[tokio::test]
async fn a_server_that_cannot_be_reached_or_run_is_a_tool_error() {
    let unreachable = Mcp::http("http://127.0.0.1:9/mcp").connect().await;
    assert!(
        matches!(unreachable, Err(Error::Tool(_))),
        "{unreachable:?}"
    );

    let missing = Mcp::command(Command::new("/no/such/mcp-server"));
    let missing = missing.connect().await;
    assert!(matches!(missing, Err(Error::Tool(_))), "{missing:?}");
}

fn assert_send<T: Send>(_: &T) {}

/// Never run: it only checks the type of the future a call makes.
fn a_call_is_send<'a>(tools: &'a McpTools, context: &'a Context<'a, ()>) {
    assert_send(&tools.call(context, "search", &Value::Null));
}

#[test]
fn connecting_and_calling_can_run_on_another_thread() {
    assert_send(&Mcp::http("http://127.0.0.1:9/mcp").connect());
    let _ = a_call_is_send;
}

/// Lists the tools of a real server: the one at `INTELLECT_LIVE_MCP_URL`, with the bearer
/// token in `INTELLECT_LIVE_MCP_TOKEN` where it wants one, or the one that the command in
/// `INTELLECT_LIVE_MCP_COMMAND` runs (the program and its arguments, split at spaces). It then
/// calls the tool named in `INTELLECT_LIVE_MCP_CALL` with the JSON in
/// `INTELLECT_LIVE_MCP_ARGUMENTS`, where those are set. Run with `--run-ignored`.
#[tokio::test]
#[ignore = "talks to a real server"]
async fn it_lists_the_tools_of_a_real_server() {
    let server = if let Ok(command) = std::env::var("INTELLECT_LIVE_MCP_COMMAND") {
        let mut words = command.split_whitespace();
        let mut command = Command::new(words.next().expect("the command is empty"));
        command.args(words);
        Mcp::command(command)
    } else {
        let url = std::env::var("INTELLECT_LIVE_MCP_URL").expect("no server is set");
        let server = Mcp::http(url);
        match std::env::var("INTELLECT_LIVE_MCP_TOKEN") {
            Ok(token) => server.bearer(token),
            Err(_) => server,
        }
    };

    let tools = server.connect().await.unwrap();

    let names = names(&tools);
    println!("{names:?}");
    assert_ne!(names, Vec::<String>::new());
    if let Ok(name) = std::env::var("INTELLECT_LIVE_MCP_CALL") {
        let arguments = std::env::var("INTELLECT_LIVE_MCP_ARGUMENTS").unwrap_or("{}".into());
        let arguments = serde_json::from_str(&arguments).unwrap();
        let read = call(&tools, &name, arguments).await.unwrap().unwrap();
        println!("{}", read.chars().take(300).collect::<String>());
        assert_ne!(read, "");
    }
    tools.close().await.unwrap();
}
