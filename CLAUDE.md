# intellect

A minimal framework for agentic applications in Rust: traits for completions, tools,
structured output, hooks and persistence, with one small implementation of each. Text only.
A published library, so the public API and semver matter.

## Standards

This repo follows the logos plugin (`~/Code/logos/plugin`). Load the skill before touching
its area:

- `logos:rust`: edition, lints, layout, errors, native `async fn` in traits.
- `logos:open-source`: profile `rust-lib` (licences, CI, releases, GitHub settings).
- `logos:conventions`: 100 columns, justfile recipe names.
- `logos:testing`: what to test; the public API is tested in `tests/`.

Sibling crates with the same shape: `~/Code/evaluate`, `~/Code/recommend`, `~/Code/predict`.

## Rules of the crate

- Few dependencies. Each one needs a reason written beside it in `Cargo.toml`.
- No async runtime in the core; anything that needs a dependency sits behind a feature.
- Text only: no image, audio or video types.

The repo is a workspace of two crates with one version: `intellect` at the root and
`intellect-macros` in `macros/`, the `#[tool]` attribute behind the `macros` feature. The code
the attribute writes calls `intellect::__private`, so the two change together.

`just check` is the full gate.
