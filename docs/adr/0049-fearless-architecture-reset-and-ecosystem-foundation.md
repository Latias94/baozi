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

This charter defines the architecture for Baozi's first canonical release. Its decisions govern
scene storage, resource admission, asset IO, import and post-processing, and the workspace graph.
The index records the decisions it supersedes and identifies the narrower contracts that remain
Accepted.
[Decision ownership](README.md#decision-ownership) · [Public stability policy](0006-public-api-versioning-and-crate-stability-policy.md)

## Context

Before this decision, Baozi grew to about 120,000 production lines and 318,000 total lines across
10 core crates. The native IO candidate and vendored dependencies accounted for another 22,500
lines. That implementation covered four formats, four closed post-processing operations, and
required an external adapter for native file loading.

The earlier design treated a single-process asset library as a capability kernel and provenance
database. Generation-qualified handles, sealed scene storage, transactional edits, compiled import
requests, allocation and work-unit ledgers, and whole-scene digests imposed costs throughout the
crate graph. The audit found 118 documentation-hidden cross-crate interfaces, mutually dependent
dev targets, and unpublished dependencies in otherwise publishable packages. The reference
consumers carried about 8,900 lines of integration glue. A historical comparison found 33–36
cold code pages on trivial imports and roughly 3.3× the elapsed time of Assimp despite 43% fewer
instructions in that measurement.
[Comparison protocol and measurements](../testing/assimp-comparison.md)

## Decisions

### 1. Open Owned Scene IR (`baozi-core`)

- `Scene` and its domain entities are owned Rust records. Callers can inspect and edit public
  fields, assemble procedural scenes, and move buffers into application storage. Scene-local
  typed `u32` IDs identify arena entries.
- `Scene::validate` checks structure, references, and domain invariants. Every successful import
  passes final validation. `Scene::into_validated` offers a `Validated<Scene>` proof for callers
  that need one. Callers can recover the owned scene and validate again after edits.
- Logical meshes own primitives and morph definitions. Mesh instances place those meshes on nodes.
  The IR uses contiguous index streams and polygon face sizes, typed image and material bindings,
  vertex-major skin influences, authored TRS or matrix transforms, and explicit `SceneSpace`.
- Serde is optional. Tests inspect scene semantics through public data. Application serialization
  and separately defined geometry fingerprints carry their own contracts.
[Scene IR](../model/scene-ir.md) · [Mesh semantics](0030-logical-mesh-primitive-and-attribute-domain.md) · [Deformer semantics](0031-animation-skin-morph-and-deformer-contract.md)

### 2. Core Data Fidelity

- Math types use explicit layouts. Feature-gated `bytemuck`, `mint`, `glam`, and Serde integrations
  keep the canonical model usable across applications.
- Geometry positions support `Positions::F32` and `Positions::F64`. Geometry directions and
  material, camera, and light factors use `f32`. Animation timestamps and the scale to meters use
  `f64`. Custom attribute payloads support `F32`, `F64`, `I32`, and `U32`. Morph deltas can be dense
  or sparse.
- Vertex, corner, and face domains preserve seams and authored per-face values. Use
  `UnifyAndJoinVertices` when the consumer needs vertex-domain indexed data.
- Lights retain linear RGB and scalar intensity separately. The model covers directional, point,
  spot, ambient, and area lights and can retain authored attenuation.
- Encoded and decoded image bytes share storage through `SharedBytes`. Unopened images can retain
  an external URI. Texture bindings preserve color interpretation, swizzles, transforms, and
  supported blending. `MetadataMap` holds source and application data, including nested arrays
  and maps. Format provenance has dedicated fields where the format needs to retain source indices.
[Coordinate and render conventions](../model/coordinate-and-render-conventions.md) · [Core types](../../crates/baozi-core/src/lib.rs)

### 3. Import Limits and Cooperative Control

- Each operation owns its diagnostics and control state and uses the shared `CancellationToken`
  and optional progress callbacks. Poll at bounded resource or work boundaries, such as a resource,
  a primitive, or a back-to-back read chunk.
- `ImportLimits` bounds admitted files, bytes, scene geometry and depth, image payloads, selected
  custom properties, and diagnostics. A shared byte budget charges admitted resources and selected
  decode, archive, and scratch work. Untrusted counts require checked arithmetic and fallible
  reservation before growth.
- Applications own admission of concurrent operations and any optional parallel execution capacity.
  Application-level memory and time limits account for retained scenes and blocked backend calls.
[Import threat model](../security/parser-threat-model.md) · [Host concurrency](0002-runtime-concurrency-observability.md)

### 4. Portable Asset IO (`baozi-import`)

- `AssetIo::open` returns `AssetHandle::Bytes(SharedBytes)` or
  `AssetHandle::Stream(Box<dyn AssetStream>)`. Streams implement `Read + Seek + Send` so adapters
  can probe bounded prefixes, read ranges, or access supported package directories.
- Native targets can enable `fs` for `FsAssetIo` and `baozi::load_file`. The filesystem backend
  defaults to `ExternalRefPolicy::SameRoot` and checks lexical paths and canonical targets.
  Applications with mutable or hostile directory trees can supply a backend that enforces
  confinement at open time. WASM callers provide bytes or an application backend.
- `AssetPath` normalizes local path components, and custom resolvers can handle URI references.
  Authorization belongs to the backend. `IoError` can preserve a `std::io::Error` cause.
[Asset IO boundaries](../security/parser-threat-model.md#authorization-and-shared-readers) · [Target qualification](0034-supported-targets-and-portability.md)

### 5. Format Importers and Import Modes

- A `FormatImporter` declares `FormatInfo`, ranks a bounded `ProbeInput`, and builds a `Scene`
  through `ImportContext`. Optional discovery hooks list source scenes and dependencies. Format
  options are typed and exposed through `ctx.option::<T>()`.
- Each importer owns its parser and maps backend data to Baozi-owned types. The host validates the
  resulting scene and reports bounded diagnostics and asset observations. A top-score probe tie
  produces an ambiguity error.
- Composite importers can delegate to registered readers through `ImportContext::import_nested`.
  Child imports use the same asset backend and share the parent's file and byte budgets.
- The default `Lenient` mode recovers from selected format deviations with diagnostics. `Strict`
  rejects those recoveries. Both enforce bounds, resource authorization, and scene invariants.
[Parser backend policy](0004-parser-backend-and-format-coverage-policy.md) · [Format onboarding](../contributing/format-onboarding.md)

### 6. Composable Post-Processing (`baozi-postprocess`)

- `Pipeline` composes built-in flags, presets, and custom `PostProcessPass` implementations. It
  runs passes in dependency order and can be attached to the facade importer.
- Passes edit `&mut Scene` in place. A failure may leave completed or partial edits. Passes that
  change topology or references must keep affected geometry domains and scene references consistent
  at the pipeline boundary.
- Space conversion, UV reparameterization, triangulation, bounds, normals, MikkTSpace tangents,
  welding, skin influence limiting, mesh splitting, simplification, and draw-order optimization
  are explicit processing operations. The consumer chooses the required target space and layout.
[Post-processing guide](../../crates/baozi-postprocess/README.md)

### 7. Workspace and Dependencies

| Role | Publishable packages |
| --- | --- |
| Scene model | `baozi-core` |
| Runtime evaluation and layout derive | `baozi-eval`, `baozi-eval-derive` |
| Import contracts and binary derive | `baozi-import`, `baozi-binary-derive` |
| Geometry processing | `baozi-postprocess` |
| Format readers | `baozi-format-mesh`, `baozi-format-gltf`, `baozi-format-3mf`, `baozi-format-fbx`, `baozi-format-collada`, `baozi-format-usd`, `baozi-format-bvh`, `baozi-format-robotics` |
| Optional codecs | `baozi-draco`, `baozi-image-codec` |
| Export engine and classic writers | `baozi-export` |
| Format writers | `baozi-export-gltf`, `baozi-export-usd`, `baozi-export-3mf` |
| Entry points | `baozi`, `baozi-cli` |

The 22 packages use one lockstep version, Rust 1.95, and Edition 2024. The facade defaults to all
built-in import profiles, post-processing, and native `fs` where available. Features select
capabilities. `baozi-format-mesh` provides standalone STL, OBJ, and PLY readers. Prefer private,
pure-Rust backend dependencies and check portability, MSRV, licenses, and safety at admission.
Publishable crates
forbid unsafe code and use semver requirements for internal dependencies without exact pins.
Consumers, fuzz targets, and the standalone Bevy integration remain outside the release unit.
[Workspace manifest](../../Cargo.toml) · [Release policy](../contributing/release-policy.md)

### 8. Evaluation and Export

`baozi-eval` evaluates authored poses, morph weights, and skinning and packs geometry for renderer
layouts. `Scene::vrm` stores the typed avatar, spring chains, and node constraints with scene
arena IDs. `baozi-export` validates scenes and applies a format-specific loss policy. The facade
registers the export plugins selected by its Cargo features. Renderers own playback, scheduling,
and graphics APIs.
[Evaluation guide](../model/reading-animation.md) · [Export guide](../../crates/baozi-export/README.md)
