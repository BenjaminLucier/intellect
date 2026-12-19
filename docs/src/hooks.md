# Hooks

A **hook** watches a run and can steer it. It sees every step: the start, each model call, each
piece of a reply, each tool call and its result, each message added, and the end. It can change
the request, the reply, a call or a result, refuse a call, pause the run for a person, or stop it.
Logging, permissions, budgets, retrieval, saving and keeping a thread short are all hooks.

## A hook that watches

`Hook` has a method for each step, and each does nothing unless you write it. This one writes down
the role of each message a run adds:

```rust,ignore
{{#rustdoc_include ../../examples/hooks.rs:log}}
```

```rust,ignore
{{#rustdoc_include ../../examples/hooks.rs:watch}}
```

The agent owns its hooks, but `&H` and `Arc<H>` are hooks whenever `H` is. So a hook that collects
something can be lent to the agent, as `Log` is here, and read after the run.

## The methods

| Method | When | Can |
|---|---|---|
| `on_start` | the run is starting | change the thread |
| `before_model` | before each model call | change the request for this call, or the thread |
| `on_delta` | a piece of the reply arrived | read it ([Streaming](streaming.md)) |
| `after_model` | the model replied | change the reply before it is added |
| `before_tool` | before each tool call | change the call, and return a `Decision` |
| `after_tool` | a call finished or was refused | change the result before it is added |
| `on_message` | a message was added to the thread | read it |
| `on_end` | the run ended with an outcome | change the thread, or return an error in its place |
| `on_error` | the run stopped with an error | read it |

Every method but `on_error` returns a `Result`, and an error from any of them stops the run.
`on_error` is then called with it, except for an error from `on_end`, which `run` returns as it
is.

Hooks run one at a time and hold the thread alone, so they can change its messages and state
freely. `Agent::hook` adds a hook; hooks run in the order they were added. `()` is the hook that
does nothing, and a pair `(A, B)` runs `A` then `B`.

## A hook that never waits

The methods are `async fn`s, so a hook can wait on a database or a network call. Most hooks don't,
and clippy's pedantic `unused_async_trait_impl` lint flags an `async fn` that never awaits. A
method can be written as a plain `fn` that returns a ready future instead, which is what the lint
asks for:

```rust,ignore
{{#rustdoc_include ../../examples/hooks.rs:ready}}
```

The `async fn` form works just as well. Where the lint is on and the `async fn` form is clearer,
turn the lint off for the module or the crate with one `#![expect]`, not on each method.

## Adding to a request

A change to the request in `before_model` lasts for that one call; a change to the thread stays.
That makes `before_model` the place for retrieval: find documents for the latest question and add
them with `Request::add_context`, which appends a tagged block to the system prompt:

```rust,ignore
{{#rustdoc_include ../../examples/hooks.rs:retrieve}}
```

In the run above, the model got this system prompt, and the thread saved none of it:

```text
Answer from the documents.

<document>
The office closes at five.
</document>
```

## Refusing and pausing

`before_tool` returns a `Decision`:

- `Decision::Run`: run the call.
- `Decision::Refuse(reason)`: don't run it, and give the model the reason as the call's error
  result. The run goes on.
- `Decision::Pause`: stop the run here and return `Outcome::Paused`, so that a person can decide.

With several hooks, the first that doesn't return `Run` decides, and later hooks aren't asked.

This hook refuses every deletion, and pauses before a payment until a person approves it:

```rust,ignore
{{#rustdoc_include ../../examples/hooks.rs:guard}}
```

## Pausing for a person

```rust,ignore
{{#rustdoc_include ../../examples/hooks.rs:pause}}
```

Calls made together run as a batch, and nothing in a batch runs until every call in it has been
decided. So when a hook pauses on one call, none of the batch has run: `Outcome::Paused` holds
every call not yet run, starting with the first of that batch, and the thread's `pending_calls`
returns the same. The refused deletion is in the list too; its refusal was not kept. The outcome
doesn't say which call paused the run. To find the call to put to a person, apply the hook's own
rule to the list (here, the `pay` calls not yet approved), or have the hook record the call's id
in the thread's state.

Running the thread again asks the hook again, about every pending call. So record the person's
answer where the hook can read it, such as the thread's state:

```rust,ignore
{{#rustdoc_include ../../examples/hooks.rs:resume}}
```

The thread can be saved while it waits, for an answer that comes days later
([Saving threads](stores.md)). To refuse a pending call without asking the hook, push a
`ToolResult::error` for it before running the thread again.

## When it fails

- An error from a hook stops the run, and `run` returns it. Use `Error::hook` to make one.
- A hook that changes the thread's messages can leave a tool call without its result, or a result
  without its call. Most providers refuse such a conversation. The shipped hooks that cut a thread
  keep a call and its result together ([Long threads](compaction.md)).
- A hook that pauses on every run without reading a recorded answer pauses for ever.
