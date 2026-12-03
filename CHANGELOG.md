# Changelog

All notable changes to Baozi are documented in this file.

The format follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/), and the 22
publishable Rust crates share one lockstep version adhering to
[Semantic Versioning](https://semver.org/) within each `0.x` minor line (see
[Release policy](docs/contributing/release-policy.md)).

## [Unreleased]

### Added

- **Progress, cancellation, and preflight ergonomics (`baozi-core`, `baozi-import`, `baozi-format-*`, `baozi-postprocess`, `baozi-eval`, `baozi-export`, `baozi`):**
  - Added `Scene::validate_with_cancellation` with periodic checkpoints wired through import, post-processing, and export validation.
  - Added throttled byte/item progress reporting during primary stream reads, FBX/USD/OBJ/PLY parsing, `TranscodeImages` per-image processing, and export encoding.
  - Added `ExportReport::loss_occurred` and `ExportReport::diagnostics_truncated` so `has_losses` / `is_lossless` stay accurate even when `max_diagnostics` is zero or saturated.
  - Added `Importer::probe_bytes`, `Importer::probe_asset`, `Importer::supports_extension`, `ImportLimits::{for_untrusted, for_desktop}`, and `SceneEvaluator::bake_clip_with`.
- **CLI progress (`baozi-cli`):** Extended `--progress` to `inspect`, `validate` (including per-file batch progress), and `diff` on stderr without affecting `--json` stdout.
- **Bevy 0.20 (`baozi-bevy`):** Added per-format Cargo features (`format-*`, `draco`, `parallel`) with feature-scoped extension registration for zero-conflict `GltfPlugin` coexistence, propagated `with_limits` to `DecodeImagesToRaw`'s `DecodeLimits`, added configurable `BaoziPlugin` / `BaoziAssetLoader` builders, and added the queryable `#Report` (`BaoziSceneReport`) asset with structured diagnostics, observed assets, and named animation entries (`animation_by_name`).
- **Python (`baozi3d`) & TypeScript (`@baozi3d/wasm`):** Added `CancellationToken` + GIL-safe `on_progress` and `compression="meshopt"` / `max_output_bytes` / loss flags to `baozi3d`; added `onProgress`, `AbortSignal` on `loadFileList`, `scene.quality()`, `scene.inspectFeatures()`, `compression: "meshopt"`, and loss flags to `@baozi3d/wasm`.
- **Runnable examples:** Added [`crates/baozi/examples/asset_pipeline.rs`](crates/baozi/examples/asset_pipeline.rs), [`crates/baozi/examples/animation_and_skinning.rs`](crates/baozi/examples/animation_and_skinning.rs), [`integrations/baozi-bevy/examples/viewer.rs`](integrations/baozi-bevy/examples/viewer.rs), [`bindings/baozi-python/examples/inspect_and_convert.py`](bindings/baozi-python/examples/inspect_and_convert.py), and [`bindings/baozi-wasm/examples/node_bundle_convert.mjs`](bindings/baozi-wasm/examples/node_bundle_convert.mjs).

## [0.1.0] - 2026-12-03

First canonical release of Baozi (replacing the noncanonical `baozi 0.0.1` crates.io
placeholder). Requires **Rust 1.95** (Edition 2024). All 22 publishable Rust crates enforce
`#![forbid(unsafe_code)]`.

### Scene IR, IO, and Diagnostics

- Added the owned, arena-indexed `Scene` model (`baozi-core`) preserving source precision (`f64`
  and `f32` positions), vertex/corner/face attribute domains, coordinate and unit conventions
  (`SceneSpace` with human-readable `Display`), typed VRM metadata (`Scene::vrm`), canonical
  node paths, feature auditing (`Scene::inspect_features`, `Scene::check_capabilities`), and
  structural validation (`Scene::validate`).
- Added diagnostic convenience helpers on `ImportReport` (`has_warnings`, `has_errors`,
  `warnings`, `errors`) and loss helpers on `ExportReport` (`has_losses`, `is_lossless`).
- Added `AssetIo`, `FsAssetIo`, `MemoryAssetIo`, `ObservingAssetIo`, and bounded `ZipAssetIo`
  (`archive` feature) with `observed_assets` dependency tracking for cache invalidation and
  `ImageLoadPolicy` (`Decode`/`Raw`/`ExternalRefOnly`/`Skip`).
