# Tools

A **tool** is something the model can call: a function with a name, a description and a JSON
Schema for its arguments. The model reads the description and the schema, asks for a call with
arguments, and reads what the tool returns. This chapter covers the `Tool` trait, the two ways the
crate makes tools from closures, sets of tools, and what happens when a call fails.

## A tool with state

`Tool` has two methods: `spec`, what the model is told, and `call`, which runs it and returns the
text the model reads. This one counts its calls in the thread's state:

```rust,ignore
{{#rustdoc_include ../../examples/tools.rs:count}}
```

```rust,ignore
{{#rustdoc_include ../../examples/tools.rs:state}}
```

The type parameter of `Tool` is the thread's state. `Count` implements `Tool<u32>`, so it works
only on threads with a `u32` state. A tool that doesn't use state implements `Tool<S>` for every
`S`, as the shipped tools do.

A `ToolSpec` has the tool's `name`, its `description`, the JSON Schema of its `parameters`, and
whether it is `sequential`. `ToolSpec::new` makes one whose calls may run with others.

A tool's `call` gets a `Context`: the thread's id (`thread_id`), the id of this call (`call_id`) and
the thread's `state`.

## Tools from closures

`FnTool` makes a tool of an async closure. The arguments are read into the closure's argument type
with serde, and what it returns is given to the model as it is when it's a string, and as JSON
otherwise. With a schema written by hand:

```rust,ignore
{{#rustdoc_include ../../examples/tools.rs:fn_tool}}
```

With the `schemars` feature, `tool` works the schema out from the argument type, with its doc
comments as the descriptions:

```rust,ignore
{{#rustdoc_include ../../examples/tools.rs:weather_arguments}}
```

```rust,ignore
{{#rustdoc_include ../../examples/tools.rs:tool_fn}}
```

The closure returns a `Result`. Its error can be any error type, or a string. To make a tool of a
named function, with each parameter described by its own doc comment, use the `#[tool]` attribute
([Tools from functions](tool-attribute.md)).

## Sets of tools

An agent holds a set of tools, a `Tools`. Sets are built from other sets:

- `()` is the empty set, and `One` holds a single tool.
- A pair `(A, B)` holds everything in `A` and `B`.
- A `Vec` holds a list whose length is only known when the program runs.

`Agent::tool` wraps a tool in `One` and pairs it with what the agent has; `Agent::tools` pairs a
whole set. Implement `Tools` yourself for a set that is found out at run time, such as the tools of
an MCP server ([MCP servers](mcp.md)), or to add something to every call of a set you wrap, such as
a retry.

A call goes to the first tool in the set with that name. Two tools with the same name don't fail:
the one added first gets every call.

## When a call fails

A tool's error doesn't stop the run. The agent gives the model what went wrong as the call's
result, marked as an error, and the model can try again or do something else:

```rust,ignore
{{#rustdoc_include ../../examples/tools.rs:failures}}
```

The results, as the model reads them:

```text
call-1: {"celsius":21,"sky":"clear"} (error: false)
call-2: the tool failed: no forecast for Atlantis (error: true)
call-3: the JSON did not fit the type asked for: missing field `city` (error: true)
call-4: no tool is called "forecast" (error: true)
```

- `call-1` worked, and its JSON is written as text.
- `call-2` returned an error, which the model reads with its causes on one line.
- `call-3` had arguments that didn't fit the type: an `Error::Json`.
- `call-4` named a tool the agent doesn't have.

The model gets the error's text, so write tool errors for the model to read: say what was wrong
and, where it helps, what to do instead.

## Calls that run together

Tool calls that a model makes in one reply run at the same time, on the task that awaits the run,
with no spawning. Their results are added to the thread in the order of the calls.

A tool that changes something outside the thread, such as a file, may need its calls to run one at
a time and in order. Mark it **sequential** with `ToolSpec::sequential` or `FnTool::sequential`:
each of its calls then runs alone, and the calls around it run before or after it. A run of other
calls between two sequential ones still runs together.

## Options

| Setting | What it does | Default |
|---|---|---|
| `ToolSpec::sequential`, `FnTool::sequential` | calls of the tool run alone, in order | off |
