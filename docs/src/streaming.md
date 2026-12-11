# Streaming

**Streaming** is getting a reply piece by piece as the model writes it, to show text as it comes
instead of after the whole reply is done. An agent built with `Agent::streaming` asks its model to
stream and hands each piece to its hooks' `on_delta`. The reply that is added to the thread is the
same either way.

## A model that streams

A piece of a reply is a `Delta`: `Delta::Text` for the reply's text, or `Delta::Reasoning` for a
reasoning model's thinking. A model streams by implementing `Model::stream`, which gives each piece
to a `DeltaSink` and returns the whole reply at the end. This stand-in writes its reply a word at a
time:

```rust,ignore
{{#rustdoc_include ../../examples/streaming.rs:model}}
```

`Completions` streams over server-sent events ([The Completions client](completions.md)).

## Showing the pieces

A hook's `on_delta` gets each piece. This one keeps the text, as a screen would show it:

```rust,ignore
{{#rustdoc_include ../../examples/streaming.rs:hook}}
```

```rust,ignore
{{#rustdoc_include ../../examples/streaming.rs:run}}
```

## Without streaming

An agent that doesn't stream calls `complete`, and gives its hooks each reply in one piece: the
reasoning, if there is any, then the text. So a hook that prints deltas works either way:

```rust,ignore
{{#rustdoc_include ../../examples/streaming.rs:whole}}
```

A model that can't stream needs nothing: the default `stream` calls `complete` and gives the reply
in one piece too.

## When it fails

- An error from `on_delta` stops the reply: the model stops reading and the run returns the
  error.
- A reply that fails after some pieces were handed on can't take them back. A screen that showed
  them should clear them when the run returns an error. For the same reason, `Retry` doesn't try a
  streamed reply again once a piece has gone through ([Retries and timeouts](retries.md)).
- `on_delta` gets the thread by shared reference, not `&mut`: it reads, it doesn't change.
- A reply that only calls tools has no text, so it gives no `Delta::Text`.
