# Changelog

All notable changes to Baozi are documented in this file.

The format follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/), and the 24
publishable Rust crates share one lockstep version adhering to
[Semantic Versioning](https://semver.org/) within each `0.x` minor line (see
[Release policy](docs/contributing/release-policy.md)).

## [Unreleased]

## [0.4.0] - 2026-12-26

Lockstep `0.4.0` breaking minor release across the 24 workspace crates, `baozi-bevy`, `baozi3d`,
and `@baozi3d/wasm`, featuring strict VRM 1.0 profile enforcement, mesh-split origin provenance,
VRM 0.x diagnostic stratification, workspace crash-recovery hardening, and cross-crate technical
debt cleanup.

### Breaking Changes

- **Strict VRM 1.0 avatar profile enforcement (`baozi-core`, `baozi-format-gltf`, `baozi-export-gltf`, `baozi-postprocess`):**
  - `ImportMode::Strict` and `ExportMode::Strict` now enforce the full `VRMC_vrm-1.0` avatar
    profile via shared `VrmAvatar::v1_profile_issues()` validation: required `meta.name`
    (non-empty), `meta.authors` (non-empty list of non-empty strings), canonical
    `meta.licenseUrl` (`https://vrm.dev/licenses/1.0/`), valid VRM 1.0 license enums
    (`avatarPermission`, `commercialUsage`, `creditNotation`, `modification`), and all 15
    `VrmHumanoid::REQUIRED_V1_BONES`.
  - `Scene::validate()` continues to allow partial VRM IR so `ImportMode::Lenient` retains
    incomplete/non-conforming profiles verbatim with structured `vrm.avatar_profile`,
    `vrm.avatar_meta`, and `vrm.avatar_humanoid` warnings, and `ExportMode::Lenient` detaches
    incomplete profiles into `extras.baoziVrmMetadata` with `gltf.vrm_avatar` diagnostics instead
    of emitting invalid `VRMC_vrm` extensions. Callers testing synthetic partial VRM 1.0 assets
    under Strict modes must migrate to `Lenient` or populate all 15 required bones and metadata.
- **Typed joint mimic offset units (`baozi-model`):**
  - `JointMimicDef` now tracks its authored offset unit (`offset`, `offset_deg`, or `offset_m`)
    privately to reject duplicate unit keys and unit/joint-kind mismatches (such as `offset_deg`
    on prismatic joints or `offset_m` on angular joints). External callers constructing
    `JointMimicDef` directly must migrate from struct literals to `JointMimicDef::new(joint)`
    followed by setting `.multiplier` and `.offset`.
  - Direct `serde` serialization of `JointMimicDef` now preserves nonzero `offset_deg` /
    `offset_m` keys across round-trips, while canonical recipe JSON continues to emit normalized
    `offset` after validation.
- **MToon default alignment (`baozi-core`, `baozi-format-gltf`, `baozi-export-gltf`):**
  - Changed `ToonFactors::default().rim_fresnel_power` from `1.0` to `5.0` and split
    `TextureBinding::new` default swizzles for `TextureRole::OutlineWidth` (`Swizzle::GREEN`)
    and `TextureRole::UvAnimationMask` (`Swizzle::BLUE`) to match `VRMC_materials_mtoon`,
    allowing default-constructed MToon materials to export losslessly to glTF/VRM.
- **Dedicated 3MF missing-UV diagnostic code (`baozi-export-3mf`, `baozi-cli`):**
  - Split missing bound base-color UV channel warnings out of `3mf.uv_channels` into
    `3mf.missing_uv_channel` so `baozi lint --for-export 3mf` classifies missing UVs as
    unexpected loss structurally without matching diagnostic prose.
- **Symmetric `RenderMode` serde (`baozi-session`):**
  - Marked `RenderMode::ShadedWith` as `#[serde(skip)]` so `RenderMode` no longer serializes a
    wire form it cannot deserialize directly (`RenderSpec` and `RenderQuery` continue to emit
    canonical `mode: "shaded"` with `shading`).

### Added

- **Shared VRM 1.0 profile validator (`baozi-core`):**
  - Added `VrmV1ProfileIssue`, `VrmMeta::{LICENSE_URL_V1, AVATAR_PERMISSIONS_V1, COMMERCIAL_USAGES_V1, CREDIT_NOTATIONS_V1, MODIFICATIONS_V1, v1_profile_issues}`,
    `VrmExpressions::{STANDARD_V1_PRESETS, disambiguate_v1_custom_name}`,
    `VrmHumanoid::v1_profile_issues`, and `VrmAvatar::{v1_profile_issues, is_complete_v1_profile}`
    as a single source of truth shared across glTF/VRM import, glTF/VRM export, and `NormalizeVrm`.
- **Post-process mesh split and origin provenance (`baozi-postprocess`, `baozi`):**
  - Added `ArenaEdit::MeshOrigins`, `ArenaRemap::mesh_origin`,
    `ArenaRemap::mesh_origin_source_index`, `ArenaRemap::meshes_from`, and
    `ImportReport::mesh_origin_source_index` to preserve bidirectional old-to-new mesh split
    lineage and pre-conditioning glTF `source_index` provenance across `ReorderSkinPalette`,
    `PreTransformVertices`, `NormalizeScene`, `SplitByBoneCount`, `ProjectMultiviewPass`,
    `OptimizeMeshes`, and `BatchMaterials` without relaxing `LogicalMesh::source_index`'s 1-to-1
    contract.
  - Added `ReorderSkinPalette::run_with_report`, `ReorderSkinPaletteReport`, and
    `ReorderSkinMeshSplit` for standalone callers needing direct old-to-new split mappings.
