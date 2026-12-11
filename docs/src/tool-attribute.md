# Tools from functions

The `#[tool]` attribute makes a tool of a function. The function's name is the tool's name, its
doc comment is the description the model reads, and its parameters are what the model fills in,
each described by its own doc comment. It is behind the `macros` feature, which turns on
`schemars`. Reach for it when a tool is a plain function; write a `Tool` by hand when it needs
fields of its own, such as a database pool.

## A tool from a function

```rust,ignore
{{#rustdoc_include ../../examples/tool_attribute.rs:add}}
```

The attribute adds a unit struct named after the function, here `AddTool`, which is the tool: a
value to give to `Agent::tool`. What the model is told:

```rust,ignore
{{#rustdoc_include ../../examples/tool_attribute.rs:spec}}
```

The function can be `async` or not.

## The parameters

- Each parameter's type needs serde's `Deserialize` and schemars' `JsonSchema`, since the
  arguments are read from the model's JSON.
- An `Option` is a parameter the model may leave out: it isn't listed as required.
- Attributes for serde and schemars on a parameter work as they do on a struct's field.

```rust,ignore
{{#rustdoc_include ../../examples/tool_attribute.rs:greet}}
```

What the function returns is given to the model as it is when it's a string, and as JSON
otherwise. A function that returns a `Result` fails as a tool with its error, which the agent tells
the model about ([Tools](tools.md#when-a-call-fails)).

## The context and options

A parameter of the type `&Context<'_, S>` gets the call's context, and makes the tool one for
threads with the state `S`. Without one, the tool works on any thread. This tool adds to a running
total kept in the state:

```rust,ignore
{{#rustdoc_include ../../examples/tool_attribute.rs:total}}
```

```rust,ignore
{{#rustdoc_include ../../examples/tool_attribute.rs:run}}
```

The attribute takes two options:

| Option | What it does | Default |
|---|---|---|
| `name = "..."` | the name the model calls the tool by | the function's name |
| `sequential` | calls of this tool run alone, in the order the model asked | off |

## What it writes

The attribute writes a unit struct that implements `Tool`, with the function's visibility and doc
comment. Its name is the function's in `UpperCamelCase` with `Tool` after it: `add` gives
`AddTool`, `add_to_total` gives `AddToTotalTool`, and `r#move` gives `MoveTool`. The name the model
sees is still the function's, or the one given by `name = "..."`.

The function stays as it was written, without the attributes on its parameters. It can still be
called by its name, from a test say, and the name is free for a `let` binding or a closure
parameter elsewhere in the module:

```rust,ignore
{{#rustdoc_include ../../examples/tool_attribute.rs:call}}
```

The struct gets its own name, rather than the function's, because a unit struct is also a
pattern: a `let add = ...` in the same module would then be read as a match against the struct,
and not compile.

The function can't be generic. The code the attribute writes calls hidden functions of this crate,
so `intellect` and `intellect-macros` must be the same version; Cargo sees to that, as `intellect`
asks for the exact version.
