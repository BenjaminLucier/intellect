//! The `OpenAI`-compatible client, against a server on this machine.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use intellect::{
    Assistant, Completions, Delta, Embed, Error, Message, Model, Output, Reasoning, Request,
    ToolCall, ToolResult, ToolSpec, Usage,
};
use serde_json::{Value, json};

/// What the server got: the path, the `authorization` header and the body.
struct Got {
    path: String,
    authorization: Option<String>,
    body: Value,
}

/// A server on this machine that answers one request with `status` and `reply`.
fn serve(status: u16, reply: &Value) -> (String, Receiver<Got>) {
    serve_parts(
        status,
        "application/json",
        vec![reply.to_string().into_bytes()],
    )
}

/// A server on this machine that answers one request with `status` and a body sent in `parts`,
/// each in its own write.
fn serve_parts(
    status: u16,
    content_type: &'static str,
    parts: Vec<Vec<u8>>,
) -> (String, Receiver<Got>) {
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

        let length: usize = parts.iter().map(Vec::len).sum();
        let stream = reader.get_mut();
        write!(
            stream,
            "HTTP/1.1 {status} X\r\ncontent-type: {content_type}\r\ncontent-length: {length}\r\n\
             connection: close\r\n\r\n"
        )
        .unwrap();
        for part in parts {
            stream.write_all(&part).unwrap();
            stream.flush().unwrap();
            thread::sleep(Duration::from_millis(5));
        }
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
        &json!({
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
                "json_schema": {"name": "answer", "strict": true, "schema": {"type": "object"}}
            }
        })
    );
}

#[tokio::test]
async fn a_plain_reply_has_no_reasoning_and_no_key_is_sent_without_one() {
    let (address, got) = serve(
        200,
        &json!({"choices": [{"message": {"role": "assistant", "content": "Paris"}}]}),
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

/// A body of server-sent events, one for each of `events`, cut in two at `cut` bytes.
fn events(events: &[&str], cut: usize) -> Vec<Vec<u8>> {
    let body = events.join("\n\n") + "\n\n";
    let (first, second) = body.as_bytes().split_at(cut.min(body.len()));
    vec![first.to_vec(), second.to_vec()]
}

#[tokio::test]
async fn a_streamed_reply_arrives_in_pieces_and_adds_up_to_the_whole() {
    let lines = [
        r#"data: {"choices":[{"delta":{"role":"assistant","reasoning":"Let me "}}]}"#,
        r#"data: {"choices":[{"delta":{"reasoning":"look.","reasoning_details":[{"id":"r1"}]}}]}"#,
        r#"data: {"choices":[{"delta":{"content":"Caf"}}]}"#,
        ": keep-alive",
        r#"data: {"choices":[{"delta":{"content":"é at five."}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"search","arguments":""}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"query\":"}}]}}]}"#,
        r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"hours\"}"}},{"index":1,"id":"call_2","function":{"name":"clock","arguments":""}}]}}]}"#,
        r#"data: {"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":7}}"#,
        "data: [DONE]",
    ];
    // The cut falls inside the two bytes of "é".
    let cut = lines[..4].iter().map(|line| line.len() + 2).sum::<usize>()
        + lines[4].find('é').unwrap()
        + 1;
    let (address, got) = serve_parts(200, "text/event-stream", events(&lines, cut));
    let request = Request {
        messages: vec![Message::user("When does the café close?")],
        ..Request::default()
    };

    let mut deltas = Vec::new();
    let response = Completions::new(address, "m")
        .stream(&request, &mut deltas)
        .await
        .unwrap();

    assert_eq!(
        deltas,
        [
            Delta::Reasoning("Let me ".into()),
            Delta::Reasoning("look.".into()),
            Delta::Text("Caf".into()),
            Delta::Text("é at five.".into()),
        ]
    );
    assert_eq!(
        response.message,
        Assistant {
            text: "Café at five.".into(),
            tool_calls: vec![
                ToolCall::new("call_1", "search", json!({"query": "hours"})),
                ToolCall::new("call_2", "clock", json!({})),
            ],
            reasoning: Some(Reasoning {
                text: "Let me look.".into(),
                data: Some(json!([{"id": "r1"}])),
            }),
        }
    );
    assert_eq!(
        response.usage,
        Usage {
            input_tokens: 12,
            output_tokens: 7
        }
    );
    assert_eq!(
        got.recv().unwrap().body,
        json!({
            "model": "m",
            "messages": [{"role": "user", "content": "When does the café close?"}],
            "stream": true,
            "stream_options": {"include_usage": true}
        })
    );
}

