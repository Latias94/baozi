# Continuous Integration

The [CI workflow](../../.github/workflows/ci.yml) checks formatting, Clippy, tests, doctests,
rustdoc with warnings denied, licenses, WASM compilation and Cargo packages. The Linux Rust job
runs the full workspace suite, including headless Vulkan tests on Mesa's software adapter.
The Windows and macOS jobs check the workspace and run the 22 publishable packages' tests,
including the CLI and filesystem sidecar cases. GPU tests on other backends are separate.
[Renderer adapter selection](../../tools/consumers/render-wgpu/README.md)

| Feature gate | Coverage |
| --- | --- |
| Minimal packages | `baozi`, `baozi-core`, `baozi-image-codec`, `baozi-draco`, `baozi-import`, `baozi-format-gltf`, `baozi-eval`, and `baozi-export` without defaults. `baozi-import` also runs separately with only `xml` or only `binary-derive`. |
| Standalone format crates | `baozi-format-mesh` compiles without defaults and runs tests with each of `stl`, `obj`, and `ply` enabled individually. `baozi-export-gltf` runs without defaults. |
| Isolated facade | Each `format-*` and `export-*` feature, plus `draco`, `archive`, `fs`, `postprocess`, `fingerprint`, `parallel`, `export`, `eval`, `eval-derive`, `binary-derive`, `image-codec`, `tracing`, `mint`, `glam`, `bytemuck`, and `serde`, without defaults. |
| Facade combinations | `format-obj,postprocess`, `export,format-vrm`, `format-usd,export`, and `parallel` with each of `format-fbx`, `format-gltf`, `format-usd`, and `image-codec`. |
| WASM compile checks | The combined facade profile below on stable and Rust 1.95.0. On Rust 1.95.0, also check bare `baozi-eval`, `baozi-import` with `xml`, and the facade with only `parallel`. These are compile checks, not browser tests. |

```sh
cargo fmt --all -- --check
python3 scripts/check_hygiene.py
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo nextest run --locked --workspace --all-features
cargo test --locked --doc --workspace --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps --all-features
python3 -m unittest discover -s scripts/tests
cargo deny --locked --all-features check
cargo deny --locked --all-features --manifest-path fuzz/Cargo.toml check
cargo +1.95.0 check --locked --workspace --all-targets --all-features
cargo +1.95.0 check --locked -p baozi --no-default-features \
  --features all-formats,postprocess,archive,export,eval-derive,binary-derive,image-codec,draco,parallel \
  --target wasm32-unknown-unknown
cargo +1.95.0 check --locked -p baozi --no-default-features --features parallel --target wasm32-unknown-unknown
```

Install the WASM target with `rustup target add --toolchain 1.95.0 wasm32-unknown-unknown`.

The 13 fuzz targets have separate AddressSanitizer smoke jobs and a
[scheduled campaign](../../.github/workflows/fuzz.yml). The smoke matrix includes
`draco_decode` and `image_codec_transcode`, alongside format, registry, edit lifecycle,
and export round-trip targets.
[Fuzzing](fuzzing.md)

The Rust and wild-corpus jobs pin Python 3.13. The hygiene, package and registry tools use the
standard-library `tomllib` and need at least Python 3.11. The standalone wild-corpus runner uses
only the standard library and supports Python 3.9–3.13. The hygiene check covers Cargo version
declarations, package licenses, source hygiene (including the Bevy adapter), and the SHA-256
hashes and coverage of tracked fixture manifests. It also validates the draft registry manifest
and placeholder digest. Stage new fixtures and their manifest entries before the local parity
check.

The Rust job packages all 22 crates with Cargo and uses Rust 1.95.0 to run
`engine_vertex_layout`, `retro_archive`, `wasm_memory_io`, and CLI smoke checks against the
extracted archives. The CLI smoke covers feature and quality inspection and GLB/USDZ readback.
On a patch release, compatibility CI checks the eligible registry baseline and runs its
archived vertex-layout and binary-reader examples against the candidate in separate consumers.
[Release policy](release-policy.md)

The [Integrations workflow](../../.github/workflows/integrations.yml) formats, lints and tests
the standalone Bevy workspace on relevant changes or by manual dispatch. Its headless asset
loading and scene tests use a pinned Bevy version outside Baozi's core toolchain contract.
The manually dispatched [Wild Asset Corpus workflow](../../.github/workflows/wild-corpus.yml)
builds the CLI, scans pinned fixture roots and retains bounded JSON and Markdown reports.
The scheduled [scale profile](../testing/scale-profile-policy.md) compares GLB bytes from serial
and parallel conditioning at a million triangles.
[Behavior gates](../testing/behavior-gates.md) · [Wild corpus](../testing/wild-corpus.md)
