# Continuous Integration

Baozi uses a Bevy-style two-tier GitHub Actions pipeline backed by read-only pull-request caches
and a zero-dependency local CI runner (`tools/ci`) so contributors can reproduce hosted checks
before pushing.

## Local CI runner (`cargo ci`)

The repository configures a Cargo alias in [`.cargo/config.toml`](../../.cargo/config.toml) for
the private [`tools/ci`](../../tools/ci) workspace crate:

```sh
cargo ci                              # Default PR preset: lints, test, compile
cargo ci lints                        # fmt, hygiene, Clippy, rustdoc, cargo-deny, scripts/tests
cargo ci test                         # Workspace nextest + doctests
cargo ci render                       # Headless minimal_wgpu example
cargo ci compile --msrv               # Minimal, standalone, WASM, and Rust 1.97.1 checks
cargo ci features --shard 1/4         # Sharded isolated facade feature matrix (39 profiles)
cargo ci features --filter format-usd # Single or subset facade feature profiles
cargo ci fidelity                     # GLB export, FBX round-trip, and pinned corpus fidelity
cargo ci package --toolchain 1.97.1   # Package all 22 crates and run packaged consumer checks
cargo ci licenses                     # Verify CLI (3 triples) and WASM/Python binding notices
cargo ci fuzz                         # Fuzz metadata, seed regressions, and corpus SHA-256 sums
cargo ci fuzz --asan --shard 1/4      # Sharded AddressSanitizer smoke runs (16 targets)
cargo ci bindings                     # Standalone @baozi3d/wasm and baozi3d checks
cargo ci integrations                 # Standalone baozi-bevy and web workbench checks
cargo ci all                          # Full local suite
cargo ci --dry-run all                # Inspect planned commands without executing them
```

Useful environment overrides:
- `BAOZI_PYTHON`: override the Python executable (defaults to `python3`, or `python` on Windows).
- `BAOZI_GLTF_VALIDATOR`: path or Node module name for Khronos `gltf-validator` during `fidelity`.
- `BAOZI_FIDELITY_REPORT_DIR`: directory for corpus fidelity JSON and Markdown reports.

## Two-tier GitHub Actions scheduling

| Tier | Workflow | Triggers | Purpose |
| --- | --- | --- | --- |
| Tier 1 (Path-aware PR & `main` gate) | [CI](../../.github/workflows/ci.yml) | `pull_request`, `merge_group`, `push` (`main`), `workflow_dispatch` | Unified path-aware CI planned by [`scripts/ci_plan.py`](../../scripts/ci_plan.py) with a single required **`CI Gate`** aggregator: runs `workflow-analysis` (`actionlint` + `zizmor`), `lints` (incl. version sync, `binstall` contract, licenses), `test-linux` (Mesa Vulkan `minimal_wgpu` + workspace `nextest` + doctests), `compile-portable`, `corpus-fidelity` (Khronos `gltf-validator` + Three.js), `openusd-cohort`, `wasm` (`@baozi3d/wasm` + `workerd`), `python` (`baozi3d` wheels + `mypy`), `bevy` (`baozi-bevy`), and PR offline `web-check` — skipping unaffected owners cleanly on scoped or docs-only diffs. |
| Tier 2 (Merge Queue & full validation) | [Full Validation](../../.github/workflows/validation-jobs.yml) | `merge_group`, path-filtered `push` (`main`), PR label `run-full-ci`, `workflow_dispatch` | Heavy cross-platform and exhaustive checks: Rust `1.97.1` MSRV + 24-crate packaging & consumer verification, static `musl` `FROM scratch` qualification, Windows/macOS native test runs, 4-shard isolated facade features (all 44 profiles), 2-shard ASan fuzz smoke (all 16 targets), and canonical SemVer checks. |
| Site deployment | [Deploy GitHub Pages](../../.github/workflows/pages.yml) | Path-filtered `push` (`main`), `workflow_dispatch` | Builds and deploys the live landing page and `/demo/` WASM workbench (PR offline checks run in `ci.yml`). |
| Release preflight & verify-first release | [Release Preflight](../../.github/workflows/release-preflight.yml), [Release](../../.github/workflows/release.yml), [Publish Crates](../../.github/workflows/publish-crates.yml), [Publish PyPI](../../.github/workflows/publish-pypi.yml), [Publish npm](../../.github/workflows/publish-npm.yml) | `workflow_dispatch` (preflight) / `push: tags: ['v*']` (release train) | Read-only pre-tag qualification (`check_semver.py`, 4-OS native CLI smoke, `binstall` contract, Python wheels, npm/`workerd`, Web Pages, `preflight-evidence.json`). Pushing `vX.Y.Z` triggers OIDC publishing across crates.io, PyPI, and npm alongside 4-OS CLI build/smoke; `release.yml` waits for independent public readback across all registries, attests SLSA build provenance, and atomically creates the GitHub Release and Release Notes as the final step. |
| Cache warmer | [Update CI Caches](../../.github/workflows/update-caches.yml) | Dependency-path-filtered `push` (`main`), weekly `schedule`, `workflow_dispatch` | Exclusively builds and saves shared `target/` caches on `main` when `Cargo.toml`, `Cargo.lock`, `package-lock.json`, or CI actions change. |
| Scheduled campaigns | [Scheduled Fuzz](../../.github/workflows/fuzz.yml), [Scheduled Scale Profile](../../.github/workflows/scale.yml), [Wild Asset Corpus](../../.github/workflows/wild-corpus.yml) | `schedule` / `workflow_dispatch` | Extended nightly ASan fuzzing, million-triangle serial/parallel GLB parity, and wider fixture corpus sweeps. |

