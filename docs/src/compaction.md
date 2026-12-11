# Long threads

A model reads the whole thread on every call, and its **context window**, the most it can read at
once, is finite. Two hooks keep a long thread within a size. `DropOldest` drops the oldest messages
once the thread is over a limit, and `Summarize` has a model write a summary in their place. Reach
for `DropOldest` when old turns don't matter, as in a chat about one thing at a time, and for
`Summarize` when the model must remember what was decided.

## Dropping the oldest messages

```rust,ignore
{{#rustdoc_include ../../examples/compaction.rs:drop}}
```

The thread had 11 messages and a limit of 8. The model was sent these 4:

```text
(Earlier messages were dropped to save space.)
question 5
answer 5
question 6
```

## Summarizing them

`Summarize` cuts in the same place, with the same limit, but asks a model for a summary of what it
takes out and puts that in its place:

```rust,ignore
{{#rustdoc_include ../../examples/compaction.rs:summarize}}
```

The model can be the agent's own or a cheaper one. It is asked in one user message that holds the
messages to summarize, each in a tag that says what it is:

```rust,ignore
{{#rustdoc_include ../../examples/compaction.rs:transcript}}
```

Tool calls appear as `<tool_call>` with the tool's name and arguments, results as `<tool_result>`,
and failed results as `<tool_error>`. A later summary takes in the one before it, since the old
summary is the first message of what is cut next.

## How the cut is made

Before each model call, the hook counts the thread's messages. Over the limit, it cuts:

- What is kept is at most about half the limit, so a thread is cut once in a while and not before
  every call. That keeps a provider's prompt cache useful between cuts.
- The cut starts at something the person said, or in a long run of tool calls, at a step of that
  run. It never starts at a tool's result, which would be left without its call, nor at the reply
  to a message that went.
- One note takes the place of what was cut, as a user message, and counts towards what is kept.

The messages are cut from the thread itself, not only from the request, so a store saves the
shorter thread. The model forgets what was dropped, the person's first request included.

## When it fails or misleads

- The limit counts messages, not their size. One very long tool result is still one message. A
  tool that can return a lot should cut its own output short.
- Where the newest place to cut leaves more than half the limit, the hook still cuts there, so a
  long run of tool calls with no step boundary can stay over the limit.
- A summary model that fails stops the run with its error. One that returns only spaces stops it
  with an `Error::Hook`.
- A summary loses detail. Put what the run must never forget, such as the task's constraints, in
  the system prompt or the thread's state, which aren't cut.

## Options

| Setting | What it does | Default |
|---|---|---|
| `DropOldest::new(limit)` | cut once there are more than `limit` messages | no default |
| `Summarize::new(model, limit)` | the model that summarizes, and the limit | no default |
| `Summarize::instructions` | what the summary model is told: what to keep, how long | keep requests, decisions, facts, the state of the work and what is left |