- **Session workspace crash recovery & verified artifact snapshots (`baozi-session`):**
  - Added write-ahead `PublishJournal` crash recovery for multi-module + `HEAD` publication
    (including staged temp-file cleanup and interrupted hard-link fallback copy recovery), RAII
    `BackupGuard` retention on rollback failure, and immutable verified `ArtifactReader` handles.
- **Bounded XML probing & structured module errors (`baozi-import`, `baozi-model`):**
  - Added `baozi_import::util::xml::{probe_root_element, probe_unprefixed_root_name, try_normalize_xml10_line_endings}`
    and `ModuleResolver::load_bounded_error` to preserve `BudgetExceeded`, `Cancelled`, and
    `DeadlineExceeded` across bounded BZI module loads.
- **Python binding parity (`baozi3d`):**
  - Added `Primitive.tangents()`, `Primitive.tangent_domain`, and `PipelineOptions.target_space`
    with matching PEP 561 `.pyi` type stubs.

### Changed

- **VRM 0.x diagnostic severity stratification (`baozi-format-gltf`):**
  - Stratified VRM 0.x import diagnostics across `Severity::Info` (`"gltf-vrm0.exporter-quirk"`
    for known lossless legacy spelling aliases such as `stiffness` and `*UsageName`),
    `Severity::Warning` (recoverable clamped finite parameters, unknown legacy enum strings, and
    trailing `materialProperties` rows), and `Severity::Error` (real data corruption in `Lenient`
    mode such as out-of-range indices, non-finite floats, and malformed `materialProperties` JSON
    entries), enabling hosts to distinguish benign legacy exporter quirks from corrupted assets
    via `ImportReport::has_errors()` / `has_warnings()` without parsing diagnostic text.
- **Workspace & dependency hygiene (`Cargo.toml`, `baozi-session`, `baozi-format-collada`, `baozi-bevy`):**
  - Hoisted shared workspace dependencies into the root manifest, replaced hand-rolled Base64 in
    `baozi-session` with the workspace `base64` crate, removed unused `quick-xml` from
    `baozi-format-collada`, aligned `baozi-bevy` `rust-version = "1.97"`, and made `baozi`
    integration tests packaging self-contained without cross-crate `#[path = "../../..."]` escapes.

### Fixed

- **Session, CLI & export safety (`baozi-session`, `baozi-cli`, `baozi-export`):**
  - Protected unsynced valid disk edits against silent overwrite during `Undo`, `Redo`, and
    `Rollback` (including after non-workspace commits and when sibling modules are missing or
    corrupt), while preserving broken-source recovery.
  - Checked idempotent replay and full disk-recipe binding intent before running side-effecting
    `refresh_disk_recipe` calls.
  - Hardened Windows directory identity and reparse-point verification using `same-file` and
    pinned directory handles; added exclusive copy fallback when hard links are unsupported;
    keyed in-process export publish locks by directory identity (`(dev, ino)` on Unix) with
    cancellable waits; decoupled asset snapshot I/O and SHA-256 from global cache locks with
    empty-entry cleanup on failure.
  - Unified render style normalization (`RenderQuery`), reserved MCP batch response budgets with
    accurate post-strip `inline_images` counts, and added a configurable cooperative EOF drain
    deadline (`--drain-timeout-ms`).
- **Model, post-process, eval & format hardening (`baozi-model`, `baozi-postprocess`, `baozi-eval`, `baozi-import`, `baozi-format-*`):**
  - Boxed recursive template `ResolveError` and outlined joint-settings validation to avoid debug
    stack overflow on deeply nested (252-level) selectors; fixed signed `LoopIterValue` display;
    replaced error-prose substring matching in `recipe/text/check.rs` with structured error codes;
    wired `resolve_bounded` across CLI and disk-session BZI module resolvers.
  - Charged reflected `TriangleStrip`/`TriangleFan` expanded output corners and deferred
    `NormalizeScene` instance-metadata cloning against `max_indices` / `max_memory_bytes`;
    eliminated O(N²) visibility, collision-leaf, and NaN marker-dedup paths; accounted visibility
    cache memory with zero-allocation fallback under tight contact-audit budgets.
  - Enforced `max_files` and metadata budgeting on 3MF `<Override>` entries, moved `ZipAssetIo`
    Deflate decompression outside the entry cache lock with cancellable `wait_timeout`, and gated
    `vrm`-only integer helpers in `baozi-format-gltf` for zero default-feature compiler warnings.
- **Python, WASM & web demo safety (`baozi3d`, `@baozi3d/wasm`, `web/demo/wasm`):**
  - Replaced eager input materialization in Python bindings with lazy bounded sequence/mapping
    extraction, per-item deep byte accounting for contact mating exemptions, off-lock
    `PyOnceLock` initialization, and periodic `SIGINT` signal checks (including default
    `on_progress=None` native operations).
  - Bounded cumulative `paths` UTF-8 bytes in `@baozi3d/wasm` (TypeScript and Rust) and validated
    `f64` meshlet arguments in `web/demo/wasm`.

## [0.3.1] - 2026-12-25

Lockstep `0.3.1` specification-conformance and SpringBone solver patch release across the 24
workspace crates, `baozi-bevy`, `baozi3d`, and `@baozi3d/wasm`.

### Fixed

