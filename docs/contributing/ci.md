# Continuous Integration

The [CI workflow](../../.github/workflows/ci.yml) checks formatting, Clippy, tests, doctests,
licenses, WASM compilation and Cargo packages. It runs headless GPU tests on Linux Vulkan using
Mesa's software adapter. The Windows and macOS jobs check the workspace and run the library
tests and CLI, including the native filesystem sidecar cases. Local renderer tests on macOS use
Metal. The facade also runs in isolation with each format, filesystem, post-process, parallel,
and export feature.

```sh
cargo fmt --all -- --check
python3 scripts/check_hygiene.py
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo nextest run --locked --workspace --all-features
cargo test --locked --doc --workspace --all-features
python3 -m unittest discover -s scripts/tests
cargo deny --locked --all-features check
cargo +1.88.0 check --locked --workspace --all-targets --all-features
cargo +1.88.0 check --locked -p baozi --no-default-features --features all-formats,postprocess,archive,export --target wasm32-unknown-unknown
cargo +1.88.0 check --locked -p baozi --no-default-features --features parallel --target wasm32-unknown-unknown
```

Install the WASM target with `rustup target add --toolchain 1.88.0 wasm32-unknown-unknown`.
The [release policy](release-policy.md) lists the package verification command.
The scheduled [scale profile](../testing/scale-profile-policy.md) checks that million-triangle
conditioning produces identical GLB bytes with serial and parallel execution.

The eleven fuzz targets have separate AddressSanitizer smoke jobs and a
[scheduled campaign](../../.github/workflows/fuzz.yml).
[Fuzzing](fuzzing.md) · [Renderer adapter selection](../../tools/consumers/render-wgpu/README.md)

The hygiene check uses Python 3.11 or newer. It checks Cargo version declarations and package
files, source-level lint roots, the module size ceiling with explicit exceptions, and both
coverage and SHA-256 hashes of tracked fixture manifests. Stage new fixtures and their manifest
entries before running the parity check locally.

The Rust job packages the release unit with Cargo, then runs a separate Rust 1.88 consumer
against the extracted archives. The patch compatibility job checks the latest eligible
registry baseline and uses the vertex layout consumer to cover the derive crate.
[Release policy](release-policy.md)
