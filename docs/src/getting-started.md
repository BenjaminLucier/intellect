# Getting started

This page builds an agent with one tool, runs it, and looks at what the run left in the thread.

## Install

This crate needs Rust 1.88 or newer. The core needs no async runtime, but the examples here use
Tokio, and the `Completions` client runs on it.

```sh
cargo add intellect --features completions,schemars
cargo add tokio --features macros,rt
cargo add serde --features derive
cargo add schemars serde_json
```

## A stand-in for a model

An agent needs a `Model`: something that takes a request and returns a reply. A real program uses
`Completions`, or a client of its own. This page uses a stand-in that gives replies written in
advance, so it runs offline:

```rust,ignore
{{#rustdoc_include ../../examples/getting_started.rs:script}}
```

Its first reply asks for the `add` tool; its second is the answer.

```rust,ignore
{{#rustdoc_include ../../examples/getting_started.rs:replies}}
```

To use a real model, put a `Completions` in its place:

```rust,ignore
{{#rustdoc_include ../../examples/completions_client.rs:new}}
```

[The Completions client](completions.md) covers the rest of its setup.

## The agent

A tool's arguments are a Rust type. `JsonSchema` works out the schema the model is shown, with the
doc comments as descriptions:

```rust,ignore
{{#rustdoc_include ../../examples/getting_started.rs:arguments}}
```

`tool` makes a tool of an async closure that takes that type. The agent holds the model, a system
prompt and the tool. The **thread** holds the conversation:

```rust,ignore
{{#rustdoc_include ../../examples/getting_started.rs:run}}
```

It prints:

```text
2 + 3 = 5.
```

`run` calls the model, runs the tool it asks for, gives it the result, and calls it again, until a
reply asks for no tools. It returns an `Outcome`; `done` turns it into the answer, or an error if
the run didn't finish.

## What the run left

Everything the run did is in `thread.messages`. Printed as JSON:

```rust,ignore
{{#rustdoc_include ../../examples/getting_started.rs:messages}}
```

```text
{"role":"user","text":"What is 2 + 3?"}
{"role":"assistant","text":"","tool_calls":[{"id":"call-1","name":"add","arguments":{"a":2,"b":3}}]}
{"role":"tool","call_id":"call-1","content":"5"}
{"role":"assistant","text":"2 + 3 = 5."}
```

The question, the model's tool call, the tool's result (the closure returned `5`, which the model
reads as the text `5`), and the answer. The agent itself kept nothing: run the same agent on
another thread and it starts fresh.

## Where to go next

- What a model gets and returns: [Models and messages](models.md).
- The loop in detail, its step limit and how a run ends: [The agent loop](agent.md).
- Tools with state, and what happens when one fails: [Tools](tools.md).
- Approving a call before it runs: [Hooks](hooks.md).