- Added `ImportMode::Lenient` (structured recovery diagnostics with source locations) and
  `ImportMode::Strict`, both enforcing unified `ImportLimits` and cooperative
  `CancellationToken`.
- Added optional `serde`, `mint`, `glam`, `bytemuck`, `tracing`, `fingerprint`, and
  `binary-derive` (`BinaryRead` derive for custom format plugins) features.

### Format Importers (12 Formats)

- **glTF 2.0 / GLB (`baozi-format-gltf`, `baozi-draco`):** Full runtime profile covering 23 of
  28 ratified Khronos extensions, including `KHR_node_visibility`, `KHR_animation_pointer`
  (node transforms, weights, visibility, cameras, lights, materials),
  `KHR_materials_pbrSpecularGlossiness`, `KHR_materials_dispersion`,
  `KHR_materials_diffuse_transmission`, `KHR_materials_variants`, `EXT_mesh_gpu_instancing`,
  `EXT_meshopt_compression`, `EXT_texture_webp`, `KHR_texture_basisu`, `KHR_xmp_json_ld`, and
  opt-in pure-Rust Draco 2.2 triangle mesh decoding (`draco` feature).
- **VRM 0.x and 1.0 (`format-vrm`):** Typed import of `extensions.VRM` and `VRMC_*` avatars,
  MToon 0.x/1.0 materials, humanoid bones, expressions, SpringBone chains/colliders, and node
  constraints.
- **FBX 7.1–7.7 (`baozi-format-fbx`):** Binary and ASCII geometry, pivots, geometric transforms,
  scale inheritance/compensation, modern DCC material profiles, layered animation, weighted
  curves, skinning, blend shapes, custom property capture, and world-space parity verification
  against a pinned `ufbx` oracle.
- **OpenUSD (`baozi-format-usd`):** USDA 1.0, USDC Crate 0.8–0.11, and USDZ with bounded LIVRPS
  composition, seven tessellated implicit primitives, `PointInstancer`, inherited display
  primvars, UsdPreviewSurface and MaterialX networks, UsdSkel, and blend shapes.
- **Motion & Robotics (`baozi-format-bvh`, `baozi-format-robotics`):** Biovision Hierarchy
  (BVH) motion capture with all six intrinsic Euler orders; URDF kinematic links, visual and
  collision geometry, and inertial metadata; MJCF bodies, `<frame>` joints, defaults, includes,
  geoms, lights, and cameras.
- **Interchange & Static Meshes (`baozi-format-collada`, `baozi-format-3mf`, `baozi-format-mesh`):**
  COLLADA 1.4/1.5 (`f64` meshes, instances, skin/morph, animation), 3MF production assemblies
  and corner colors/UVs, Wavefront OBJ/MTL, ASCII/binary PLY (`f64` + custom scalar properties),
  and ASCII/binary STL.

### Post-Processing, Evaluation, and Image Codec

- Added composable `Pipeline` passes (`baozi-postprocess`): coordinate/unit conversion, scene
  normalization (`NormalizeScene` center/ground/unit box), vertex unification
  (`UnifyAndJoinVertices`), welding, triangulation, normal/MikkTSpace tangent generation,
  simplification/LODs, vertex cache/overdraw/fetch optimization, material/graph pruning, and
  deterministic host-owned Rayon parallelism (`parallel` feature).
- Added animation, deformation, and GPU packing engine (`baozi-eval`, `baozi-eval-derive`):
  reusable `ScenePose`, `SceneEvaluator` (including inherited `KHR_node_visibility` and boolean
  tracks), `bake_frame`, `VrmSpringBoneSolver` (Verlet simulation + node constraints),
  per-face reflected winding, meshlet building, surface quality metrics, and `#[derive(VertexLayout)]`.
- Added pure-Rust image decoding and transcoding (`baozi-image-codec`): RGBA8 decode, linear-light
  resizing, PNG, JPEG, lossless WebP, Web routing, and KTX2 UASTC with mipmaps and optional
  Zstandard supercompression.

### Exporters (6 Formats)