- **VRM 1.0 & `VRMC_springBone_extended_collider` specification conformance (`baozi-core`, `baozi-format-gltf`, `baozi-export-gltf`):**
  - Fixed `VRMC_springBone_extended_collider` plane collider default normal to match the VRM 1.0
    specification (`[0.0, 0.0, 1.0]` / `+Z` instead of `[0.0, 1.0, 0.0]` / `+Y`) across
    `VrmPlane::default()`, glTF/VRM import, and glTF/VRM export omission checks.
  - Accepted legal `VRMC_springBone_extended_collider` payloads omitting optional `shape`
    (inheriting the core collider shape and round-tripping without synthesizing a dummy fallback),
    validated core `VRMC_springBone` collider `shape` in `Strict` mode, and enforced unit-length
    `plane.normal` (rejecting in `Strict`, normalizing with diagnostics in `Lenient` and on export).
  - Enforced object-only JSON decoding for VRM structs (rejecting arrays impersonating objects),
    exact `f64`-before-`f32` range checks on VRM weights, `lookAt.inputMaxValue`, and MToon 1.0
    RGB `[0, 1]` factors, `minItems: 1` on explicit empty VRM arrays, non-reserved
    `expressions.custom` names, mesh-bearing `firstPerson.meshAnnotations` nodes, unique glTF
    `extensionsUsed`/`extensionsRequired` entries in `Strict` mode, and V1 license enum guards on
    `VRMC_vrm` export.
- **VRM 0.x import & `NormalizeVrm` (`baozi-format-gltf`, `baozi-export-gltf`, `baozi-postprocess`):**
  - Prevented signed `i32` subtraction overflow on extreme VRM 0.x `renderQueue` values (such as
    `i32::MIN`), accepted glTF-equivalent JSON integer forms (`3000.0` / `3e3`), preserved
    `VRM/UnlitTransparentZWrite` depth-write semantics with an explicit export loss warning for
    `KHR_materials_unlit`, and validated VRM 0.x license enums in `Strict` mode.
  - Made `NormalizeVrm::with_materialize_v0_spring_tails(false)` fail cleanly before mutating
    scenes that contain legacy VRM 0.x SpringBone chains instead of leaving a self-contradictory
    V1/0.x scene.
- **Animation export & SpringBone evaluation (`baozi-export-gltf`, `baozi-eval`):**
  - Quantized sparse Bézier morph timestamps to `f32` before lowering to `CubicSpline` so exported
    Hermite tangents match the written glTF interval durations.
  - Fixed `VrmSpringBoneSolver` inside-capsule feasible segment-interval solving, collinear external
    sphere/capsule bone-sphere intersection, intra-chain ancestor collider transform refreshes,
    non-uniform parent-scale plane solving with post-writeback history consistency, and
    reflection/unit-scale equivariant degenerate collision tangents.

## [0.3.0] - 2026-12-25

Lockstep `0.3.0` animation, skeleton, and VRM conditioning release ([ADR 0054](docs/adr/0054-animation-skeleton-and-vrm-conditioning.md)),
preserving `GltfOptions::khronos_validator()` and glTF ordinal lookup APIs while keeping Baozi
decoupled from downstream animation runtimes.

### Added

- **Structured animation timeline markers (`baozi-core`, `baozi-format-gltf`, `baozi-export-gltf`, `baozi-cli`):**
  - Added `AnimationMarker` (`name`, `time`, optional `duration`, `metadata`) and
    `AnimationClip::markers` with central validation in `Scene::validate`, preservation across
    `Scene::extract_*`, and structural comparison in `baozi diff`.
  - Round-tripped `AnimationClip::markers` through glTF/GLB `extras.baozi` v1 (`{"v": 1, "markers": [...]}`)
    while also importing community `extras.markers` arrays when `extras.baozi` is absent.
- **Full strongly-typed MToon parameters (`baozi-core`, `baozi-format-gltf`, `baozi-export-gltf`, `baozi-postprocess`):**
  - Added `ToonOutlineWidthMode` (`None`, `WorldCoordinates`, `ScreenCoordinates`) and typed fields
    on `ToonFactors` (`gi_equalization`, `rim_lighting_mix`, `outline_width_mode`,
    `outline_lighting_mix`, `transparent_with_z_write`, `render_queue_offset`,
    `uv_animation_scroll_x`, `uv_animation_scroll_y`, `uv_animation_rotation`, plus
    `ToonFactors::animates_uvs()`), eliminating string-key probing of `VRMC_materials_mtoon`
    metadata across importers, exporters, UV transform baking, and material deduplication.
- **Canonical VRM 0.x -> 1.0 normalization (`baozi-postprocess`, `baozi`, `baozi-cli`):**
  - Added `NormalizeVrm` (`PostProcessFlags::NORMALIZE_VRM`, `baozi convert --normalize-vrm`) to
    rotate VRM 0.x assets 180° around the up axis to match VRM 1.0 facing, materialize explicit
    7 cm leaf tail nodes on VRM 0.x SpringBone chains, reconcile VRM 1.0 invariants, and enable
    clean VRM 1.0 glTF/GLB export without version-loss warnings.
- **Universal animation and skeleton conditioning passes (`baozi-core`, `baozi-postprocess`, `baozi-export`, `baozi`, `baozi-cli`):**
  - Added `PassStage::Animation` and built-in passes `SanitizeAnimations`
    (`PostProcessFlags::SANITIZE_ANIMATIONS`, `--sanitize-animations`), `BakeEulerRotations`
    (`PostProcessFlags::BAKE_EULER_ROTATIONS`, `--bake-euler`), `SplitAnimationClips`
    (`--split-clip [SOURCE:]NAME=START..END`, `--keep-split-sources`), and `ReorderSkinPalette`
    (`PostProcessFlags::REORDER_SKIN_PALETTE`, `--reorder-skin`, with
    `IntermediateJointPolicy::{Preserve, PromoteToJoints}` and automatic shared-`LogicalMesh`
    cloning when skinned instances diverge).
  - Extracted shared full-interpolation (`Step`, `Linear`, `CubicSpline`, `Bezier`) Euler-to-quaternion
    lowering (`baozi_core::lower_euler_rotation_channel`), enabling `baozi-export-gltf` and
    `baozi-export-usd` to export cubic and Bézier Euler curves without silent loss.
