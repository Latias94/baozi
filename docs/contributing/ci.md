# Continuous Integration

The [CI workflow](../../.github/workflows/ci.yml) checks formatting, Clippy, workspace tests,
doctests, the dependency policy, the browser WebAssembly build, and Cargo archives on stable Rust.
Run the same checks from the workspace root.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo nextest run --locked --workspace --all-features
cargo test --locked --doc --workspace --all-features
cargo deny --locked check
cargo check --locked -p baozi --no-default-features --features all-formats,postprocess --target wasm32-unknown-unknown
cargo package --locked -p baozi-operation -p baozi-io
```

Install `wasm32-unknown-unknown` with `rustup target add wasm32-unknown-unknown`. The
[dependency policy](../../deny.toml) lists accepted licenses, registry sources, and runtime bans.

Linux CI runs a bounded AddressSanitizer smoke for each fuzz target. Longer scheduled runs retain
corpora for later campaigns. See [Fuzzing](fuzzing.md) for the toolchain and local commands.