- Added `Exporter` (`baozi-export`, `baozi-export-gltf`, `baozi-export-usd`, `baozi-export-3mf`)
  supporting independent `ExportMode::Lenient` (loss diagnostics) and `ExportMode::Strict`
  (loss rejection) across:
  - **GLB / glTF 2.0:** Uncompressed, quantized, and Meshopt geometry; embedded or separate
    buffers/images; `KHR_node_visibility`, `KHR_animation_pointer`,
    `KHR_materials_pbrSpecularGlossiness`, VRM 1.0, and `SparseMorphWeight` to glTF `weights`
    synthesis.
  - **OpenUSD:** USDA 1.0, USDC Crate 0.8, and 64-byte-aligned USDZ with animation, skinning,
    and blend shapes.
  - **3MF, OBJ/MTL, PLY, and STL:** Self-contained or atomic sidecar-safe file and in-memory
    export.

### CLI (`baozi-cli`) and Cross-Platform Distribution

- Delivered the `baozi` CLI with `inspect` (`--tree`, `--features`, `--quality`, `--scene`,
  `--json`, readable `SceneSpace` and bounds sizes), batch multi-file `validate` (`--strict`,
  `--json`), `list-scenes`, `list-deps`, `diff` (`--pose-at`, `--clip`, `--strict`,
  `--tolerance`, `--json`), `convert` (presets `none`/`fast`/`quality`/`max`/`gpu`/`web`,
  `--dry-run`, `--threads`, `-f`/`--overwrite`, `--bake-frame`, `--bake-clip`, `--simplify`,
  texture transcoding, `--json`), and `formats` introspection, with Draco 2.2 decoding and
  host-owned parallel execution enabled by default.
- Added global `--color auto|always|never` (honoring `NO_COLOR`, `CLICOLOR_FORCE`, and TTY
  detection), `-q`/`--quiet`, uniform `--max-*` resource limit flags across commands, and
  deterministic exit codes (`0`, `1`, `2`, `3`, `130`).
- Added `baozi completions <bash|zsh|fish|powershell|elvish>` and `baozi man [--out-dir <DIR>]`,
  bundled generated completions and man pages in reproducible release archives
  (`scripts/package_cli.py`), added `[package.metadata.binstall]` for `cargo-binstall`, and
  added a root [`flake.nix`](flake.nix) for Nix users.

### Bindings, Integrations, and Browser Workbench

- **`@baozi3d/wasm`:** Standalone TypeScript/WASM package with bundler, browser, and Node ESM
  entries, `loadBytes`, multi-file `loadBundle`, browser `loadFileList`, `hasWarnings` /
  `hasErrors` helpers, explicit handle disposal, and owned typed array views.
- **Python `baozi3d`:** Standalone CPython 3.9+ `abi3` extension (renamed from `baozi` to avoid
  PyPI collision), O(1) read-only NumPy views, `scene.space` and GIL-releasing `scene.quality()`,
  GIL release during heavy operations, structured `ExportBytesResult` with `has_losses` /
  `is_lossless` and `ImportReport.has_warnings` / `has_errors`, and PEP 561 type stubs.
- **Bevy adapter (`baozi-bevy`):** Standalone Bevy 0.20 scene/asset loader with headless
  integration tests.
- **Browser Workbench (`web/`):** Pure-Rust WASM worker + Three.js viewport with ZIP/multi-file
  import, animated visibility and material pointer preview, live Meshlets view, Web/KTX2 export
  controls, and complete third-party attribution and license notices.

### CI, Verification, and Community Governance

- Added zero-dependency local CI runner (`tools/ci`, aliased as `cargo ci`), Bevy-style
  two-tier GitHub Actions scheduling (`ci.yml` PR gate, `validation-jobs.yml` Merge Queue /
  `main` / `run-full-ci` gate, and `update-caches.yml` main-only cache warmer with read-only PR
  caches), root [`CONTRIBUTING.md`](CONTRIBUTING.md), and GitHub PR and Issue Form templates.
- Added mandatory Khronos glTF Validator (`2.0.0-dev.3.10`) corpus fidelity gate covering 12
  pinned assets (including BVH, URDF, MJCF, FBX, USD, OBJ, 3MF, glTF), 16 AddressSanitizer
  fuzz targets, headless `wgpu` GPU readback tests, and 22-crate packaged consumer verification.