- **VRM 1.0 extended colliders (`VRMC_springBone_extended_collider`) (`baozi-core`, `baozi-format-gltf`, `baozi-export-gltf`, `baozi-postprocess`, `baozi-eval`):**
  - Added `VrmPlane`, `inside: bool` on `VrmSphere` / `VrmCapsule`, `VrmColliderShape::plane`,
    `VrmCollider::extended_fallback`, `VrmCollider::extended_metadata`, and
    `VrmCollider::uses_extended_collider()`.
  - Added full strict/lenient glTF import (including `extensionsRequired` host and scene-selection
    enforcement), lossless glTF/GLB export round-trip preserving authored core fallbacks and
    separate extension/shape metadata layers, `ConvertSpace` transformation of active and fallback
    collider geometry, and `baozi-eval::VrmSpringBoneSolver` bone-sphere intersection solving with
    conservative Gershgorin singular-value radius bounds.
- **Host engine & animation ergonomics (`baozi-core`, `baozi-postprocess`, `baozi-export-gltf`, `baozi`, `docs`):**
  - Added `Mat4::decompose_trs`, `Mat4::decompose_trs_lossy`, `AuthoredTransform::try_to_trs` /
    `decompose_trs_lossy`, and `AuthoredTransform64::try_to_trs` / `decompose_trs_lossy` using
    scale-safe `f64` orthogonalization (shared with `baozi-export-gltf`).
  - Added `baozi_core::lower_bezier_to_cubic_spline` (with `DerivativeOverflow` and `PrecisionLoss`
    guards), `SanitizeAnimations::for_character()`, `SanitizeAnimations::with_lower_bezier_to_cubic_spline`,
    sub-interval marker deduplication, and quantized `CUBICSPLINE` export for `Bezier` channels
    (including matching `SparseMorphWeight` tracks) in `baozi-export-gltf`.
  - Added `Scene::nodes_preorder()`, O(N) `Skin::joint_parents()`, `VrmHumanoid::STANDARD_V1_BONES`
    (all 55 VRM 1.0 standard bone names), `Pipeline::for_character(space)`, and the
    [Host engine integration best practices guide](docs/guides/host-integration.md).
  - Enabled `SANITIZE_ANIMATIONS | BAKE_EULER_ROTATIONS` in `Pipeline::for_gpu`.

### Fixed

- **VRM spatial consistency across `ConvertSpace`, `FlipUVs`, and `baozi-eval`:**
  - Updated `ConvertSpace` to transform `Scene::vrm` sphere/capsule collider offsets and radii,
    SpringBone `gravity_dir`/`hit_radius`/`stiffness`/`gravity_power`, `VrmNodeConstraint` roll and
    aim axes, `VrmLookAt::offset_from_head_bone`, expression texture transforms, and world-space
    `ToonFactors::outline_width` (leaving `ScreenCoordinates` widths unchanged).
  - Updated `FlipUVs` to flip `VrmTextureTransformBind` V offsets consistently.
  - Removed the glTF-only / meter-only restriction in `baozi-eval` VRM constraint and SpringBone
    evaluators so converted scenes evaluate equivariantly across `WGPU`, `UNITY`, `BLENDER`, and
    scaled length units.

## [0.2.2] - 2026-12-10

Strictly patch-compatible `0.2.2` release adding deterministic multi-view orthographic texture
projection baking (`ProjectMultiviewPass` / `baozi convert --project-*`), linear grayscale depth
AOV previews (`--mode depth`), symmetric center-anchored bends (`DeformKind::BendCentered`), an
opt-in extended static loop budget for dense procedural grids, mating polygon preservation, and a
tool-agnostic AI visual guidance and texturing workflow guide.

### Added

- **Shared orthographic camera math & linear depth AOVs (`baozi-core`, `baozi-eval`, `baozi-session`, `baozi-cli`):**
  - Extracted canonical orthographic framing and projection (`baozi_core::ortho_camera`: `OrthoView`,
    `OrthoBasis`, `OrthoRecenter`, `OrthoViewport`, `OrthoProjected`, `OrthoCamera`) shared identically
    between `baozi-eval` previews and `baozi-postprocess` multi-view baking.
  - Added `PreviewMode::Depth` / `RenderMode::Depth` (`--mode depth`) across `baozi render`,
    `baozi build --render`, `baozi session`, and MCP `query(render)`: encodes visible surfaces as
    linear grayscale (`40..=255`, near-bright) on opaque `[0, 0, 0, 255]` black with backface bits
    masked and grids, dividers, outlines, SSAO, and overlays suppressed solely for depth panels,
    while keeping MCP `tools/list` under the `5,600`-byte budget (`5,466 B`).
- **Deterministic multi-view orthographic projection baking (`baozi-postprocess`, `baozi`, `baozi-cli`):**
  - Added `ProjectMultiviewPass`, `ProjectMultiviewConfig`, `MultiviewViewInput`, `ProjectedViewImage`,
    and `ProjectionView` with zero Cargo dependency cycle to `baozi-image-codec`, streaming one
    orthographic view Z-buffer at a time (`~5–6x` lower peak RAM on native 2K views), finite peak
    memory and raster-pixel budgets, atomic commit/rollback on error or cancellation, `UV0`
    preservation (writing projected atlases into a free contiguous UV set such as `UV1`), hybrid
    MaxRects (`<= 256` islands) + deterministic `O(N log N)` shelf packing (`> 256` islands),
    opaque gutter filling so `--target web` selects compact JPEG for opaque color atlases, true-black
    foreground preservation, alpha `< 128` masking, opaque emissive occlusion/preservation, and
    optional camera-space normal (forced MikkTSpace `OpenGl` tangent-space baking) and roughness
    (`MetallicRoughness` preserving metallic and AO) channels.
  - Wired `--project-albedo`, `--project-normal`, `--project-roughness`, and `--project-resolution`
    (including validated even-dimension zero-gutter `grid4=` sheets) into `baozi convert` ahead of
    target delivery conditioning (`--target web|unity|unreal|bevy|godot`), automatically pruning
    unreferenced pre-projection materials/images and protecting all `--project-*` inputs from
    overwrite under `--gltf-images separate --overwrite`.
