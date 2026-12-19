# The agent loop

An **agent** is a model, the tools it may call and the hooks that watch it, run as a loop: call the
model, run the tools it asks for, give it the results, until it answers without asking for any.
`Agent` holds the model, tools, hooks and settings; the thread holds the conversation. This chapter
describes one run from start to end.

## A run

```rust,ignore
{{#rustdoc_include ../../examples/agent_loop.rs:run}}
```

`Agent::new` takes the model. The builder methods each return the agent:

- `system` sets the system prompt.
- `extra` sets a parameter that goes into every request's `extra`, such as a temperature.
- `tool` adds one tool and `tools` a set of them ([Tools](tools.md)).
- `hook` adds a hook ([Hooks](hooks.md)), and `store` a hook that saves the thread
  ([Saving threads](stores.md)).
- `max_steps` sets the step limit, and `streaming` asks the model to stream
  ([Streaming](streaming.md)).

`run` takes the thread by `&mut` and adds everything the run produces to it.

## What happens in a run

```mermaid
flowchart TD
    start([run]) --> pending{pending calls?}
    pending -- yes --> tools[run the tools]
    tools --> limit
    pending -- no --> limit{step limit reached?}
    limit -- yes --> steplimit([StepLimit])
    limit -- no --> model[call the model]
    model --> reply{tool calls in the reply?}
    reply -- yes --> pending
    reply -- no --> done([Done])
    tools -. a hook pauses .-> paused([Paused])
```

Each pass of the loop is a **step**:

1. If the thread's last reply has tool calls with no results, the agent runs them and adds their
   results to the thread. Calls made together run at the same time ([Tools](tools.md)).
2. If the run has called the model `max_steps` times, it ends with `Outcome::StepLimit`.
3. The agent builds a `Request` from its system prompt, the thread's messages, the tools' specs
   and its `extra` parameters, and calls the model.
4. It adds the reply to the thread. A reply without tool calls ends the run with `Outcome::Done`
   and the reply's text; otherwise the loop goes on from step 1.

Hooks see every step: before the model is called, as the reply arrives, after it, before and after
each tool call, and for each message added ([Hooks](hooks.md)).

The requests the model got in the run above:

```rust,ignore
{{#rustdoc_include ../../examples/agent_loop.rs:requests}}
```

Each request holds the whole thread so far. The model keeps nothing between calls.

## How a run ends

`run` returns an `Outcome`:

- `Outcome::Done(text)`: the model answered.
- `Outcome::Paused(calls)`: a hook paused the run before these tool calls, so a person can decide.
  Run the thread again to go on ([Hooks](hooks.md#pausing-for-a-person)).
- `Outcome::StepLimit(steps)`: the model was called this many times and still wanted tools.

`Outcome::done` turns the outcome into the answer when the run had to finish, and into
`Error::Paused` or `Error::StepLimit` when it didn't:

```rust,ignore
{{#rustdoc_include ../../examples/agent_loop.rs:limit}}
```

A run that reaches the limit still runs the tool calls of the last reply, so the thread ends with
their results and has no pending calls. Running it again starts a new count.

## When it fails

`run` returns an error when a model call fails, or when a hook returns one:

```rust,ignore
{{#rustdoc_include ../../examples/agent_loop.rs:failure}}
```

A tool's error doesn't stop the run. The agent gives the model the error as the tool's result, and
the model can try again or do something else ([Tools](tools.md#when-a-call-fails)).

What the run added before the error stays in the thread. A run that failed on a model call can be
run again as it is.

## Options

| Method | What it does | Default |
|---|---|---|
| `system` | the system prompt | empty |
| `max_steps` | how many times one run may call the model | 32 |
| `max_reasks` | how many times `extract` asks again for an answer it couldn't use ([Structured answers](structured.md#checking-the-answer)) | 1 |
| `extra` | a parameter in every request's `extra` | none |
| `streaming` | asks the model to stream its replies | off |

The step limit is the agent's alone. A sub-agent has its own, and its whole run counts as one tool
call to the agent above it ([Sub-agents](sub-agents.md)). A limit across several agents is a hook
they share.
