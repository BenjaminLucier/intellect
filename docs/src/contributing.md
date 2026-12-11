# Development

How to build, check and contribute is in
[CONTRIBUTING.md](https://github.com/BenjaminLucier/intellect/blob/main/CONTRIBUTING.md): the
toolchain, the commands CI runs, and how pull requests and commit messages are written.

The repository is a workspace of two crates with one version: `intellect` at the root, and
`intellect-macros` in `macros/`, the `#[tool]` attribute. The code the attribute writes calls
hidden functions of `intellect`, so the two change together. Tests are in `tests/` and use only the
public API. A test that calls a real provider, `tests/live.rs`, runs only when asked for.

## This book

The book's source is in `docs/src`, and the code it shows is the programs in `examples/`, pulled in
by anchor. CI builds the book and runs every example, and each example `assert!`s what its page
says, so a change in behaviour that the book doesn't follow fails the build. The examples stand in
for a model with scripted replies, so they need no network and no key.

To build the book, or preview it with live reload:

```sh
cargo install --locked mdbook@0.5.4 mdbook-mermaid@0.17.1 mdbook-katex@0.10.0
mdbook build docs
mdbook serve docs --open
```

To run every example as CI does:

```sh
for example in examples/*.rs; do
    cargo run --all-features --locked --example "$(basename "$example" .rs)"
done
```

When an example's output changes, update the output shown on its page.