- **Procedural modeling ergonomics (`baozi-model`, `baozi-session`, `baozi-cli`):**
  - Added `DeformKind::BendCentered` and `.bzi 1` `deform { deform: { kind: bend, anchor: center, ... } }`
    / `kind: bend_centered` syntax keeping the center cross-section fixed while symmetrically rotating
    ends by `±angle / 2` with full socket and cofactor normal parity (omitted or `anchor: start`
    remains byte-identical to legacy `"kind": "bend"`).
  - Preserved `MAX_TOTAL_LOOP_ITERATIONS = 4_096` and legacy library budget ceilings unchanged for
    strict patch SemVer compatibility while adding explicit opt-in `EXTENDED_MAX_TOTAL_LOOP_ITERATIONS = 32_768`
    (`TextParseBudget::extended_loop_budget`, `SessionBudget::with_extended_loop_budget`) wired
    consistently across CLI, checker, formatter, session, and MCP.
  - Added actionable reuse guidance to `bzi.duplicate_name` diagnostics (suggesting anonymous
    repeated `group` children or `assembly` with `prefix:`).
- **Tool-agnostic AI visual guidance & texturing docs (`SKILL.md`, `docs/guides/ai-visual-workflow.md`, `baozi-cli`):**
  - Documented the offline-first, vendor-independent L0 / L1 / L2 modeling and texturing workflow
    (optional environment image-gen discovery with pure-procedural L0 fallback, orthographic guide
    contracts, and `baozi convert --project-*` delivery) across `SKILL.md`, `docs/guides/ai-visual-workflow.md`,
    `crates/baozi-cli/README.md`, `README.md`, and `baozi describe primer`.

### Fixed

- **Single-root `assembly` transform composition (`baozi-model`):**
  - Wrapped single-root `assembly` placements in a pivot node whenever both the inner root and
    caller specify transforms (without `attach`/`joint`), composing `T_caller * T_inner` instead of
    silently overwriting the inner root's `translate`/`rotate`/`scale`.
- **Concave mating footprint preservation across conversion (`baozi-cli`):**
  - Preserved `footprint_polygons_uv` when writing `baozi_mating_relations_v1` metadata during
    `baozi convert` and tracked per-placement mesh provenance across static projection splits so
    non-exempted gaps inside concave cutouts remain detected.
- **CI, release automation & hygiene hardening (`.github/workflows`, `scripts`):**
  - Adopted the verify-first release pipeline (`release-preflight.yml`, `release.yml`,
    `release_version.py`, `verify_release_changelog.py`, path-aware CI routing, offline `Cargo.lock`
    version verification, and zero-finding `zizmor` workflow hardening).

## [0.2.1] - 2026-12-10

Cross-platform stability patch release aligning all 24 lockstep crates, `baozi-bevy`,
`baozi3d` (PyPI), `@baozi3d/wasm` (npm), and native CLI archives onto one verified commit.

### Fixed

- **Convex decomposition Quickhull stability on Linux `x86_64` (`baozi-model`):**
  - Preserved strict normalized-plane rejection in `Hull::build` for `convex_hull` proxies while
    allowing exact dyadic orientation during intermediate `convex_decomposition` splits and
    applying deduplicated `f32`-lattice repair at `for_delivery`, eliminating near-collinear
    horizon facet failures on curved/grooved solids and speeding up decomposition delivery.
- **Windows NTFS session materialization lock aliasing (`baozi-session`):**
  - Wrote distinct ASCII markers to `MATERIALIZE.lock` and `.baozi-materialize.lock` and added
    bounded byte comparison on non-Unix platforms to eliminate false-positive hard-link aliasing
    collisions within the same 15.6 ms NTFS timestamp tick.
- **Web Demo, bindings, and CI verification hardening (`web/demo/wasm`, `baozi-python`, `baozi-wasm`, `baozi-export-usd`, `scripts`):**
  - Aligned Web Demo `.bzi` presets and `bzi.*` diagnostic matching, updated Python and WASM
    binding test fixtures for `v0.2` defaults and fast-CPU cancellation stability, synchronized
    static `musl` MCP action checks, filtered benign macOS OpenUSD `RegisterBehaviorForPrimTypeId`
    stderr races in validator tests, and tuned `nextest` timeout overrides for heavy debug suites.

## [0.2.0] - 2026-12-09

Lockstep `0.2.0` minor release expanding the workspace from 22 to 24 publishable crates
(adding `baozi-model` and `baozi-session`), introducing the headless `.bzi 1` procedural modeling
language with a 4D dimensional unit system, built-in `std/fasteners`, `std/profiles`, and
`std/humanoid` libraries, organic/character rigging (`skeleton_hull`, `lattice_deform`,
`transfer_normals`, `bone_heat`, `transfer`, and live `external_part` avatar inheritance),
SimReady physics across OpenUSD (`core`/`newton`/`physx`), URDF, and MJCF, multi-engine game
delivery (`--lightmap-uv`, spatial material batching, `extras.baozi` v1), transactional
write-through multi-module sessions with a compact 4-tool MCP server, CPU VLM previews
(`pbr`/`toon`/`matcap`), and static `musl` / Cloudflare `workerd` / multi-flavor WASM portability.

### Added