#[tokio::test]
async fn an_error_in_a_stream_is_a_model_error() {
    let lines = [
        r#"data: {"choices":[{"delta":{"content":"Caf"}}]}"#,
        r#"data: {"error":{"message":"overloaded"}}"#,
    ];
    let (address, _got) = serve_parts(200, "text/event-stream", events(&lines, 10));

    let mut deltas = Vec::new();
    let error = Completions::new(address, "m")
        .stream(&Request::default(), &mut deltas)
        .await
        .unwrap_err();

    assert_eq!(deltas, [Delta::Text("Caf".into())]);
    let cause = std::error::Error::source(&error).unwrap().to_string();
    assert!(cause.contains("overloaded"), "{cause}");
}

#[tokio::test]
async fn streamed_pieces_of_one_reasoning_detail_join_into_one() {
    let lines = [
        r#"data: {"choices":[{"delta":{"reasoning_details":[{"type":"reasoning.text","index":0,"format":"f","text":"I'm pic","signature":null}]}}]}"#,
        r#"data: {"choices":[{"delta":{"reasoning_details":[{"type":"reasoning.text","index":0,"format":"f","text":"king."}]}}]}"#,
        r#"data: {"choices":[{"delta":{"reasoning_details":[{"type":"reasoning.text","index":0,"format":"f","signature":"sig"}]}}]}"#,
        r#"data: {"choices":[{"delta":{"reasoning_details":[{"type":"reasoning.encrypted","index":1,"data":"ab"},{"type":"reasoning.encrypted","index":1,"data":"cd"}]}}]}"#,
        r#"data: {"choices":[{"delta":{"reasoning_details":[{"type":"other"}]}}]}"#,
        r#"data: {"choices":[{"delta":{"reasoning_details":[{"type":"other"}]}}]}"#,
    ];
    let (address, _got) = serve_parts(200, "text/event-stream", events(&lines, 10));

    let response = Completions::new(address, "m")
        .stream(&Request::default(), &mut Vec::new())
        .await
        .unwrap();

    assert_eq!(
        response.message.reasoning.unwrap().data.unwrap(),
        json!([
            {"type": "reasoning.text", "index": 0, "format": "f", "text": "I'm picking.",
             "signature": "sig"},
            {"type": "reasoning.encrypted", "index": 1, "data": "abcd"},
            {"type": "other"},
            {"type": "other"}
        ])
    );
}

#[tokio::test]
async fn an_error_in_a_successful_answer_is_a_model_error() {
    let (address, _got) = serve(
        200,
        &json!({"error": {"message": "the provider timed out"}}),
    );

    let error = Completions::new(address, "m")
        .complete(&Request::default())
        .await
        .unwrap_err();

    let cause = std::error::Error::source(&error).unwrap().to_string();
    assert!(cause.contains("the provider timed out"), "{cause}");
}

#[tokio::test]
async fn a_stream_with_no_events_is_a_model_error() {
    let (address, _got) = serve_parts(200, "text/event-stream", events(&["data: [DONE]"], 3));

    let mut deltas = Vec::new();
    let error = Completions::new(address, "m")
        .stream(&Request::default(), &mut deltas)
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Model(_)));
    assert_eq!(deltas, []);
}

#[tokio::test]
async fn a_failure_status_is_an_error_with_the_status_and_the_servers_words() {
    let reply = json!({"error": {"message": "slow down"}});
    let (address, _got) = serve(429, &reply);
    let error = Completions::new(address, "m")
        .complete(&Request::default())
        .await
        .unwrap_err();

    let Error::Status {
        status,
        message,
        retry_after,
    } = &error
    else {
        panic!("not a status error: {error:?}");
    };
    assert_eq!(*status, 429);
    assert_eq!(*message, reply.to_string());
    assert_eq!(*retry_after, None);
    assert!(error.to_string().starts_with("the server answered 429: "));

    // A second header rides along with the content type. A stream and an embedding fail the
    // same way.
    let headers = "application/json\r\nretry-after: 7";
    let (address, _got) = serve_parts(503, headers, vec![b"busy".to_vec()]);
    let error = Completions::new(address, "m")
        .stream(&Request::default(), &mut Vec::new())
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        Error::Status { status: 503, retry_after: Some(wait), .. } if wait.as_secs() == 7
    ));

    let (address, _got) = serve_parts(400, "text/plain", vec![b"no such model".to_vec()]);
    let error = Completions::new(address, "m")
        .embedding_model("e")
        .embed(&["a"])
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Status { status: 400, .. }));
}

#[tokio::test]
async fn vectors_come_back_in_the_order_of_the_texts() {
    let (address, got) = serve(
        200,
        &json!({"data": [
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
