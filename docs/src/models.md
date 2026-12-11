# Models and messages

A **model**, in this crate, is anything that implements the `Model` trait: it takes one `Request`
and returns one `Response`. That is all the crate needs from a provider. You implement it for a
client of your own, use the shipped `Completions` client, or wrap another model to add behaviour.
This chapter describes the trait and the data that goes in and out of it.

## A model of your own

`Model` has one required method, `complete`. Here is a stand-in that gives replies written in
advance and keeps the requests it was sent, the kind of model the examples in this book use:

```rust,ignore
{{#rustdoc_include ../../examples/models.rs:script}}
```

Calling it directly:

```rust,ignore
{{#rustdoc_include ../../examples/models.rs:complete}}
```

The trait uses `async fn` without a `Send` bound, so a model may hold things that can't cross
threads and still work on a single-threaded runtime. The reason is in
[Design decisions](design.md#no-send-bound-in-the-traits).

## The request

A `Request` is everything one model call is given:

| Field | What it holds |
|---|---|
| `system` | the system prompt |
| `messages` | the conversation so far, a `Vec<Message>` |
| `tools` | a `ToolSpec` for each tool the model may call |
| `output` | the shape a structured reply must have, an `Option<Output>` |
| `extra` | parameters only some providers know, such as a temperature, as JSON |

The agent builds a new request for every call, from its system prompt, the thread's messages and
its tools, and throws it away afterwards. A model sends the `extra` parameters it understands and
ignores the rest.

`Request::add_context` appends text to the system prompt for one call, in a tagged block. It is how
a hook gives the model retrieved documents without saving them in the conversation
([Hooks](hooks.md#adding-to-a-request)).

## Messages

A `Message` is one entry in a conversation, and has three kinds:

- `Message::User`: what the person, or the calling program, said. `Message::user` makes one.
- `Message::Assistant`: the model's reply, an `Assistant`.
- `Message::Tool`: what a tool returned for one of the model's calls, a `ToolResult`.

The system prompt isn't a message: it belongs to the request, so changing it never rewrites the
conversation.

An `Assistant` reply has `text`, `tool_calls` and an optional `reasoning`. `Assistant::text` makes
a reply of only text, and `Assistant::calls` one that only calls tools. A reply with no tool calls
is an answer; a reply with tool calls asks for them to be run first.

A `ToolCall` has the model's `id` for the call, the tool's `name` and its `arguments` as JSON. A
`ToolResult` carries the same id back as `call_id`, with the `content` the model reads and an
`is_error` flag. `ToolResult::ok` and `ToolResult::error` make the two kinds.

`Reasoning` is a reasoning model's thinking: its `text`, where the provider shows it, and `data`,
whatever the provider wants sent back with the next request. Only the model that made the data
reads it.

Messages are serde data, tagged by their role:

```rust,ignore
{{#rustdoc_include ../../examples/models.rs:json}}
```

Empty tool calls and a missing reasoning are left out of the JSON, and read back as empty.

## The response

A `Response` is the reply, `message`, and the tokens the call used, `usage`. `Usage` counts
`input_tokens` and `output_tokens` (thinking included), and is zero when the provider didn't say.
`Response` implements `From<Assistant>` with zero usage, which is what most stand-ins need.

## Streaming

`Model::stream` is the second method. It gives each piece of the reply to a `DeltaSink` as it
arrives, and returns the whole reply at the end. It has a default: call `complete` and hand over
the reply in one piece. A model that can't stream needs nothing more. A `Vec<Delta>` is a sink
that keeps the pieces:

```rust,ignore
{{#rustdoc_include ../../examples/models.rs:stream}}
```

[Streaming](streaming.md) shows a model that writes its reply in pieces, and how an agent hands
them to hooks.

## Wrapping a model

A type that holds a model and is a model can change every call: try another provider when one
fails, cache replies, count tokens, log. Here is a fallback:

```rust,ignore
{{#rustdoc_include ../../examples/models.rs:fallback}}
```

```rust,ignore
{{#rustdoc_include ../../examples/models.rs:wrap}}
```

`&M` is a model whenever `M` is, so an agent can borrow a model that you keep using elsewhere, as
the examples do to read the requests afterwards. This crate ships two wrappers, `Retry` and
`Timeout` ([Retries and timeouts](retries.md)).

## When it fails

`complete` returns `Error::Model` when there is no reply: the connection failed, or the reply
couldn't be read. A model whose server answered with a failure status returns `Error::Status`
instead, with the status, the server's message and how long it asked callers to wait. That lets a
`Retry` tell a busy server from a bad request. [Errors](errors.md) lists every kind.
