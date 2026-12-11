# List the recipes.
default:
    @just --list

# Everything CI checks, except semver-checks, which compares with the release on crates.io.
check: lint test examples book
    cargo fmt --all --check
    cargo hack clippy --workspace --feature-powerset --locked -- -D warnings
    cargo +1.88 check --workspace --all-features --locked
    RUSTDOCFLAGS="--cfg docsrs -D warnings" cargo +nightly doc --workspace --no-deps --all-features --locked
    cargo publish --workspace --dry-run --locked --allow-dirty
    cargo deny --locked check
    zizmor .github/workflows

# Format the code.
fmt:
    cargo fmt --all

# Lint and type-check.
lint:
    cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

# Run every test, doc tests included.
test:
    cargo nextest run --workspace --all-features --locked
    cargo test --doc --workspace --all-features --locked

# Run every example: each checks what the book says about it.
examples:
    for example in examples/*.rs; do cargo run --quiet --all-features --locked --example "$(basename "$example" .rs)" > /dev/null; done

# Build the book into docs/book. `mdbook serve docs --open` previews it as you edit.
book:
    mdbook build docs
