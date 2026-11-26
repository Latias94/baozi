# Continuous Integration

The [CI workflow](../../.github/workflows/ci.yml) checks formatting, Clippy, tests, doctests,
licenses, WASM compilation and Cargo packages. It runs headless GPU tests on Linux Vulkan using
Mesa's software adapter. On macOS, the renderer tests use Metal.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo nextest run --locked --workspace --all-features
cargo test --locked --doc --workspace --all-features
cargo deny --locked --all-features check
cargo +1.88.0 check --locked --workspace --all-targets --all-features
cargo +1.88.0 check --locked -p baozi --no-default-features --features all-formats,postprocess --target wasm32-unknown-unknown
```

Install the WASM target with `rustup target add --toolchain 1.88.0 wasm32-unknown-unknown`.
The [release policy](release-policy.md) lists the package verification command.

The six fuzz targets have separate AddressSanitizer smoke jobs and a
[scheduled campaign](../../.github/workflows/fuzz.yml).
[Fuzzing](fuzzing.md) · [Renderer adapter selection](../../tools/consumers/render-wgpu/README.md)
