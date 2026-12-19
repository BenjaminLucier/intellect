# intellect

A minimal, pluggable skeleton for building agentic applications in Rust: a few traits, and
small default implementations of each. Text only.

[Book](https://benjaminlucier.github.io/intellect/) · [API docs](https://docs.rs/intellect) ·
[Contributing](CONTRIBUTING.md)

```sh
cargo add intellect --features completions,schemars
```

```rust
use intellect::{Agent, Completions, Thread, tool};

let model = Completions::new("https://openrouter.ai/api/v1", "anthropic/claude-sonnet-5.5")
    .api_key(key);
let agent = Agent::new(model)
    .system("You are a careful calculator.")
    .tool(tool("add", "Adds two whole numbers.", async |Add { a, b }| Ok::<_, Error>(a + b)));

let mut thread = Thread::new();
thread.user("What is 2 + 3?");
let answer = agent.run(&mut thread).await?.done()?;
```

| Trait | What it is | Shipped |
|---|---|---|
| `Model` | one request in, one reply out | `Completions` (the `completions` feature) |
| `Embed` | texts in, vectors out | `Completions` |
| `Tool`, `Tools` | what the model can call | `FnTool`, `SubAgent`, `Mcp` (the `mcp` feature) |
| `Hook` | watches and steers a run | `Persist`, `DropOldest`, `Summarize` |
| `Store` | where threads are kept | `MemoryStore` |

Everything else is built from these: wrap a `Model` or `Tools` for caching and fallbacks, add
tools and hooks to an agent, and use a hook to change, refuse or pause any step. An agent built
with `.streaming()` gives its hooks each reply as it is written (`Hook::on_delta`). The core needs
no async runtime and depends only on serde, `serde_json` and thiserror.

For a typed answer in place of text, `Agent::extract` tells the model the shape of a type and
reads its reply into one. [`examples/extract.rs`](examples/extract.rs) is a whole data extractor:

```rust
#[derive(Deserialize, JsonSchema)]
struct Invoice {
    /// The invoice's number, as printed.
    number: String,
    /// The amount to pay, tax included.
    total: f64,
}

let invoice: Invoice = agent.extract(&mut thread, |_| Ok(())).await?;
```

Two wrappers ship behind the `tokio` feature. `Retry` tries a failed call again and `Timeout`
gives up on a slow one; each wraps a model, an embedder, one tool or a set of tools, so every
piece can have its own rule. The waits double and can have jitter; `Retry::backoff` takes any
iterator of waits in their place, the backoffs of [backon](https://docs.rs/backon) included:

```rust
let model = Retry::new(Timeout::new(model, Duration::from_secs(30))).attempts(5).jitter();
let agent = Agent::new(model).tool(Timeout::new(search, Duration::from_secs(10)));
```

Two hooks keep a long thread within the model's context window. `DropOldest` drops the oldest
messages once the thread is over a limit, and `Summarize` has a model, the agent's own or a
cheaper one, write a summary in their place. The limit is a number of messages:

```rust
let agent = Agent::new(model).hook(Summarize::new(cheap_model, 40));
```

With the `macros` feature, `#[tool]` makes a tool of a function: its name and doc comment
describe the tool, and its parameters, with their own doc comments, are what the model fills in.
The tool is a unit struct named after the function, here `AddTool`, and the function stays as it
was.

```rust
/// Adds two whole numbers.
#[tool]
async fn add(
    /// The first number.
    a: i64,
    /// The second number.
    b: i64,
) -> i64 {
    a + b
}

let agent = Agent::new(model).tool(AddTool);
```

The `mcp` feature gives an agent the tools of a
[Model Context Protocol](https://modelcontextprotocol.io) server, reached over HTTP or run as a
command. The client underneath is [rmcp](https://docs.rs/rmcp), the official SDK, re-exported as
`intellect::rmcp` for the rest of the protocol. What `connect` returns is a set of tools like any
other, so `Retry` and `Timeout` wrap it too:

```rust
let docs = Mcp::http("https://example.com/mcp").bearer(token).connect().await?;
let files = Mcp::command(Command::new("my-mcp-server")).connect().await?;
let agent = Agent::new(model).tools(Timeout::new(docs, Duration::from_secs(30))).tools(files);
```

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in this project by you, as defined in the
Apache-2.0 license, shall be dual licensed as above, without any additional
terms or conditions.
