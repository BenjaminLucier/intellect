# The Completions client

`Completions` is the `Model` this crate ships: a client for any server that speaks the OpenAI chat
completions format. OpenAI, OpenRouter, Ollama, vLLM and llama.cpp all do. It is also an `Embed`,
for the same servers' embeddings format ([Embeddings](embeddings.md)). It is behind the
`completions` feature and needs a Tokio runtime, as reqwest, the HTTP client underneath, does.

## Setting it up

```rust,ignore
{{#rustdoc_include ../../examples/completions_client.rs:setup}}
```

- `Completions::new` takes the base URL, the part before `/chat/completions`, and the model's
  name. A trailing `/` on the URL is dropped.
- `api_key` sends a key as a bearer token. Without one, no `Authorization` header is sent, which
  is what a local server usually wants.
- `embedding_model` sets the model `Embed::embed` asks for.

Building the client sends nothing. The key isn't in its `Debug` output, so logging the client
doesn't leak it:

```rust,ignore
{{#rustdoc_include ../../examples/completions_client.rs:debug}}
```

## What it sends

Each call posts one request body to `/chat/completions`:

- the agent's `extra` parameters first, so the request's own fields win over them;
- the model's name;
- the system prompt as a `system` message, when there is one, then the thread's messages;
- the tools as `function` tools, when there are any;
- a structured reply's schema as a strict `json_schema` response format, when there is one.

`Model::complete` asks for the reply in one piece. `Model::stream` asks for server-sent events and
for the usage at the end (`stream_options.include_usage`), and hands each piece of text and
reasoning to the sink as it arrives. The agent picks one or the other ([Streaming](streaming.md)).

## Reasoning

A reasoning model's thinking comes back as `reasoning` or `reasoning_content` text, which becomes
`Reasoning::text`. Some servers also send `reasoning_details`, which become `Reasoning::data` and
are sent back with the message on later calls, so the model keeps its train of thought across tool
calls. The text alone is never sent back.

## Structured output

A request's `Output` is sent as a strict `json_schema` response format, so the server holds the
reply to the schema. Strict schemas have rules of their own: every object needs
`"additionalProperties": false` and all its properties listed as required. `Agent::extract` writes
such a schema for you; one you pass to `Agent::extract_with` must follow the rules itself
([Structured answers](structured.md)).

## When it fails

```rust,ignore
{{#rustdoc_include ../../examples/completions_client.rs:unreachable}}
```

- A failure status from the server is an `Error::Status`, with the status code, the body as the
  server sent it, and the `retry-after` header's seconds where the server sent them. A date in
  that header is not read.
- Anything else is an `Error::Model`: a connection that failed, a reply that couldn't be read, a
  200 reply whose body holds an `error`, a stream with no events, or embeddings whose count
  doesn't match the texts sent.
- `embed` without an embedding model set is an `Error::Model`, before any request is made.

Put a `Retry` around the client to try a busy server again, and a `Timeout` to give up on a slow
one ([Retries and timeouts](retries.md)).

## Options

| Method | What it does | Default |
|---|---|---|
| `api_key` | sends a bearer token | no key |
| `embedding_model` | the model for `embed` | none: `embed` fails |
| `Agent::extra` | adds a parameter to every request body, such as `temperature` | none |
