# Contributing

Thanks for helping out! Bug reports, ideas and pull requests are welcome.

## Before you start

- **Bugs and small fixes:** a PR is welcome, ideally with a failing test.
- **Features and larger changes:** please open an issue first so we can agree
  on the approach before you spend time on it.
- Keep PRs small and focused, and justify every new dependency.
- By taking part you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## Building

You need Rust 1.88 or newer. `cargo test --workspace --all-features` builds and tests everything.

With [just](https://just.systems/), `just check` runs the checks below, apart from the semver check.
It needs [cargo-nextest](https://nexte.st/), [cargo-hack](https://github.com/taiki-e/cargo-hack),
[cargo-deny](https://embarkstudios.github.io/cargo-deny/) and [zizmor](https://docs.zizmor.sh/).

## Checks

CI runs the following, and all must pass:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo hack clippy --workspace --feature-powerset --locked -- -D warnings
cargo +1.88 check --workspace --all-features --locked
RUSTDOCFLAGS="--cfg docsrs -D warnings" cargo +nightly doc --workspace --no-deps --all-features --locked
cargo semver-checks check-release --package intellect
cargo publish --dry-run --locked
cargo deny --locked check
```

Tests run on Linux, macOS and Windows. zizmor checks `.github/workflows/`.

## How the code is organised

- The crate is a few traits (`Model`, `Embed`, `Tool`, `Tools`, `Hook`, `Store`) and one small
  implementation of each. A new feature should be something built from them, not a new concept.
- The core depends on serde, `serde_json` and thiserror only, and needs no async runtime. Anything
  that needs more goes behind a feature.
- Tests live in `tests/` and use only the public API.

## Commit messages and PR titles

Commits follow [Conventional Commits](https://www.conventionalcommits.org/),
since the changelog is generated from them: `feat:` for new behaviour, `fix:`
for bugs, and `docs`, `refactor`, `test`, `perf`, `ci` or `chore` for the
rest. Mark breaking changes with `!`, as in `feat!: ...`.

PRs are squash-merged, so the **PR title** becomes the commit message, and CI
checks that it is a Conventional Commit.

## Who decides

This project is maintained by one person, who reviews every change and makes
the final call on direction. That's a matter of scale, not a closed door: if
you contribute regularly and want a bigger role, such as reviewing, owning a
part of the code or helping steer it, say so in an issue. This section will
change as the project gains maintainers.

## License

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in this project by you shall be licensed under the
project's license (`MIT OR Apache-2.0`), as defined in the Apache-2.0
license, without any additional terms or conditions.
There is no CLA and no sign-off requirement.
