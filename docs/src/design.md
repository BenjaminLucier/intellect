# Design decisions

Every library makes choices that could have gone the other way. These are this crate's, with the
reasons. If one doesn't fit your use, the reason tells you whether it's likely to change.

## A skeleton, not a framework

The crate is a few traits and one small implementation of each. It has no prompt templates, no
memory abstraction, no vector store and no agent types beyond `Agent`. Those are things a program
builds from the traits, in a few lines, the way it needs them. A new feature should be something
built from the traits, not a new concept.

The cost is some glue you write yourself: a search tool, a store for your database. The gain is
that each piece is small enough to read, and nothing in your program is shaped by a framework's
idea of an agent.

## No async runtime in the core

The core depends on serde, `serde_json` and thiserror only, and never spawns a task or sets a
timer. Tool calls that a model makes together run at the same time by polling them all on the task
that awaits the run. So the core works on any runtime, or a hand-written executor, and tools can
borrow from the code around them.

What needs a runtime sits behind a feature: `Completions` and `Mcp` (Tokio, through reqwest and
rmcp), `Retry` and `Timeout` (Tokio's clock).

## No `Send` bound in the traits

The traits use `async fn` without requiring the futures to be `Send`. Requiring it would rule out
single-threaded runtimes and tools that hold things that can't cross threads. A run on the shipped
pieces is still `Send` when what it holds is, so it can be given to `tokio::spawn`; the tests check
this.

## The thread holds everything

An agent holds no conversation. The thread holds the messages and your state, and is plain serde
data. So one agent can run many threads at the same time, a thread can be saved between runs and
run again by another process, and a run paused for a person can wait days. The state lives in the
thread, not in tools, for the same reason.

## Types known at compile time

An agent's tools and hooks are pairs of types, not lists of boxed trait objects. Calls go straight
to the tool, the compiler checks that each tool and hook fits the thread's state, and `async fn` in
traits works without boxing. The cost is long types, which you rarely write. A `Vec` of tools
covers a set whose length is known only at run time.

## A tool's error is the model's to handle

A failing tool doesn't stop the run: the model reads what went wrong and can try again or do
something else. Models are good at this, and a run that dies on the first bad argument is worse
than one that recovers. An error that should stop the run is a hook's to return.

## Pausing is an outcome

A run paused for a person returns `Ok(Outcome::Paused)`, not an error. It isn't a failure, and the
thread is in a state that a second `run` continues. The person's answer goes where the hook reads
it, usually the thread's state, so nothing about a pause is kept in the agent.

## Text only

There are no image, audio or video types. Keeping to text keeps every message type small and every
provider's format simple to map. An MCP tool's image is replaced by a note that it was left out.

## Few dependencies

Each dependency has a reason written beside it in `Cargo.toml`. Optional ones sit behind features,
and their default features are turned off where the crate doesn't need them. `intellect-macros` is
asked for at its exact version, because the code `#[tool]` writes calls hidden functions of this
crate.
