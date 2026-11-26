---
status: accepted
date: 2026-11-26
authors:
  - Mingzhen Zhuang
  - Antigravity Architecture Review
decision_type: architecture
supersedes:
  - docs/adr/0001-baozi-assimp-compatible-architecture.md
  - docs/adr/0007-workspace-crate-graph-feature-flags-msrv-and-ci-gates.md
  - docs/adr/0008-math-coordinate-units-and-numeric-policy.md
  - docs/adr/0009-data-ownership-zero-copy-lifetimes-and-memory-layout.md
  - docs/adr/0010-asset-io-virtual-filesystem-uri-archive-and-path-security.md
  - docs/adr/0012-material-texture-image-and-color-space-policy.md
  - docs/adr/0013-post-process-pipeline-semantics-presets-and-mutation-model.md
  - docs/adr/0016-import-options-presets-and-configuration-precedence.md
  - docs/adr/0017-serialization-snapshot-and-cache-boundary.md
  - docs/adr/0018-parser-tooling-and-format-owned-parser-policy.md
  - docs/adr/0019-parser-diagnostic-streaming-and-generated-code-contract.md
  - docs/adr/0021-extension-registry-and-format-descriptor-governance.md
  - docs/adr/0023-material-and-custom-attribute-extension-model.md
  - docs/adr/0026-validation-snapshot-and-fuzz-gates.md
  - docs/adr/0027-gltf-backend-ownership-and-replacement-policy.md
  - docs/adr/0029-format-detection-stable-input-and-failure-contract.md
  - docs/adr/0032-postprocess-remap-and-derived-data-contract.md
  - docs/adr/0033-operation-control-and-observability.md
  - docs/adr/0035-text-decoding-conformance-and-recovery.md
  - docs/adr/0040-camera-and-light-canonical-semantics.md
  - docs/adr/0041-resource-dependency-graph-and-successful-input-manifest.md
  - docs/adr/0044-retained-physical-storage-ownership-and-account-lineage.md
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0046-import-session-lifecycle-and-outcome-ownership.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
  - docs/adr/0048-direct-source-facts-without-derivation-graphs.md
related:
  - docs/plans/2026-11-26-fearless-architecture-reset-plan.md
  - docs/adr/0002-runtime-concurrency-observability.md
  - docs/adr/0004-parser-backend-and-format-coverage-policy.md
  - docs/adr/0005-testing-fuzzing-and-differential-oracle-strategy.md
  - docs/adr/0006-public-api-versioning-and-crate-stability-policy.md
  - docs/adr/0011-format-support-tiers-and-compatibility-charter.md
  - docs/adr/0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md
  - docs/adr/0030-logical-mesh-primitive-and-attribute-domain.md
  - docs/adr/0031-animation-skin-morph-and-deformer-contract.md
  - docs/adr/0034-supported-targets-and-portability.md
  - docs/adr/0039-source-document-scene-selection-and-import-closure.md
---

# ADR 0049: Fearless Pre-Release Architecture Reset and Rust Ecosystem Foundation

## Status & Authority

This ADR is the **single controlling architectural charter** for Baozi's pre-release v2 reset.
Where any earlier ADR conflicts with this document — especially regarding `baozi-operation`,
sealed `ValidatedScene` storage, generation-qualified handles, transactional copy-on-write edits,
in-process allocation/work-unit ledgers, vendored `cap-std` native IO exclusion, binary option
envelopes, hand-rolled JSON parsing, SHA-256 scene snapshots, Rec.709 light normalization,
`LengthRounding::Exact`, or default `preserve_or_fail` rejection of real-world assets —
**this ADR takes precedence unconditionally**.

Because Baozi is unreleased (`0.1.0` pre-release), breaking changes and complete removal of
superseded crates, modules, and compatibility shims are explicitly authorized.

## Context

An exhaustive codebase audit revealed that pre-reset Baozi grew to ~120,000 production lines
(~318,000 total lines across 10 core crates, plus 22,500 lines in `candidates/baozi-native-io`
and vendored `cap-*`) while supporting only 4 formats (with a restricted glTF profile), 4 closed
post-processing operations, and zero out-of-the-box native filesystem loading.

