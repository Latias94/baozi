# Continuous Integration

The [CI workflow](../../.github/workflows/ci.yml) checks formatting, Clippy, tests, doctests,
licenses, WASM compilation and Cargo packages. It runs headless GPU tests on Linux Vulkan using
Mesa's software adapter. The Windows and macOS jobs check the workspace and run the library
tests and CLI, including the native filesystem sidecar cases. Local renderer tests on macOS use
Metal. Isolated facade jobs cover each format, `fs`, `archive`, `postprocess`, `parallel`,
`export`, `eval`, `eval-derive`, `image-codec`, `tracing`, `mint`, `glam`, `bytemuck`, and `serde`.

```sh
cargo fmt --all -- --check
python3 scripts/check_hygiene.py
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo nextest run --locked --workspace --all-features
cargo test --locked --doc --workspace --all-features
python3 -m unittest discover -s scripts/tests
cargo deny --locked --all-features check
cargo +1.88.0 check --locked --workspace --all-targets --all-features
cargo +1.88.0 check --locked -p baozi --no-default-features --features all-formats,postprocess,archive,export,eval-derive,image-codec --target wasm32-unknown-unknown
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
licenses, crate lints, production module size, and the SHA-256 hashes and coverage of tracked
fixture manifests. It also validates the draft registry manifest and its placeholder digest.
Stage new fixtures and their manifest entries before running the parity check locally.

The Rust job packages the release unit with Cargo, then runs three examples and the CLI
against the extracted archives using Rust 1.88. The patch compatibility job checks the latest
eligible registry baseline and builds its archived vertex layout example against the candidate.
[Release policy](release-policy.md)
