# Embeddings

An **embedding** is a vector of numbers that stands for a text, made so that texts with similar
meanings get vectors that point in similar directions. The `Embed` trait is an embedding model:
texts in, one vector for each out. What is done with the vectors, storing or searching them, is up
to you, usually inside a tool or a hook. `Completions` implements `Embed` for servers that speak the
OpenAI embeddings format.

## An embedding model of your own

`Embed` has one method, `embed`, which returns the vectors in the order of the texts. This
stand-in counts letters, which is enough to show the idea offline:

```rust,ignore
{{#rustdoc_include ../../examples/embeddings.rs:embed}}
```

## Finding the closest text

Cosine similarity compares two vectors by their direction: 1 when they point the same way, 0 when
they have nothing in common.

```rust,ignore
{{#rustdoc_include ../../examples/embeddings.rs:cosine}}
```

To search, embed the documents once, embed each query, and take the documents whose vectors are
closest:

```rust,ignore
{{#rustdoc_include ../../examples/embeddings.rs:search}}
```

In an agent, the search goes in a tool the model calls, or in a hook's `before_model` that adds the
closest documents to the request with `Request::add_context` ([Hooks](hooks.md#adding-to-a-request)).

## With a provider

`Completions` embeds with the model set by `embedding_model`, posting to `/embeddings`. Without one
set, `embed` returns `Error::Model` before sending anything
([The Completions client](completions.md)). `Retry` and `Timeout` wrap an `Embed` as they wrap a
model ([Retries and timeouts](retries.md)).

## When it misleads

- Vectors from two embedding models can't be compared. Embed the documents and the queries with
  the same model, and embed again when you change it.
- Close vectors mean similar wording or topic, not a correct answer. Check what the search returns
  on your own data.