- **Headless Procedural Modeling Kernel, `.bzi 1` Language & Standard Library (`baozi-model`, `baozi-cli`):**
  - Added the deterministic, bounded `baozi-model` crate supporting both JSON Recipe v1 (with
    explicit `up_axis` serialization) and the declarative `.bzi 1` text language (`baozi check`,
    `baozi fmt`, `baozi build`, `--param`, `baozi session checkout`, `docs/bzi-language.md`),
    with optional Manifold CSG (`model-csg`) and multi-module `use` imports with `option up_axis = +Z | +Y | agnostic`.
  - Added a compile-time **4D dimensional unit system** (`length`, `mass`, `time`, `angle`) with
    `1rad` rotational dynamics bridging, grouped `qty<...>` compound units, monomorphic zero
    inference, `assert` evaluation across modules, `assembly` hierarchies with OpenUSD-safe prefix
    validation, and compiler-SSOT `baozi describe primer` + inline signature diagnostics.
  - Added built-in standard library modules:
    - `std/fasteners`: ISO metric SHCS/hex bolts (including half-integer sizes such as `M2.5`),
      nuts, washers, and `counterbore_cutter` with configurable radial clearance.
    - `std/profiles`: `ellipse(rx, ry, segments)` and `iso9409_flange` robot tool flanges.
    - `std/humanoid`: parametric `proportions`, 21-joint A-pose `rig_joints`, grounded single-shell
      `stylized_body`, 5-finger `hand_hull`, `+Y`/`+Z`-safe `stylized_head`, `anime_eye_sketch`,
      and `face_blush_sketch`.
  - Added parametric primitives, `extrude`, `revolve`, `loft` (including cross-section resampling),
    `shell`, `deform`, crease-aware `subdivide` (preserving logical quads through deformations),
    analytical 3D curves (`Arc`, `CubicBezier`, `CatmullRom`), scale-varying `sweep`, general
    topology-safe 3D `bevel_edges`, planar polygon recovery (`recover_polygon`), provenance-aware
    face/edge selectors (`from`, `on_seam`), `align`, `place_on_top`, true face-weighted normals
    (FWN), and `ShapeOrGroup` penetration across boolean tools, decals, paint, and skinning.
  - Added **organic & stylized character tooling**: constrained B-Mesh branching `skeleton_hull`
    with stable `+Z` `[r_X, r_Y]` frames, 3D Bernstein FFD `lattice_deform`, shading normal
    projection `transfer_normals` (`sphere`, `ellipsoid`, `from_surface`, propagated through
    subdivision, deformation, mirror, CSG, and animated evaluation), sparse Laplacian `bone_heat`
    weights, bind-space `transfer` weights, unified single-skeleton multi-mesh skinning, and
    **live `external_part`** retaining external skeletons, morph targets, and animations
    (`from_placement` skin inheritance, static `morph_weights`, animated `SparseMorphWeight` with
    named candidate disambiguation, and automatic multi-instance external clip disambiguation).
  - Added pure-Rust `auto_uv`, seamless periodic procedural noise (`PerlinFbm`, `Worley`,
    `DiamondKnurl`), CPU PBR surface baking (`bake_surface_maps` with dihedral edge wear, BVH
    cavity AO, and micro-roughness), `KHR_materials_unlit`, and 2D projected decals
    (`project_decal` supporting `text`, `badge`, `caution_stripes`, `radial_dial`, `polyline`,
    filled/stroked/gradient `sketch`, `svg`, and native RGBA `image` PNGs across `texture_bake`,
    `atlas`, and `mesh_card` modes).
  - Added production-grade Hero recipes under [`examples/recipes/`](examples/recipes/README.md)
    (`hero_industrial_junction_box.bzi`, `hero_scifi_equipment_case.bzi`,
    `hero_desktop_robot_arm_4dof.bzi`, `std_fasteners.bzi`, `std_spur_gear.bzi`,
    `reverse_hybrid_camera_body.bzi`).
- **SimReady Physics, Contact Auditing & Multi-Target Robotics (`baozi-core`, `baozi-model`, `baozi-eval`, `baozi-export`, `baozi-export-usd`, `baozi-format-usd`, `baozi-format-robotics`, `baozi-cli`, `baozi3d`):**
  - Added `baozi_core::physics` (`RigidBodyPhysics`, `KinematicJoint`, `KinematicJointKind`,
    `JointLimits`, `JointActuator`, `JointMimic`, `GeometryRoleFlags`, `PhysicsMaterialProperties`)
    with 4D unit-checked revolute (`Nm/rad`) and prismatic (`N/m`) actuators and exact tetrahedral
    mass, center-of-mass, and right-handed principal inertia integration for closed solids.
  - Added conservative f32-quantization-safe Quickhull and budgeted `ConvexDecomposition` collision
    proxies (`collision_proxy`), `.bzi 1` `node` physics authoring (`rigid_body`, `joint`,
    `collision`, `site`, `disable_collision_with`), and `extras.baozi` v1 glTF role round-trip
    metadata with `--ignore-baozi-extras` blind-engine verification.
  - Added `evaluate_joint_pose`, `RigidClusterId`-pruned `analyze_kinematic_sweep`
    (`baozi lint --kinematic-sweep`), `PlanarPatch` & counterbored coplanar fastener contact
    auditing (`--check-contacts`, `--contact-roles`), and intra-link dynamic mass-overlap auditing.
  - Added `UsdPhysics` schema export (USDA, USDC, USDZ) with flattened sibling dynamic
    `RigidBodyAPI` bodies under a single `ArticulationRootAPI`, exact linear vs angular `DriveAPI`
    unit scaling, `--usd-physics-dialect core|newton|physx` mimic schemas, single `UsdSkelSkeleton`
    + unified `SkelAnimation` per `SkinId`, and `--clip <CLIP>` single-timeline export with full
    clip-name round-trip preservation on import.
  - Added `UrdfExporter` and `MjcfExporter` in `baozi-export` (`export-urdf`, `export-mjcf`)
    emitting portable binary STL sidecars (skipping visual-only decals), `qpos0`-compensated MJCF
    `mimic` `polycoef`, joint-space actuator `gear` handling with sorted negative-gear `ctrlrange`,
    and full typed round-trip through `UrdfImporter` and `MjcfImporter` (with
    `include_collision_geometry` support in Python `baozi3d`).