All third-party GitHub Actions are pinned to 40-character commit SHAs, and Rust toolchain/cache/tool
setup is centralized in [`.github/actions/setup-rust`](../../.github/actions/setup-rust/action.yml).
To run the Tier-2 full validation suite on an open pull request before entering the Merge Queue,
apply the `run-full-ci` label to the pull request.

## Anti-eviction cache policy

GitHub Actions enforces a 10 GB per-repository cache limit with LRU eviction. Letting every pull
request save its own Rust `target/` cache causes rapid thrashing across concurrent PRs.

- **PRs and validation runs are read-only**: every `Swatinem/rust-cache` step via
  `.github/actions/setup-rust` in `ci.yml`, `validation-jobs.yml`, `pages.yml`,
  `release-preflight.yml`, `fuzz.yml`, and `scale.yml` sets `save-if: "false"` against an
  explicit `shared-key` (`linux-stable`, `linux-msrv`, `native-windows-latest`,
  `native-macos-latest`, `fuzz-nightly`, `bindings-wasm`, `bindings-python`, `bevy-1.97.1`,
  `bevy-stable`, `pages-wasm`).
- **Only `main` writes caches**: [`update-caches.yml`](../../.github/workflows/update-caches.yml)
  is the sole writer (`save-if: "true"`), keeping Cargo profiles aligned (`CARGO_PROFILE_DEV_DEBUG=0`,
  `CARGO_PROFILE_TEST_DEBUG=0`, `CARGO_INCREMENTAL=0`) so downstream jobs hit warm artifacts
  without eviction churn.

## Feature, hygiene, and packaging coverage

| Gate | Coverage |
| --- | --- |
| Minimal packages | `baozi`, `baozi-core`, `baozi-image-codec`, `baozi-draco`, `baozi-import`, `baozi-format-gltf`, `baozi-eval`, and `baozi-export` without defaults. `baozi-import` also runs with only `xml` or only `binary-derive`. |
| Standalone format crates | `baozi-format-mesh` compiles without defaults and tests `stl`, `obj`, and `ply` individually; `baozi-format-robotics` tests `urdf` and `mjcf` individually; `baozi-format-bvh` and `baozi-export-gltf` run standalone. |
| Isolated facade (44 profiles) | Every individual `format-*`, `export-*`, codec, interop, modeling, session, and processing feature on `baozi`, plus `format-usd,export` and `parallel` paired with `format-fbx`, `format-gltf`, `format-usd`, and `image-codec`, distributed across 4 balanced shards. |
| WASM portability | Combined facade profile on stable and Rust `1.97.1`, plus bare `baozi-eval`, `baozi-import` (`xml`), `baozi` (`parallel`, `format-bvh`, and robotics/mesh combinations) targeting `wasm32-unknown-unknown`. |
| Hygiene & supply chain | `scripts/check_hygiene.py` enforces `#![forbid(unsafe_code)]` across core, fuzz, Bevy, demo, and WASM crates, zero hand-written `unsafe` and unwind panics in `baozi3d`, `#![deny(missing_docs)]` on publishable libs, `<= 750` lines/file (`<= 550` in `baozi-draco`), zero exact `=` version pins, SHA-256 fixture manifests, binding versions/notices, and draft registry metadata. `cargo deny` audits root, fuzz, WASM, and Python lockfiles. |
| Lockstep packaging | Packages all 24 publishable crates (`cargo package --locked --all-features`) and verifies `engine_vertex_layout`, `retro_archive`, `wasm_memory_io`, and CLI smoke readback on Rust `1.97.1` via `scripts/check_packaged_consumer.py`. |
| Python versions | Hosted CI pins Python 3.13. Hygiene, packaging, and registry scripts require Python 3.11+ (`tomllib`); `scripts/run_wild_corpus.py` uses only the standard library and supports Python 3.9–3.13. |

See also: [Fuzzing](fuzzing.md) | [Release policy](release-policy.md) | [Behavior gates](../testing/behavior-gates.md) | [Wild corpus](../testing/wild-corpus.md) | [Scale profile policy](../testing/scale-profile-policy.md) | [Renderer adapter selection](../../tools/consumers/render-wgpu/README.md)
