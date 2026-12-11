# Retries and timeouts

Providers are busy, networks drop, and tools hang. Two wrappers, behind the `tokio` feature, handle
it. `Retry` tries a failed call again, waiting longer each time, and `Timeout` gives up on a call
that takes too long. Each wraps a `Model`, an `Embed`, one `Tool` or a set of `Tools`, and is one
itself, so every piece can have its own rule: the model retried three times, one flaky tool five
times, a slow search limited to ten seconds.

## Trying again

This stand-in provider is busy for its first two calls:

```rust,ignore
{{#rustdoc_include ../../examples/retries.rs:busy}}
```

```rust,ignore
{{#rustdoc_include ../../examples/retries.rs:retry}}
```

By default a call is made three times at most, with one second before the second attempt and twice
as long before each one after, up to 30 seconds. These errors are tried again:

- `Error::Model`, `Error::Tool` and `Error::Timeout`;
- `Error::Status` with 408, 429, or 500 and above.

Any other status is the request's fault and would fail the same way again:

```rust,ignore
{{#rustdoc_include ../../examples/retries.rs:bad_request}}
```

Where the server said how long to wait (`retry_after`), the wait is at least that long.

## Changing the waits

```rust,ignore
{{#rustdoc_include ../../examples/retries.rs:options}}
```

`attempts` counts the first call; one means no retries. `delay` is the first wait, and `max_delay`
the longest. `jitter` shortens each wait by a random amount, up to half of it, so that callers who
failed together, as when a provider is overloaded, don't all come back together.

`when` takes a function of the error that says whether to try again, in place of the list above.

For other waits, `backoff` takes any `Backoff`: a function that returns the waits of one call as an
iterator. The call is made once more for each wait:

```rust,ignore
{{#rustdoc_include ../../examples/retries.rs:backoff}}
```

The backoffs of the [backon](https://docs.rs/backon) crate are such iterators, for Fibonacci waits
or a limit on the total wait. This crate doesn't depend on it. `Doubling` is the backoff a `Retry`
starts with, and the one `attempts`, `delay`, `max_delay` and `jitter` change.

## Giving up on a slow call

`Timeout::new` takes what it wraps and a limit for each call. A call past the limit is dropped
where it stands, so whatever it was waiting for is let go of, and returns `Error::Timeout`. A tool
that runs out of time is, like any failed tool, something the model is told about:

```rust,ignore
{{#rustdoc_include ../../examples/retries.rs:timeout}}
```

For a streamed reply, the limit is on the wait for the next piece, not on the whole reply: a long
answer that keeps coming is never cut off.

## Putting them together

A `Retry` around a `Timeout` gives each attempt its own limit. A `Timeout` around a `Retry` limits
all the attempts together.

```rust,ignore
{{#rustdoc_include ../../examples/retries.rs:both}}
```

Wrapping a set of tools, such as the tools of an MCP server, gives each of its calls the rule.
Wrapping a sub-agent retries or limits its whole run.

## When it fails or misleads

- A tool that is tried again runs again. Wrap only tools for which that is safe: a search, not a
  payment.
- A streamed reply that fails after a piece of it has been handed on isn't tried again, since the
  pieces can't be taken back.
- An error from a hook isn't tried again: it is a decision to stop, and hooks aren't wrapped.
- When every attempt fails, the last error is returned.
- Both wrappers need a Tokio runtime to keep time on.

## Options

| Method | What it does | Default |
|---|---|---|
| `Retry::attempts` | how many times a call is made at most | 3 |
| `Retry::delay` | the wait before the second attempt | 1 second |
| `Retry::max_delay` | the longest wait | 30 seconds |
| `Retry::jitter` | shortens each wait by up to half, at random | off |
| `Retry::when` | which errors are tried again | see above |
| `Retry::backoff` | the waits, in place of doubling ones | `Doubling` |
| `Timeout::new` | the limit for each call | no default |
