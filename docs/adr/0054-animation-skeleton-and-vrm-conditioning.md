---
status: accepted
date: 2026-12-25
authors:
  - Antigravity
decision_type: architecture
depends_on:
  - docs/adr/0031-animation-skin-morph-and-deformer-contract.md
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
---

# ADR 0054: Animation, Skeleton, and VRM Conditioning Contract

## Context

Baozi `0.2.x` provides a source-preserving scene IR, geometry/material post-processing, and typed
VRM 0.x/1.0 import/export, but leaves five cross-format conditioning gaps for downstream engines
and exporters:

1. `ConvertSpace` converts nodes, meshes, skins, animations, cameras, lights, and physics, yet
   leaves `Scene::vrm` vectors, radii, constraint axes, and world-space toon outline widths in
   the source coordinate space.
2. VRM 0.x assets face `-Z` and use implicit 7 cm SpringBone leaf tails, whereas VRM 1.0 assets
   face `+Z` with explicit tail joints; callers and `baozi-export-gltf` lack a canonical pass to
   upgrade VRM 0.x scenes to VRM 1.0 geometry and simulation semantics.
3. Half of `VRMC_materials_mtoon` lives in typed `ToonFactors` while the remaining scalar/enum
   fields (`outlineWidthMode`, `giEqualizationFactor`, `rimLightingMixFactor`,
   `outlineLightingMixFactor`, `transparentWithZWrite`, `renderQueueOffsetNumber`, and UV scroll
   speeds) remain untyped in `material.metadata["VRMC_materials_mtoon"]`.
4. `baozi-postprocess` has no animation or skeleton-palette conditioning passes: Euler rotation
   lowering is duplicated between `baozi-export` (Step/Linear only) and `baozi-format-fbx`
   (cubic polynomials), valid scenes can still contain non-unit or flipped-hemisphere quaternions
   and sub-nanosecond/`f32`-colliding timestamps, packed single-timeline clips cannot be sliced
   with Hermite/Bézier continuity, and `Skin.joints` palettes have no DFS topological ordering pass.
5. `AnimationClip` lacks structured timeline markers (`AnimationMarker`) for authored events and
   phase synchronization cues.

At the same time, engine-specific policies — such as root-motion extraction heuristics, runtime
skeleton retargeting, and codec-specific compression layouts — must stay outside Baozi's core and
post-processing crates so Baozi remains a pure, format-agnostic asset conditioning layer.

## Decision

### 1. Core IR Additions (`baozi-core`)

- **Structured animation markers**: `AnimationClip` gains `pub markers: Vec<AnimationMarker>` where
  `AnimationMarker` is `#[non_exhaustive]` with `name: String`, `time: f64`,
  `duration: Option<f64>`, and `metadata: MetadataMap`. Central validation requires nonempty `name`,
  finite `time` within `[0.0, clip.duration]`, and finite nonnegative `duration` with
  `time + duration <= clip.duration`.
- **Strongly-typed MToon factors**: `ToonFactors` gains typed fields for the complete VRM 1.0
  `VRMC_materials_mtoon` scalar/enum contract:
  - `outline_width_mode: ToonOutlineWidthMode` (`None`, `WorldCoordinates`, `ScreenCoordinates`)
  - `gi_equalization: f32` (in `[0, 1]`, default `0.9`)
  - `rim_lighting_mix: f32` (in `[0, 1]`, default `1.0`)
  - `outline_lighting_mix: f32` (in `[0, 1]`, default `1.0`)
  - `transparent_with_z_write: bool` (default `false`)
  - `render_queue_offset: i32` (in `-9..=9`, default `0`)
  - `uv_animation_scroll_x: f32`, `uv_animation_scroll_y: f32`, `uv_animation_rotation: f32`
    (finite, default `0.0`).
  Importers (`baozi-format-gltf` VRM 0.x and 1.0), exporters (`baozi-export-gltf`), and passes
  (`ConvertSpace`, `BakeTextureTransforms`, material deduplication) read and write these typed
  fields directly instead of probing string keys in `material.metadata`.
- **glTF marker round-trip**: `baozi-format-gltf` and `baozi-export-gltf` round-trip
  `AnimationClip::markers` under the versioned `extras.baozi` object (`{"v": 1, "markers": [...]}`)
  on each glTF animation, matching the existing node `extras.baozi` v1 convention.

### 2. VRM Spatial Consistency and Normalization (`baozi-postprocess`, `baozi-eval`)

