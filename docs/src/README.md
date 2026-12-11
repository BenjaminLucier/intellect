# intellect

**intellect** is a minimal, pluggable skeleton for building agentic applications in Rust. It is a
few traits, a small default implementation of each, and an agent that runs the loop between a
model and its tools. Everything else, from a data extractor to a coding assistant, is put together
from those pieces. It handles text only.

```rust,ignore
{{#rustdoc_include ../../examples/getting_started.rs:run}}
```

## What it's for

An **agent** is a language model that can call tools: it reads a conversation, asks for a tool to
be run, reads the result, and goes on until it can answer. The loop is short, but a real program
needs more around it: tools with typed arguments, a limit on how long a run goes, a person's
approval before a risky call, a conversation that is saved and picked up later, a thread that
outgrows the model's context window, a provider that is busy for a minute.

This crate gives you the loop and those pieces as small parts you can swap. It doesn't hide the
model behind a prompt framework, keep a server or pick a database. You choose the provider, the
tools, the storage and the runtime.

## What guides it

- **Few traits, small defaults.** Six main traits cover a provider, embeddings, tools, steering and
  storage. Each ships with one implementation that is enough to start, and each can be replaced.
- **Wrap, combine, steer.** New behaviour is a type that wraps a trait and is the trait again (a
  retry, a timeout, a fallback), a tool or hook added to an agent, or a hook that changes a step.
- **No runtime in the core.** The core depends on serde, `serde_json` and thiserror only. Tool
  calls that a model makes together run at the same time on the task that awaits the run, with no
  spawning. Anything that needs Tokio or an HTTP client is behind a feature.
- **Your data.** A thread holds the conversation and your own state, and is plain serde data, so
  it can be saved anywhere and run again by another process.

## What's in it

| Trait | What it is | Shipped |
|---|---|---|
| `Model` | one request in, one reply out | `Completions` (the `completions` feature) |
| `Embed` | texts in, vectors out | `Completions` |
| `Tool`, `Tools` | what the model can call | `FnTool`, `SubAgent`, `McpTools` (the `mcp` feature) |
| `Hook` | watches and steers a run | `Persist`, `DropOldest`, `Summarize` |
| `Store` | where threads are kept | `MemoryStore` |

Around them: `Agent`, which runs the loop; `Thread`, one conversation; `Agent::extract` for typed
answers; `#[tool]`, which makes a tool of a function; and `Retry` and `Timeout`, which wrap a
model, an embedder or tools.

| Feature | Adds |
|---|---|
| `completions` | `Completions`, a client for servers that speak the OpenAI chat completions format |
| `schemars` | `tool` and `Agent::extract`, which work out JSON Schemas from Rust types |
| `macros` | the `#[tool]` attribute; turns on `schemars` |
| `tokio` | `Retry` and `Timeout` |
| `mcp` | `Mcp` and `McpTools`, the tools of a Model Context Protocol server |

All features are off by default.

## How to read this book

[Getting started](getting-started.md) runs a small agent in a few minutes. The **User guide** takes
one concept per chapter, in the order you need them: models, threads and the loop first, then
tools, hooks, storage and the rest. **Architecture** describes the traits, how they fit together,
the errors, and the reasons behind the design.

Every example in this book is a program in the repository's
[`examples/`](https://github.com/BenjaminLucier/intellect/tree/main/examples) folder. Click the
eye icon on a code block to see the whole program, and run it with
`cargo run --example <name> --all-features`. The examples stand in for a model with a few lines
that give scripted replies, so they run offline and do the same thing every time. Each one checks
what its page says with `assert!`.

The [API documentation](https://docs.rs/intellect/latest/intellect/) on docs.rs lists every type
and method.

> **Status:** experimental, `0.0.x`. Every release may break the API. The book describes the
> repository as it is today.
