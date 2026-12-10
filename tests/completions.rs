//! The `OpenAI`-compatible client, against a server on this machine.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use intellect::{
    Assistant, Completions, Embed, Error, Message, Model, Output, Reasoning, Request, ToolCall,
    ToolResult, ToolSpec, Usage,
};
use serde_json::{Value, json};

/// What the server got: the path, the `authorization` header and the body.
struct Got {
    path: String,
    authorization: Option<String>,
    body: Value,
}

/// A server on this machine that answers one request with `status` and `reply`.
fn serve(status: u16, reply: Value) -> (String, Receiver<Got>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1/", listener.local_addr().unwrap());
    let (sender, receiver) = channel();

    thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);

        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let path = line.split(' ').nth(1).unwrap().to_owned();

        let (mut length, mut authorization) = (0, None);
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            let Some((name, value)) = line.trim_end().split_once(':') else {
                break;
            };
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse().unwrap(),
                "authorization" => authorization = Some(value.trim().to_owned()),
                _ => {}
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let got = Got {
            path,
            authorization,
            body: serde_json::from_slice(&body).unwrap(),
        };

        let reply = reply.to_string();
        write!(
            reader.get_mut(),
            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
             connection: close\r\n\r\n{reply}",
            reply.len()
        )
        .unwrap();
        sender.send(got).unwrap();
    });
    (address, receiver)
}

/// A request that uses every part of the format. `details` is the earlier reply's reasoning data.
fn full_request(details: &Value) -> Request {
    let mut request = Request {
        system: "Be brief.".into(),
        messages: vec![
            Message::user("When does the office close?"),
            Message::Assistant(Assistant {
                text: String::new(),
                tool_calls: vec![ToolCall::new(
                    "call_1",
                    "search",
                    json!({"query": "office"}),
                )],
                reasoning: Some(Reasoning {
                    text: "Not sent back.".into(),
                    data: Some(details.clone()),
                }),
            }),
            Message::Tool(ToolResult::ok("call_1", "Nothing found.")),
        ],
        tools: vec![ToolSpec::new(
            "search",
            "Searches.",
            json!({"type": "object"}),
        )],
        output: Some(Output {
            name: "answer".into(),
            schema: json!({"type": "object"}),
        }),
        ..Request::default()
    };
    request.extra.insert("temperature".into(), json!(0.2));
    request.extra.insert("model".into(), json!("overridden"));
    request
}

#[tokio::test]
async fn a_request_is_sent_and_a_reply_read_in_the_chat_completions_format() {
    let (address, got) = serve(
        200,
        json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": null,
                    "reasoning": "I should look.",
                    "reasoning_details": [{"type": "reasoning.encrypted", "data": "abc"}],
                    "tool_calls": [{
                        "id": "call_2",
                        "type": "function",
                        "function": {"name": "search", "arguments": "{\"query\":\"hours\"}"}
                    }]
                }
            }],
            "usage": {"prompt_tokens": 40, "completion_tokens": 9, "total_tokens": 49}
        }),
    );
    let details = json!([{"type": "reasoning.encrypted", "data": "old"}]);
    let request = full_request(&details);

    let model = Completions::new(address, "some-model").api_key("test-key");
    let response = model.complete(&request).await.unwrap();

    assert_eq!(
        response.message,
        Assistant {
            text: String::new(),
            tool_calls: vec![ToolCall::new("call_2", "search", json!({"query": "hours"}))],
            reasoning: Some(Reasoning {
                text: "I should look.".into(),
                data: Some(json!([{"type": "reasoning.encrypted", "data": "abc"}])),
            }),
        }
    );
    assert_eq!(
        response.usage,
        Usage {
            input_tokens: 40,
            output_tokens: 9
        }
    );

    let got = got.recv().unwrap();
    assert_eq!(got.path, "/v1/chat/completions");
    assert_eq!(got.authorization.as_deref(), Some("Bearer test-key"));
    assert_eq!(
        got.body,
        json!({
            "model": "some-model",
            "temperature": 0.2,
            "messages": [
                {"role": "system", "content": "Be brief."},
                {"role": "user", "content": "When does the office close?"},
                {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {"name": "search", "arguments": "{\"query\":\"office\"}"}
                    }],
                    "reasoning_details": details
                },
                {"role": "tool", "tool_call_id": "call_1", "content": "Nothing found."}
            ],
            "tools": [{
                "type": "function",
                "function": {
                    "name": "search",
                    "description": "Searches.",
                    "parameters": {"type": "object"}
                }
            }],
            "response_format": {
                "type": "json_schema",
                "json_schema": {"name": "answer", "schema": {"type": "object"}}
            }
        })
    );
}

