# MCP servers

The [Model Context Protocol](https://modelcontextprotocol.io) (MCP) is a standard way for a
program to offer tools to models. With the `mcp` feature, `Mcp` connects to an MCP server, reached
over HTTP or run as a command, and returns its tools as `McpTools`, a set of tools like any other.
Reach for it to give an agent tools someone else maintains: a documentation search, a file system,
an issue tracker.

## Connecting

The two ways in, a URL or a command:

```rust,ignore
{{#rustdoc_include ../../examples/mcp_server.rs:ways}}
```

- `Mcp::http` reaches a server over the Streamable HTTP transport. `bearer` sends a token with
  every request.
- `Mcp::command` runs a server as a process, a `tokio::process::Command`, and speaks to it over its
  standard input and output. The process is stopped when the tools are closed or dropped.
- `connect` starts the client and asks the server for its tools. It returns `McpTools`, which go
  to `Agent::tools` like any other set: `Agent::new(model).tools(docs.connect().await?)`.

The client underneath is [rmcp](https://docs.rs/rmcp), the official Rust SDK, which this crate
re-exports as `intellect::rmcp`. For anything the two constructors don't cover, such as an OAuth
sign-in, other headers or a transport of your own, start the rmcp client yourself and give it to
`McpTools::new`. The example below does that, with a server in the same process, so it runs
offline:

```rust,ignore
{{#rustdoc_include ../../examples/mcp_server.rs:connect}}
```

## The tools

The model is told each tool's name, description and input schema, as the server listed them:

```rust,ignore
{{#rustdoc_include ../../examples/mcp_server.rs:specs}}
```

A tool without a description is described by its title. The list is read once, when connecting;
connect again for a fresh one.

```rust,ignore
{{#rustdoc_include ../../examples/mcp_server.rs:run}}
```

What the model reads of a result is its text, with the parts joined by line breaks. An image or a
sound becomes a short note that it was left out, as this crate is text only. A result with no such
parts but with structured content is given as that content's JSON.

`McpTools::client` gives the rmcp client, for the rest of the protocol: resources, prompts and so
on. `McpTools::close` ends the connection and waits for it; dropping the tools ends it without
waiting.

## When it fails

```rust,ignore
{{#rustdoc_include ../../examples/mcp_server.rs:failure}}
```

- `connect` returns `Error::Tool` when the command can't be run, the server can't be reached, or
  it doesn't speak the protocol. Listing the tools fails with `Error::Status` when the server
  answers with a status that says it is busy.
- A result the server marks as a failure of the tool (`isError`) is given to the model as it is,
  in an `Ok`, because its words are written for the model. A `Retry` doesn't try it again.
- A request that fails is an `Error::Tool`, or an `Error::Status` when the transport reports 429 or
  a 5xx status. A `Retry` around the tools tries those again.
- Two servers may both have a tool with the same name. The first set added to the agent gets the
  call.

## How it connects

A connection starts with the protocol's `2026-07-28` revision, where each request stands alone, and
falls back to the `initialize` handshake of the older revisions for a server that doesn't speak it.