- **Multi-Engine Delivery Conditioning (`baozi-postprocess`, `baozi-core`, `baozi-cli`):**
  - Added multi-UV-set support in `baozi-core` and non-overlapping `TEXCOORD_1` lightmap UV
    generation (`GenerateLightmapUv` / `--lightmap-uv`), spatial material batching
    (`BatchMaterials` / `--max-batch-extent`), normal-map source handedness tracking
    (`--normal-handedness`), and `#[non_exhaustive]` SemVer guards across extensible public types.
- **Transactional Write-Through Sessions, VLM Visual QA & Compact MCP Server (`baozi-session`, `baozi-eval`, `baozi-cli`):**
  - Added the content-addressed transactional session store (`baozi-session`) with full multi-module
    snapshot trees, atomic write-through on `--recipe FILE` across `edit` / `undo` / `redo` /
    `rollback`, syntax-corruption disk hot recovery, and `baozi session {init,status,log,apply,edit,checkout,checkpoint,undo,rollback,inspect,lint,diff,build,materialize,recover,gc}`.
  - Added `baozi lint` with engine target profiles (`unity`, `unreal`, `godot`, `bevy`, `web`),
    physical contact analysis (`--check-contacts`, `--contact-roles`), Z-up STL grounding handling,
    and mating metadata (`--embed-mating-metadata`).
  - Added `baozi render` pure-Rust CPU preview renderer supporting `clay`, `normals`, `wireframe`,
    `meshlets`, `albedo`, `shaded` (`--shading pbr|toon|matcap`), `contact`, `part_id`, and
    `edge_highlight` modes, `--vlm-hud` axis/scale rulers, Studio Softbox IBL (`--studio-ibl`),
    depth SSAO (`--ssao`), custom orbit cameras (`--orbit AZ,EL`), ghosted part isolation
    (`--focus-part`), and cutaway/section planes (`--clip-plane`, `--section-plane`).
  - Added the stdio JSON-RPC MCP server (`baozi mcp`) exposing the fixed 4-tool surface
    (`edit`, `history`, `query`, `build`) within the 6,144-byte discovery budget, with batched
    multi-module `write_module`, `exports[].clip` OpenUSD clip selection, full 6-topic
    `query(describe)` parity (`primer`, `formats`, `std`, `std/fasteners`, `std/humanoid`,
    `std/profiles`), and startup-pinned `--asset-root` / `--export-root`.
- **Web, Edge & Static Linux Portability (`@baozi3d/wasm`, `web/`, `baozi-cli`):**
  - Qualified the static `x86_64-unknown-linux-musl` CLI/MCP binary in `FROM scratch` containers.
  - Added multi-flavor `@baozi3d/wasm` packaging (`default`, `preview`, `full`), Cloudflare
    `workerd` runtime qualification, four-runtime `portable-v1` parity verification across native
    CLI, Python `baozi3d`, `@baozi3d/wasm`, and `workerd`, and upgraded the Browser Workbench.

### Changed

- **CLI commands (`baozi-cli`):** Unified `baozi check` for recipes and 3D assets, `baozi inspect`
  (`--scenes`, `--deps`, `--parts`), `baozi describe` (text index, `primer`, `formats`, `std/*`,
  and `--json`), positional `baozi build RECIPE OUT` with `--clip` support for OpenUSD export, and
  documented exit codes (`0` success, `1` failure, `2` usage error, `3` semantic/visual diff, `130`
  interrupted).
- **glTF Strict Mode (`baozi-format-gltf`, `baozi-cli`):** Switched `ImportMode::Strict` glTF
  numeric validation to the `khronos-validator` preset by default in `0.2.0` (`--gltf-strict-preset exact`
  retains the `0.1.x` numeric rules).
- **Facade Default Features (`baozi`):** Added `export-urdf` and `export-mjcf` to default facade
  features alongside opt-in `model`, `model-csg`, and `session` features.
- **MSRV & Dependencies:** Raised the workspace MSRV from Rust `1.95` to **`1.97`** (Edition 2024)
  and upgraded workspace and standalone binding dependencies to their latest Rust 1.97-compatible
  releases, including `clipper2-rust` `2.0.2`, `rayon` `1.12`, `image-webp` `0.2.5`, `ctrlc`
  `3.5.4`, `image` `0.25.10`, and `arbitrary` `1.5`.

## [0.1.1] - 2026-12-03

Backward-compatible `0.1.x` ergonomics and reliability release across Rust, Bevy 0.20, Python,
WebAssembly, and the CLI. Introduces cancellable scene validation, throttled byte/item progress
reporting, preflight format probing, accurate export loss accounting, five self-contained runnable
examples, and fixes for export loss reporting and Bevy image decode budget propagation.

### Added

- **Cooperative cancellation & fine-grained progress (`baozi-core`, `baozi-import`, `baozi-format-*`, `baozi-postprocess`, `baozi-eval`, `baozi-export`, `baozi`):**
  - Added `ValidationError::Cancelled`, `Scene::validate_with_cancellation`, `Scene::validate_with_policy`, and `ImportLimits::validate_scene_with_cancellation`, wiring periodic cancellation checkpoints through import, post-processing, evaluation/baking, and export validation.
  - Added `ProgressCounter` and throttled byte/item progress fractions during primary stream reads, FBX binary/ASCII parsing, OpenUSD USDA/USDC parsing, OBJ scanning, PLY body decoding, `TranscodeImages` per-image transcoding, and export encoding/publishing.
  - Added `ExportReport::loss_occurred()` and `ExportReport::diagnostics_truncated()` to report representation loss and diagnostic saturation independently of `max_diagnostics`.
