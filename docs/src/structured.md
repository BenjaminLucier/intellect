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

Its second argument is a check on the answer, covered [below](#checking-the-answer). `|_| Ok(())`
takes any answer of the type.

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
by hand, and a check as `extract` does. It needs no feature:

```rust,ignore
{{#rustdoc_include ../../examples/structured.rs:extract_with}}
```

A schema you pass must follow the strict rules itself if the provider enforces them: every object
with `"additionalProperties": false` and all its properties required.

## Checking the answer

A schema gives the shape of the answer but can't check what it says. An answer can parse and
still be wrong: a date in words where digits were asked for, a field that repeats itself, a quote
that isn't in the source. The check passed to `extract` catches these. It takes the answer and
returns `Err` with the problem, written for the model:

```rust,ignore
{{#rustdoc_include ../../examples/structured.rs:check}}
```

When the check refuses an answer, or the answer isn't JSON of the type, the agent adds the problem
to the thread as a user message and runs the thread again, so the model sees its answer and what
was wrong with it. `Agent::max_reasks` sets how many times it asks again; the default is once, and
zero takes the first answer. Each of these runs is a run of its own to the hooks, with its own step
limit.

The check is a plain function, so it can be as strict as the use needs: a length limit, no
repeated phrases, every quote found in the source. It can't call a model; for a second model's
judgement, run another agent on the answer after `extract` returns.

## When it fails

```rust,ignore
{{#rustdoc_include ../../examples/structured.rs:wrong_shape}}
```

- An answer that isn't JSON of the type, once no re-asks are left, is an `Error::Json`.
- An answer the check still refuses once no re-asks are left is an `Error::Rejected`, which holds
  the check's last problem.
- Either way, every answer and every re-ask is still in the thread.
- A run that pauses or reaches the step limit is an `Error::Paused` or `Error::StepLimit`, since
  there is no answer to read.
- Any error `run` returns, `extract` returns too.

