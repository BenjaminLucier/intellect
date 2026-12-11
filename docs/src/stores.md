# Saving threads

A **store** is somewhere threads are kept: a database, files, a cache. The `Store` trait loads a
thread by its id and saves one under its id, messages and state together. This crate ships
`MemoryStore`, which keeps threads in memory, and the `Persist` hook, which saves a thread as an
agent runs it. Reach for a store when a conversation outlives one call of your program: a chat
that goes on tomorrow, or a run paused until a person answers.

## Saving as the agent runs

```rust,ignore
{{#rustdoc_include ../../examples/stores.rs:memory}}
```

`Agent::store` adds the `Persist` hook, which saves the whole thread after every message the run
adds, and when the run ends. Pass `&store`, or an `Arc`, to keep the store for loading: both are
stores whenever the store itself is.

`MemoryStore` keeps clones of threads in a map, for tests and programs that don't outlive their
conversations. It needs the state to be `Clone`.

## A store of your own

`Store` has two methods, `load` and `save`. A thread is serde data when its state is, so a store
can keep it as JSON:

```rust,ignore
{{#rustdoc_include ../../examples/stores.rs:json_store}}
```

```rust,ignore
{{#rustdoc_include ../../examples/stores.rs:own}}
```

`load` returns `None` for an id with no thread. `save` replaces what was saved under the id.
Return `Error::store` for a store that can't be read or written.

## When it fails

- An error from `save` stops the run, as any hook error does. What the run added is still in the
  thread in memory, so you can save it again once the store is back.
- `Persist` saves the whole thread each time, which costs more as the thread grows. A store for
  long threads can compare with what it has and write only the new messages.
- Two runs of the same thread at the same time, in two processes, each save their own version, and
  the last save wins. Run one thread at a time, or lock it in your store.
- A change to the state's type can make old threads unreadable. Give new fields serde defaults.