- **Preflight probing, resource presets, and clip baking (`baozi-import`, `baozi-eval`, `baozi`):**
  - Added `FormatProbe` along with `Importer::probe_bytes`, `Importer::probe_asset`, and `Importer::supports_extension` for lightweight header-only format detection before full scene decoding.
  - Added `ImportLimits::for_untrusted()` (conservative web/server budgets) and `ImportLimits::for_desktop()` (2 GiB file / 4 GiB total desktop budgets).
  - Added `SceneEvaluator::bake_clip_with` for bounded, cancellable animation clip baking with `BakeOptions`.
- **CLI progress (`baozi-cli`):**
  - Extended `--progress` to `inspect`, `validate` (including per-file batch progress), and `diff`, writing progress to `stderr` without affecting `--json` output on `stdout`.
- **Bevy 0.20 (`baozi-bevy`):**
  - Added the queryable `#Report` sub-asset (`BaoziSceneReport` and `BaoziAnimationEntry`) exposing structured import, conditioning, and projection diagnostics (`has_warnings`), `observed_assets`, and named animation lookup (`animation_by_name`, `first_animation`) with `Handle<AnimationClip>` and `AnimationNodeIndex`.
  - Added per-format Cargo features (`format-*`, `draco`, `parallel`), feature-scoped `AssetLoader::extensions()` registration for zero-conflict coexistence with `GltfPlugin`, and configurable `BaoziPlugin` / `BaoziAssetLoader` builders (also published in standalone `baozi-bevy 0.1.0`).
- **Python (`baozi3d`):**
  - Added `CancellationToken` and read-only `ProgressEvent`, plus optional `cancellation=` and GIL-safe `on_progress=` callbacks on `load_file`, `load_bytes`, `Scene.condition`, `Scene.quality`, `Scene.bake_frame`, `Scene.export_bytes`, and `Scene.export_file` (re-acquiring the GIL only at checkpoints and cleanly propagating callback exceptions as cancellations).
  - Added `compression="none" | "meshopt"` and `max_output_bytes=` (accounting for sidecar outputs and preserving existing destination files on overflow) to `Scene.export_bytes` and `Scene.export_file`, plus `loss_occurred` and `diagnostics_truncated` properties on `ExportReport` and `ExportBytesResult`, with full PEP 561 `.pyi` stub coverage.
- **TypeScript / WebAssembly (`@baozi3d/wasm`):**
  - Added `ProgressEvent` and `onProgress` to `LoadOptions` and `ExportOptions`, and `signal?: AbortSignal` to `loadFileList` for cancelling multi-file reads.
  - Added `scene.quality()`, `scene.inspectFeatures()`, `compression?: "none" | "meshopt"` on `exportBytes`, and `lossOccurred` / `diagnosticsTruncated` on `ExportBytesResult`.
- **Runnable examples & documentation:**
  - Added five self-contained runnable examples (each runs out of the box with zero arguments and optionally accepts a custom 3D asset path), indexed in [`README.md`](README.md):
    - [`crates/baozi/examples/asset_pipeline.rs`](crates/baozi/examples/asset_pipeline.rs) — probing, progress/cancellation, conditioning, and GLB export
    - [`crates/baozi/examples/animation_and_skinning.rs`](crates/baozi/examples/animation_and_skinning.rs) — animation sampling, skinning, and bounded clip baking
    - [`integrations/baozi-bevy/examples/viewer.rs`](integrations/baozi-bevy/examples/viewer.rs) — Bevy 0.20 scene loading, `#Report` diagnostics, and named animation playback
    - [`bindings/baozi-python/examples/inspect_and_convert.py`](bindings/baozi-python/examples/inspect_and_convert.py) — Python progress/cancellation, inspection, and budgeted Meshopt export
    - [`bindings/baozi-wasm/examples/node_bundle_convert.mjs`](bindings/baozi-wasm/examples/node_bundle_convert.mjs) — Node/WASM multi-file bundle import, quality/feature inspection, and export

### Fixed

- **Export loss reporting (`baozi-export`, `baozi3d`, `@baozi3d/wasm`):** Fixed `ExportReport::has_losses()` and `ExportReport::is_lossless()` silently misreporting lossy exports when `max_diagnostics` is `0` or saturated by tracking `loss_occurred` independently of retained diagnostics.
- **Bevy image decode limits (`baozi-bevy`):** Fixed `BaoziPlugin::with_limits` and `BaoziAssetLoader::with_limits` not forwarding configured `ImportLimits` to the default `DecodeImagesToRaw` conditioning pass; they now derive `DecodeLimits::from_import_limits(limits)`.

### Changed

- **Release & CI infrastructure:** Updated the npm package scope to `@baozi3d/wasm`, extended `publish-crates.yml` with optional standalone `baozi-bevy` OIDC Trusted Publishing (`publish_workspace` / `publish_bevy`), and added `baozi-bevy` example builds and `-D warnings` rustdoc gates to CI.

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

[Unreleased]: https://github.com/Latias94/baozi/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/Latias94/baozi/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/Latias94/baozi/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/Latias94/baozi/compare/v0.2.2...v0.3.0
[0.2.2]: https://github.com/Latias94/baozi/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/Latias94/baozi/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/Latias94/baozi/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/Latias94/baozi/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/Latias94/baozi/releases/tag/v0.1.0