- **`ConvertSpace` transforms `Scene::vrm` and world-space `ToonFactors`**:
  - `VrmSphere` (`offset`, `radius`), `VrmCapsule` (`offset`, `tail`, `radius`),
    `VrmSpringJoint` (`gravity_dir`, `hit_radius`), `VrmLookAt::offset_from_head_bone`,
    `VrmNodeConstraint` (`VrmRollAxis`, `VrmAimAxis` under axis permutation/reflection), and
    `ToonFactors::outline_width` (only when `outline_width_mode == WorldCoordinates`) are
    transformed consistently with `SpaceMap`.
  - `baozi-eval` constraint and spring-bone evaluators operate in any valid `SceneSpace` rather
    than rejecting non-glTF axes or non-meter scenes.
- **`NormalizeVrm` pass**:
  - Upgrades `VrmSpecVersion::V0` scenes to canonical `VrmSpecVersion::V1`:
    1. Rotates geometry, nodes, skins, animations, optics, physics, and VRM spatial fields 180°
       around `+Y` (converting VRM 0.x `-Z` front to canonical `+Z` front).
    2. Materializes explicit 7 cm tail child nodes for every VRM 0.x SpringBone chain leaf so
       `N` authored joints become `N + 1` joints (`N` segments), eliminating VRM 0.x tail
       special-casing.
    3. Sets `spec_version = VrmSpecVersion::V1` and `spring_bone.spec_version = "1.0"`, allowing
       `baozi-export-gltf` to emit spec-compliant VRM 1.0 extensions.
  - Raw glTF/VRM import remains source-preserving by default; normalization is an explicit pass.

### 3. Universal Animation and Skeleton Passes (`baozi-postprocess`, `baozi-export`)

- **`PassStage::Animation`** is added to `Pipeline` immediately after `PassStage::Topology`
  and before `PassStage::Cleanup`.
- **`SanitizeAnimations`** (`PostProcessFlags::SANITIZE_ANIMATIONS`): repairs unvalidated inputs
  (sorting timestamps, optional negative-time rebasing, deduplicating colliding timestamps,
  replacing zero quaternions, reconciling `clip.duration`) and normalizes valid clips (unit
  quaternions, continuous hemisphere alignment `dot >= 0`, sub-threshold timestamp collapse to
  prevent `f32`/nanosecond collisions, marker sorting/clamping, optional empty/constant pruning).
- **`BakeEulerRotations`** (`PostProcessFlags::BAKE_EULER_ROTATIONS`): lowers `NodeEulerRotation`
  across all four interpolation modes (`Step`, `Linear`, `CubicSpline`, `Bezier`) to unit,
  hemisphere-aligned `NodeRotation` (`Slerp` / `Step`) using analytic error bounds and key budgets.
  `baozi-export::util::lower_euler_rotation` shares the same full-interpolation lowering so glTF
  and USD exports never silently drop cubic/Bézier Euler curves.
- **`SplitAnimationClips`** (parameterized pass, not in `PostProcessFlags`): slices clips by time
  or frame ranges with exact `Linear`/`Slerp` sampling and exact Hermite / De Casteljau cubic
  subdivision at cut boundaries, rebasing timestamps and slicing/rebasing `AnimationClip::markers`.
- **`ReorderSkinPalette`** (`PostProcessFlags::REORDER_SKIN_PALETTE`, placed in
  `PassStage::Partitioning` before `LimitBoneWeights` and `SplitByBoneCount`): orders `Skin.joints`
  and `Skin.inverse_bind_matrices` in deterministic DFS pre-order (`parent < child` and contiguous
  subtrees), with `IntermediateJointPolicy::{Preserve, PromoteToJoints}` (defaulting to
  `PromoteToJoints` to close ancestor paths without mutating animated local transforms or
  introducing shear), and safely remaps `InfluenceRows.joints` (cloning shared `LogicalMesh`es
  only when multiple skinned instances require distinct permutations).

### 4. Explicit Ecosystem Boundary

Root-motion extraction policies, runtime skeleton retargeting, and codec-specific cooking layouts
remain outside Baozi's core and post-processing crates so Baozi maintains zero reverse coupling to
downstream animation runtimes or engines.

## Consequences

- Downstream engines obtain uniform VRM 0.x/1.0 semantics, space-accurate VRM physics/constraints,
  fully typed MToon parameters, quaternion-only sanitized animations, DFS-ordered skin palettes,
  and structured timeline markers using standard Baozi passes.
- `GltfOptions::khronos_validator()` and glTF ordinal lookup APIs remain intact across `0.3.0`.
- `baozi-postprocess` remains dependent solely on `baozi-core`, keeping the workspace crate graph
  acyclic and lightweight.
