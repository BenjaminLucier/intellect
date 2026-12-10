# List the recipes.
default:
    @just --list

# Everything CI checks, except semver-checks, which compares with the release on crates.io.
check: lint test
    cargo fmt --all --check
    cargo hack clippy --feature-powerset --locked -- -D warnings
    cargo +1.85 check --all-features --locked
    RUSTDOCFLAGS="--cfg docsrs -D warnings" cargo +nightly doc --no-deps --all-features --locked
    cargo publish --dry-run --locked --allow-dirty
    cargo deny --locked check
    zizmor .github/workflows

# Format the code.
fmt:
    cargo fmt --all

# Lint and type-check.
lint:
    cargo clippy --all-targets --all-features --locked -- -D warnings

# Run every test, doc tests included.
test:
    cargo nextest run --all-features --locked
    cargo test --doc --all-features --locked
