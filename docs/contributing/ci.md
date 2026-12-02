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

The standalone Cargo workspaces use their own lockfiles. Run their native checks from the
repository root with the following commands.

```sh
cargo test --locked --manifest-path fuzz/Cargo.toml
cargo +1.97.1 nextest run --locked --manifest-path integrations/baozi-bevy/Cargo.toml \
  --features bevy/debug_glam_assert
cargo test --locked --manifest-path web/demo/wasm/Cargo.toml
cargo test --locked --manifest-path bindings/baozi-wasm/Cargo.toml
cargo test --locked --manifest-path bindings/baozi-python/Cargo.toml
cargo deny --locked --all-features --config deny.toml --manifest-path bindings/baozi-wasm/Cargo.toml check
cargo deny --locked --all-features --config deny.toml --manifest-path bindings/baozi-python/Cargo.toml check
```

The 16 fuzz targets have separate AddressSanitizer smoke jobs and a scheduled campaign.
The matrix covers STL, OBJ, PLY, glTF, 3MF, FBX, COLLADA, USD, BVH, URDF, and MJCF imports,
plus registry detection, edit lifecycle, export round-trips, Draco decoding, and image
transcoding. [Scheduled Fuzz workflow](../../.github/workflows/fuzz.yml) · [Fuzzing](fuzzing.md)

The Rust, fidelity, and wild-corpus jobs pin Python 3.13. The hygiene, package and registry
tools use the standard-library `tomllib` and need at least Python 3.11. The wild-corpus runner uses
only the standard library and supports Python 3.9–3.13. Hygiene checks dependency declarations,
package licenses, and Rust sources in the root and standalone workspaces. Both bindings must
include a README and copies of the root licenses, and their Cargo and npm or Python metadata
must match the root workspace version. The Python binding's Rust sources must be free of
hand-written `unsafe`, and any explicit panic strategy must be `unwind`. The hygiene check also
validates SHA-256 fixture manifests, the draft registry manifest, and the placeholder digest.
Stage new fixtures and their manifest entries before the local parity check.

The Rust job packages all 22 crates with Cargo and uses Rust 1.95.0 to run
`engine_vertex_layout`, `retro_archive`, `wasm_memory_io`, and CLI smoke checks against the
extracted archives. The CLI smoke covers feature and quality inspection and GLB/USDZ readback.
On a patch release, compatibility CI checks the eligible registry baseline and runs its
archived vertex-layout and binary-reader examples against the candidate in separate consumers.
[Release policy](release-policy.md)

The Integrations workflow formats, lints and tests
the standalone Bevy workspace on relevant changes or by manual dispatch. Its headless asset
loading and scene tests use a pinned Bevy version outside Baozi's core toolchain contract.
[Integrations workflow](../../.github/workflows/integrations.yml)

The Pages workflow runs the native tests in `web/demo/wasm` before building the WASM workbench
and site. [Pages workflow](../../.github/workflows/pages.yml)

The Bindings workflow runs on changes to the bindings, shared Rust sources, test fixtures,
root manifest, and license policy. It tests both packages on Rust 1.95.0 and stable and
audits their locked dependency graphs with cargo-deny 0.20.2 and all features enabled.
The `@baozi/wasm` job lints the native and WASM targets, builds all three WASM variants,
runs Node 22 smoke tests including `loadBundle`, checks ES2022 types, and dry-runs `npm pack`.
The `baozi3d` job lints the native and extension-module configurations, builds a release
wheel, and runs pytest against the wheel in fresh Python 3.9 and 3.13 environments.
On Python 3.13, strict mypy and stubtest check the installed package's PEP 561 typing.
[Bindings workflow](../../.github/workflows/bindings.yml)

The pinned asset fidelity job runs the GLB writer tests and the manifest cohort with
Khronos glTF Validator `2.0.0-dev.3.10`. It runs on pull requests and pushes to `main`.
The manually dispatched workflow uses the same gate across the wider fixture set and
retains bounded JSON and Markdown reports.
[Wild Asset Corpus workflow](../../.github/workflows/wild-corpus.yml)
The scheduled [scale profile](../testing/scale-profile-policy.md) compares GLB bytes from serial
and parallel conditioning at a million triangles.
[Behavior gates](../testing/behavior-gates.md) · [Wild corpus](../testing/wild-corpus.md)
