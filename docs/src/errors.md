# Errors

Every fallible function in this crate returns the one enum `Error`. A model, tool, hook or store of
your own returns it too, so an error from any part reaches the caller of `run` with `?`, and the
caller can `match` on its kind.

## The variants

| Variant | Meaning |
|---|---|
| `Model(cause)` | the model gave no reply, for a reason other than a failure status: the connection failed, or the reply couldn't be read |
| `Status { status, message, retry_after }` | the model's server answered with a failure status; `message` is what it said, `retry_after` how long it asked callers to wait |
| `Tool(cause)` | a tool failed |
| `Hook(cause)` | a hook stopped the run |
| `Store(cause)` | a thread couldn't be saved or loaded |
| `Json(cause)` | the model's reply, or a tool's arguments, didn't fit the type asked for |
| `Rejected(problem)` | the check given to `Agent::extract` refused the answer, and no re-asks were left |
| `StepLimit(steps)` | the run made this many model calls without finishing |
| `Timeout(limit)` | a call took longer than this, and was given up on |
| `Paused` | a hook paused the run where a finished one was needed |

`Error` is `#[non_exhaustive]`: match it with a `_ =>` arm, so new variants can be added without
breaking your code. It implements `std::error::Error` and is `Send + Sync`, so it works with `?` in
functions that return `Box<dyn Error + Send + Sync>` or `anyhow::Error`.

## Making one

The variants with a cause each have a function that takes any error, or a message:
`Error::model`, `Error::tool`, `Error::hook`, `Error::store` and `Error::json`. The cause is the
error's `source`, so a reporter that follows the chain shows it. `Status`, `Rejected`,
`StepLimit`, `Timeout` and `Paused` are built as values.

A `Model` of your own should return `Error::Status` for a failure status. That lets a `Retry` tell
a busy server (408, 429, 5xx), worth trying again, from a bad request, which would fail the same
way again ([Retries and timeouts](retries.md)).

## Which errors reach the caller

`run` returns an error when a model call fails, when a hook returns one, or when a store behind
`Persist` can't save. A tool's error does not reach the caller: the agent gives the model the error
and its causes on one line, as the call's result, and the run goes on. So `Error::Tool`,
`Error::Timeout` from a tool, and `Error::Json` from a tool's arguments are what the model reads,
not what `run` returns.

`Outcome` is not an error: a paused run and one that reached its step limit return `Ok`.
`Outcome::done` turns them into `Error::Paused` and `Error::StepLimit` when the caller needs an
answer, and `Agent::extract` does the same.

## What is tried again

A `Retry` tries `Model`, `Tool` and `Timeout` errors again, and a `Status` of 408, 429 or 500 and
above. `Hook`, `Store`, `Json`, `Rejected`, `StepLimit` and `Paused` are not tried again: they
would happen the same way, or they are a decision to stop. `Retry::when` changes the rule.
