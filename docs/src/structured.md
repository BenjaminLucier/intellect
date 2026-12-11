# Structured answers

A **structured answer** is a reply read into a Rust type in place of text. The model is told the
shape of the type as a JSON Schema, and its answer is parsed into a value of that type. Reach for it
to extract data from text, to classify, or to get any answer the program goes on to use rather
than show.

## Extracting a type

With the `schemars` feature, `Agent::extract` works the schema out from the type, doc comments
included:

```rust,ignore
{{#rustdoc_include ../../examples/structured.rs:type}}
```

```rust,ignore
{{#rustdoc_include ../../examples/structured.rs:extract}}
```

`extract` runs the thread as `run` does, tools and hooks included, and reads the answer as the
type. The answer stays in the thread as text, like any other reply.

## The schema the model is told

The request's `output` holds the shape the reply must have, an `Output` with a `name` and a
`schema`:

```rust,ignore
{{#rustdoc_include ../../examples/structured.rs:schema}}
```

The schema is the strict form providers want: every object lists all its properties as required
and allows no others. An `Option` field stays optional by being nullable, so it comes back as
`null`, not left out. The `$schema` line schemars writes is removed, because some providers refuse
it.

`Completions` sends the schema as a strict `json_schema` response format, so the server holds the
reply to it ([The Completions client](completions.md#structured-output)). A model of your own reads
`Request::output` and does what its provider needs.

## A schema of your own

`Agent::extract_with` takes the schema as JSON, for a type without `JsonSchema` or a schema written
by hand. It needs no feature:

```rust,ignore
{{#rustdoc_include ../../examples/structured.rs:extract_with}}
```

A schema you pass must follow the strict rules itself if the provider enforces them: every object
with `"additionalProperties": false` and all its properties required.

## When it fails

```rust,ignore
{{#rustdoc_include ../../examples/structured.rs:wrong_shape}}
```

- An answer that isn't JSON of the type is an `Error::Json`. The answer is still in the thread.
- A run that pauses or reaches the step limit is an `Error::Paused` or `Error::StepLimit`, since
  there is no answer to read.
- Any error `run` returns, `extract` returns too.

The schema tells the model the shape; it doesn't check meaning. A date in the wrong format, or a
total that doesn't add up, parses fine. Check what matters in your program after `extract`.