The root cause was designing an in-process Rust 3D asset library as if it were a hostile
multi-tenant capability kernel and transactional provenance database. That choice produced:
- 118 `#[doc(hidden)]` cross-crate backdoors and mutual dev-dependency cycles;
- unpublishable Cargo manifests (`publish = true` depending on `publish = false` crates);
- 33–36 cold `__text` code pages on trivial imports (executing 43% fewer instructions than Assimp
  while running 3.3x slower);
- ~8,900 lines of unpublished userland glue in `tools/consumers/{assets,render-wgpu}`;
- hostile third-party plugin ergonomics that made scaling to FBX, Collada, 3MF, USD, VRM, or BVH
  infeasible.

## Decisions

### 1. Open Owned Scene IR (`baozi-core`)
- `Scene` and all domain entities (`Node`, `Mesh`, `Primitive`, `MeshInstance`, `Material`,
  `Image`, `Sampler`, `Texture`, `Skin`, `Camera`, `Light`, `AnimationClip`, `MetadataMap`) are
  **plain, publicly inspectable, publicly mutable owned Rust structs**.
- Callers may inspect fields directly, mutate scenes, construct procedural scenes, and zero-copy
  move buffers (`std::mem::take`) directly into GPU upload pipelines.
- Structural integrity is enforced by `Scene::validate(&self) -> Result<(), ValidationError>`,
  invoked automatically at the end of every import. A lightweight `Validated<T>` newtype
  (`Deref<Target = T>`, `into_inner(self) -> T`) may optionally carry a type-level proof without
  sealing the data.
- Handles are compact `#[repr(transparent)] pub struct *Id(pub u32);` types with real `Debug`
  output (e.g. `NodeId(3)`). `SceneGenerationId`, generation-qualified handles, `semantic/`
  cursor layers, `production/input/*` authoring DTOs, `api/read/*` `*Ref` wrappers, `OrderedMap`,
  `SceneRelations`, and SHA-256 `SceneSnapshot` (along with the default `sha2` dependency) are
  removed.
- Preserve Baozi's core 3D domain advantages over Assimp: `#![forbid(unsafe_code)]`, typed arena
  indices, `LogicalMesh -> Primitive -> MeshInstance`, flat contiguous `indices` +
  `polygon_face_sizes`, typed `Image`/`Sampler`/`Texture`/`TextureBinding` with
  `ColorInterpretation` and channel swizzles, vertex-major skin influences, `AuthoredTransform`
  (`Trs` vs `Matrix`), and explicit `SceneSpace`.

### 2. Core Data Fidelity Fixes & Extensions
- **Math**: `#[repr(C)]` `Vec2`, `Vec3`, `Vec4`, `Quat`, `Mat4`, `Color`, `Aabb` with complete
  `From`/`Into` array conversions and feature-gated `bytemuck`, complete `mint` (all 5 types),
  `glam`, and `serde`.
- **Precision**: Primary geometry/material/camera/light channels are strongly typed `f32`.
  Animation timestamps and `unit_scale_to_meters` use `f64`. `Primitive::positions` supports
  `Positions::F32(Vec<[f32; 3]>) | Positions::F64(Vec<[f64; 3]>)` (and `CustomAttribute` supports
  `F32`/`F64`/`I32`/`U32`) so PLY/CAD/GIS positional precision is preserved without duplicating
  normal/tangent/UV/color/material code paths. Sparse storage is retained **only** on `MorphDelta`.
- **Attribute Domains**: Retain `AttributeDomain::{Vertex, Corner, Face}` for lossless import of
  OBJ/PLY/FBX/USD seams and face attributes; pair with a first-class `UnifyAndJoinVertices`
  post-processing pass for GPU-ready indexed meshes.
