# Sub-agents

A **sub-agent** is an agent used as a tool by another agent. The agent above calls it with a
prompt, it runs on a thread of its own with its own model, tools and system prompt, and its answer
is the tool's result. Reach for one to keep a long side task, such as research across many tool
calls, out of the main thread, or to give part of a task a cheaper model or a narrower set of
tools.

## An agent as a tool

`Agent::into_tool` takes a name and a description and returns a `SubAgent`:

```rust,ignore
{{#rustdoc_include ../../examples/sub_agents.rs:sub_agent}}
```

## How it works

The tool's schema has one parameter, `prompt`, a string:

```rust,ignore
{{#rustdoc_include ../../examples/sub_agents.rs:spec}}
```

Each call starts a new thread with the prompt as its user message, runs the sub-agent on it to the
end, and returns the answer. The sub-agent sees nothing of the thread above:

```rust,ignore
{{#rustdoc_include ../../examples/sub_agents.rs:own_thread}}
```

A sub-agent can have its own tools, hooks and sub-agents. Its thread is thrown away after the
call, so only its answer reaches the agent above.

## When it fails

- A sub-agent whose run fails, pauses or reaches its step limit is a failed tool call. The agent
  above reads the error and its run goes on.
- The step limit is each agent's own, and a sub-agent's whole run is one tool call to the agent
  above. A limit on the total number of model calls across agents is a hook they share.
- A sub-agent's thread has the state `()`, so its tools and hooks are ones that work without state.
- A sub-agent that is retried is run again from the start ([Retries and timeouts](retries.md)).
