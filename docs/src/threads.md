# Threads

A **thread** is one conversation: an id, its messages, and your own state. It holds everything a
run needs, and the agent holds nothing about any conversation, so a thread that was saved can be
loaded and run again later, by another process if need be. One agent can run many threads, at the
same time if need be.

## A thread with state

**State** is your own data for one conversation: notes, a running total, the ids of calls a person
has approved. It is any type; `()` when you have none.

```rust,ignore
{{#rustdoc_include ../../examples/threads.rs:state}}
```

```rust,ignore
{{#rustdoc_include ../../examples/threads.rs:new}}
```

- `Thread::new` makes an empty thread with an id from the clock and a counter, unique within one
  process. `Thread::with_id` takes an id of your own, such as a database key.
- `with_state` gives the thread its state, and changes its type from `Thread` to `Thread<Notes>`.
- `user` adds what the person said.

The fields are public: `id`, `messages` (a `Vec<Message>`) and `state`. A program can push any
message it likes, which is how a person's answer to a paused call gets in ([Hooks](hooks.md)).

## Reading and changing the state

`thread.state` is a `State`, which tools running at the same time can all read and change. Its two
methods take an ordinary closure:

- `get` reads the state and returns what the closure returns.
- `update` changes it, and returns what the closure returns.

Because the closures aren't async, the state is never held while a tool waits, and two tools that
run together can't block each other on it. Two tools that change the state at the same time change
it in whichever order they get there.

Code that holds the thread alone, as a hook does, can use `get_mut` for a plain `&mut` reference.
`into_inner` takes the state out.

## Saving a thread

A thread is serde data, messages and state together, when its state is:

```rust,ignore
{{#rustdoc_include ../../examples/threads.rs:json}}
```

```text
{"id":"support-1042","messages":[{"role":"user","text":"My order hasn't arrived."}],"state":{"facts":["order is late"]}}
```

The state is written as itself, with nothing around it. A `Store` keeps threads this way and an
agent can save as it runs ([Saving threads](stores.md)).

## Calls waiting for a result

`pending_calls` returns the tool calls of the last reply that have no result yet:

```rust,ignore
{{#rustdoc_include ../../examples/threads.rs:pending}}
```

A thread in this shape is one whose run a hook paused before some tool calls. Running it again
runs the pending calls first, then calls the model. To refuse a pending call instead of running
it, push a `ToolResult::error` for it before running the thread again.

## When it misleads

- `Thread::new` ids are unique within one process only. Two processes started in the same
  nanosecond could make the same id; use `with_id` with an id from your database where that
  matters.
- A thread clones only when its state does, and cloning copies the state.