- **Lights**: Store linear RGB `color: [f32; 3]` and scalar `intensity: f32` directly. **Remove
  Rec.709 luminance normalization** that mutates source RGB colors. Add `Ambient` and `Area` light
  kinds and optional legacy attenuation.
- **Entity Completeness**: Add `name: Option<String>` uniformly to `Camera`, `Light`, `Image`,
  `Sampler`, and `Texture`; store `mesh_instances: Vec<MeshInstanceId>` on `Node`; support
  `ImageData::{Encoded, Pixels, ExternalUri}`; add `ior`, `specular`, `volume`, `anisotropy`,
  `iridescence`, `toon`, UV `pivot`, and multi-texture `TextureBlendOp` on `Material`; support
  recursive `MetadataValue::{Array, Map}` with arbitrary string keys.

### 3. Delete `baozi-operation`; Use Structural Limits + `try_reserve` + Coarse Cancellation
- The `baozi-operation` crate and `triomphe` dependency are **deleted**.
- Replace per-allocation/per-action work ledgers, `CapacityPlan`, `MeteredVec`, `RetainedStorage`,
  and `SharedOutputStorage` with:
  1. A concise `ImportLimits` struct (~10 intuitive structural ceilings: `max_file_bytes`,
     `max_total_bytes`, `max_files`, `max_vertices`, `max_indices`, `max_meshes`, `max_nodes`,
     `max_depth`, `max_diagnostics`, `max_image_bytes`);
  2. Checked arithmetic (`checked_mul`) + `Vec::try_reserve` on all untrusted header counts;
  3. A lightweight `CancellationToken(Arc<AtomicBool>)` + optional `ProgressCallback` polled at
     coarse outer boundaries (per resource / per mesh / per ~64 KiB chunk, never per scalar or
     per sort comparison).

### 4. Portable `Read + Seek` Asset IO & First-Party `FsAssetIo`
- `candidates/baozi-native-io` (including its 18,872-line vendored `cap-std`/`cap-primitives`/
  `cap-fs-ext` fork, unused `repository/` tree capture, and 3-triple `compile_error!`) is
  **deleted**.
- `baozi-io` is merged into `baozi-import`.
- `AssetIo::open` returns `AssetHandle::{Bytes(Arc<[u8]>), Stream(Box<dyn AssetStream>)}` where
  `AssetStream: Read + Seek + Send`, unlocking cheap 4 KiB magic-byte probing, streaming binary
  formats, and random-access ZIP/3MF/USDZ containers.
- Provide `FsAssetIo` directly under a default-enabled `fs` feature on non-WASM targets
  (`#[cfg(not(target_family = "wasm"))]`), using `std::fs::File` with lexical root confinement
  (`ExternalRefPolicy::{SameRoot, Deny, Unrestricted}`) so `baozi::load_file("model.gltf")?` works
  out of the box on every Rust platform.
- Preserve `std::io::Error` inside `IoError`. Relax `AssetPath` to normalize `//` and `./`, permit
  `~`, and allow custom resolvers to receive URI references.

### 5. Ecosystem-Friendly `FormatImporter` Trait & Pragmatic Import Modes
- `FormatImporter` is a simple 3-method trait (`info()`, `can_read(header, hint)`, `import(ctx)`).
- Format options use a typed `TypeId` extension map (`ctx.option::<MyOptions>()`), eliminating the
  1,180-line binary `FormatOptionEnvelope` compiler and 6-layer `ImportPlan` request ceremony.
- Importers use standard Rust (`Vec`, `HashMap`, `serde_json`, `quick-xml`, `zip`, `thiserror`)
  and populate `Scene` directly.
- Separate **security safety** (always strict: bounds, checked arithmetic, cycle/depth limits,
  root confinement, finite coordinates, zero panic/UB) from **format dialect tolerance**:
  - Default `ImportMode::Lenient`: tolerate common real-world exporter quirks (unknown optional
    glTF extensions with raw JSON preservation, float `min`/`max` rounding tolerance, quantized
    skin weight normalization, multi-scene default index `0`, missing optional `.mtl`, extra PLY
    `camera`/`edge` elements, ASCII STL `endsolid` tail quirks) while emitting structured
    `Diagnostic` warnings.
  - Opt-in `ImportMode::Strict`: fail on spec deviations and unrecognized extensions/elements.

