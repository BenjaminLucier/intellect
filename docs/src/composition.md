# Traits and how they compose

This crate is six main traits and the types that implement them. This chapter shows how they fit
together, and the three ways to build on them: wrap, combine and steer.

## The traits

| Trait | What it is | Implemented by |
|---|---|---|
| `Model` | one request in, one reply out | `Completions`, `Retry`, `Timeout`, `&M` |
| `Embed` | texts in, vectors out | `Completions`, `Retry`, `Timeout`, `&E` |
| `Tool<S>` | one thing a model can call | `FnTool`, `SubAgent`, `#[tool]` functions, `Retry`, `Timeout`, `&T`, `Arc<T>` |
| `Tools<S>` | a set of tools | `()`, `One`, `(A, B)`, `Vec`, `McpTools`, `Retry`, `Timeout`, `&T`, `Arc<T>` |
| `Hook<S>` | watches and steers a run | `()`, `(A, B)`, `Persist`, `DropOldest`, `Summarize`, `&H`, `Arc<H>` |
| `Store<S>` | where threads are kept | `MemoryStore`, `&T`, `Arc<T>` |

`S` is the thread's state. A tool, hook or store that doesn't use the state is implemented for
every `S`, so it works with any thread. One that does is implemented for its own state type, and
the compiler stops it being added to an agent for threads of another.

## How an agent holds them

```mermaid
flowchart LR
    Agent -- calls --> Model
    Agent -- runs --> Tools
    Agent -- tells --> Hook
    Agent -- runs on --> Thread
    Tools -- holds --> Tool
    Persist -- saves to --> Store
    Hook -. one of them .-> Persist
    Thread -- holds --> State
```

An `Agent<M, T, H>` has three type parameters: the model, the set of tools and the hooks. Each
`Agent::tool`, `Agent::tools` and `Agent::hook` call returns an agent with a new type, which pairs
what it had with what was added. An agent with two tools and a hook is an
`Agent<M, (((), One<A>), One<B>), ((), H)>`. You rarely write the type: let the compiler infer it,
or return `Agent<impl Model, impl Tools>` from a function.

Pairs make the set of tools and the hooks known at compile time, with no boxing and no `dyn`. A
`Vec` covers a list whose length is only known when the program runs.

The `Thread` holds the conversation and the state, so it isn't part of the agent. The agent is
borrowed by `run`, so one agent can run many threads at the same time.

## Wrap

A type that holds a trait's implementation and is one itself changes every call. The crate's own
`Retry` and `Timeout` are wrappers, for models, embedders, tools and sets of tools alike. Your own
might cache replies, fall back to a second provider ([Models and messages](models.md#wrapping-a-model)),
count tokens, or log every tool call.

Because a wrapper is the trait again, wrappers stack: a `Retry` around a `Timeout` around a model
is a model.

## Combine

`Agent::tool`, `Agent::tools` and `Agent::hook` add to what an agent has. An agent is itself a tool,
through `Agent::into_tool` ([Sub-agents](sub-agents.md)), so agents combine into a tree. A set of
tools from an MCP server is one more set.

## Steer

A hook sees every step and can change it, refuse it or pause the run. It holds the thread alone
while it runs, so it can change the messages and the state. Saving (`Persist`), keeping the thread
short (`DropOldest`, `Summarize`), retrieval, permissions and budgets are all hooks, and none of
them is special to the agent.

## Borrowing

Each trait is implemented for a reference to a type that implements it, so an agent can borrow a
model, tool, hook or store that the program keeps using. `Store`, `Hook`, `Tool` and `Tools` are
also implemented for `Arc<T>`, for an agent that must own what it holds, such as one moved into
another task. A hook that collects something is lent to the agent and read after the run, as the
examples in [Hooks](hooks.md) and [Streaming](streaming.md) do.