#[tokio::test]
async fn a_plain_reply_has_no_reasoning_and_no_key_is_sent_without_one() {
    let (address, got) = serve(
        200,
        json!({"choices": [{"message": {"role": "assistant", "content": "Paris"}}]}),
    );
    let request = Request {
        messages: vec![Message::user("Capital of France?")],
        ..Request::default()
    };

    let response = Completions::new(address, "m")
        .complete(&request)
        .await
        .unwrap();

    assert_eq!(response.message, Assistant::text("Paris"));
    assert_eq!(response.usage, Usage::default());
    let got = got.recv().unwrap();
    assert_eq!(got.authorization, None);
    assert_eq!(
        got.body,
        json!({"model": "m", "messages": [{"role": "user", "content": "Capital of France?"}]})
    );
}

#[tokio::test]
async fn an_error_status_is_a_model_error_with_the_servers_words() {
    let (address, _got) = serve(429, json!({"error": {"message": "slow down"}}));

    let error = Completions::new(address, "m")
        .complete(&Request::default())
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Model(_)));
    let cause = std::error::Error::source(&error).unwrap().to_string();
    assert!(
        cause.contains("429") && cause.contains("slow down"),
        "{cause}"
    );
}

#[tokio::test]
async fn vectors_come_back_in_the_order_of_the_texts() {
    let (address, got) = serve(
        200,
        json!({"data": [
            {"index": 1, "embedding": [0.0, 1.0]},
            {"index": 0, "embedding": [1.0, 0.0]}
        ]}),
    );
    let model = Completions::new(address, "m").embedding_model("embedder");

    let vectors = model.embed(&["first", "second"]).await.unwrap();

    assert_eq!(vectors, [[1.0, 0.0], [0.0, 1.0]]);
    let got = got.recv().unwrap();
    assert_eq!(got.path, "/v1/embeddings");
    assert_eq!(
        got.body,
        json!({"model": "embedder", "input": ["first", "second"]})
    );
}

#[tokio::test]
async fn embedding_needs_an_embedding_model() {
    let error = Completions::new("http://127.0.0.1:9", "m")
        .embed(&["text"])
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Model(_)));
}

#[test]
fn the_key_is_not_in_the_debug_output() {
    let model = Completions::new("http://localhost", "m").api_key("secret-key");

    assert!(!format!("{model:?}").contains("secret-key"));
}

/// A run on the shipped pieces can be given to `tokio::spawn`, which needs a `Send` future.
#[test]
fn a_run_on_the_shipped_pieces_is_send() {
    fn assert_send<T: Send>(_: &T) {}

    let store = intellect::MemoryStore::new();
    let echo = intellect::FnTool::new(
        "echo",
        "Says it back.",
        json!({"type": "object"}),
        async |arguments: Value| Ok::<_, Error>(arguments),
    );
    let helper = intellect::Agent::new(Completions::new("http://localhost", "m"))
        .into_tool("helper", "Helps.");
    let agent = intellect::Agent::new(Completions::new("http://localhost", "m"))
        .tool(echo)
        .tool(helper)
        .store(&store);
    let mut thread = intellect::Thread::new().with_state(0_u32);

    assert_send(&agent.run(&mut thread));
}