### 6. Composable, Extensible `baozi-postprocess` Pipeline
- Replace closed transactional free functions with an in-place `&mut Scene` pipeline:
  - `pub trait PostProcessPass: Send + Sync` (open to user-defined passes);
  - `Pipeline` builder + declarative `PostProcessFlags` (automatically executed in canonical
    dependency order) + presets (`realtime_fast`, `realtime_quality`, `max_quality`, engine space
    presets `wgpu`, `directx`, `unity`, `unreal`);
  - Direct integration with `Importer` (`Importer::default().with_postprocess(...)`).
- Move all space conversion out of `baozi-core` into `baozi-postprocess`, make standard float
  rounding the default (deleting `LengthRounding::Exact` and 640-bit `ExactF32Area`), and add
  `FlipUVs`.
- Ship 12 production passes: `Triangulate` ($O(1)$ quad fast path + Newell + GeoRust `earcut`),
  `RemoveDegenerates`, `SanitizeInvalidData`, `GenerateNormals` (flat + spatial crease-angle
  smooth + smoothing groups), `GenerateTangents` (**MikkTSpace**, replacing non-standard Triangle
  UV Derivative v1), `UnifyAndJoinVertices`, `ConvertSpace`, `LimitBoneWeights`,
  `PreTransformVertices`, `GenerateBounds`, `SplitLargeMeshes`, and `OptimizeVertexCache`.

### 7. Clean 4-Core-Crate Workspace Graph & Curated Dependency Policy
- Workspace production crates:
  1. `baozi-core` (pure Scene IR; `thiserror`, opt `mint`/`glam`/`bytemuck`/`serde`; no `sha2`)
  2. `baozi-import` (IO + `FormatImporter` + registry + shared parser utils + limits/diagnostics)
  3. `baozi-postprocess` (depends only on `baozi-core` public API + `earcut` + `mikktspace` + `bitflags`)
  4. `baozi-format-gltf` (heavy format crate using `serde` + `serde_json` w/ `raw_value` + `base64` + `bytemuck`)
  5. `baozi` (public facade with organized submodules `scene`/`io`/`import`/`postprocess`/`formats`,
     inlined feature-gated lightweight formats `stl`/`obj`/`ply`, boxed `Error` eliminating
     `clippy::result_large_err`, default features enabling `fs`, all 4 built-in formats, and
     `postprocess`)
- **Zero `#[doc(hidden)]` workspace backdoors. Zero circular dev-dependencies. 100% of workspace
  library crates publishable (`cargo package --locked`).**
- **Curated pure-Rust, WASM-safe, MIT/Apache-2.0 crates are encouraged** behind private format and
  postprocess boundaries (`serde_json`, `earcut`, `mikktspace`, `memchr`, `bytemuck`, `bitflags`,
  `encoding_rs`, and for future formats `quick-xml`, `zip`, `flate2`/`miniz_oxide`, `meshopt`).
- Lower MSRV from `1.95` to Edition 2024 baseline (`1.85`–`1.88`). Never use exact `=` version
  pins in library manifests.
- Delete `baozi-xtask` (move runtime crate bans into `deny.toml`), `baozi-test-support`,
  `scripts/check_packages.py`, and `tools/consumers/scene`. Retain and update `fuzz/`,
  `tools/consumers/gltf-conformance`, `tools/consumers/render-wgpu`, and `tools/consumers/assets`
  + `tools/consumers/assimp` benchmarks.

### 8. Future Ecosystem Boundary (`baozi-eval`)
- Core crates remain focused on asset ingestion and geometry post-processing.
- Runtime animation/skinning/morph evaluation (outputting GPU-ready joint matrices and morph
  weights) is deferred to an optional companion crate `baozi-eval` after the v2 core reset is
  complete, reusing verified evaluation logic from `tools/consumers/assets`.
