# Host Engine Integration Best Practices

This guide describes how to integrate Baozi into a host game engine, an offline animation
compiler/compressor, or a procedural pose / secondary-motion runtime (IK, SpringBone,
constraints, and VRM avatars) while keeping Baozi and the host cleanly decoupled.

For GPU vertex buffer packing and `wgpu` / Bevy draw submission, see
[Engine integration](engine-integration.md).

---

## 1. Architectural Boundary: Baozi vs. Host Engine

Keep format conditioning in Baozi and runtime policy in the host:

| Responsibility | Owner | Why |
| --- | --- | --- |
| Multi-format ingestion (`glTF`/GLB, VRM 0.x/1.0, FBX, BVH, Collada, USD, OBJ, PLY, STL, 3MF) | **Baozi** | Pure-Rust, validated IR (`Scene`) with deterministic diagnostics and resource limits. |
| VRM 0.x → VRM 1.0 upgrade (180° front flip, explicit 7 cm SpringBone leaf tails, V1 invariant reconciliation with diagnostics) | **Baozi** (`NormalizeVrm`) | Eliminates 0.x vs. 1.0 branching from downstream runtimes while surfacing missing V1 fields. |
| Coordinate system, unit scale, and UV origin conversion (nodes, geometry, skins, spatial animation channels, VRM colliders/constraints/look-at) | **Baozi** (`ConvertSpace`) | Single source of truth for orthogonal basis and reflection equivariance. |
| Animation sanitization, key/marker pre-filtering, quaternion hemisphere alignment, Euler → `Slerp`, `Bezier` → `CubicSpline` lowering, take splitting | **Baozi** (`SanitizeAnimations`, `BakeEulerRotations`, `SplitAnimationClips`) | Produces clean tracks and sorted markers while reporting any unlowered edge cases. |
| Skin palette DFS pre-order (`parent < child`) + synchronous `InfluenceRows` remapping | **Baozi** (`ReorderSkinPalette`) | Aligns GPU skinning palettes and per-skin hierarchy queries. |
| Typed MToon (`ToonFactors`), VRM 1.0 humanoid/SpringBone/extended colliders/constraints/look-at/expressions, `AnimationMarker` | **Baozi** (`baozi::scene`) | Lossless, validated scene IR without opaque JSON parsing in the host. |
| GPU buffers, shaders, MToon rendering, compressed clip wire format | **Host** | Engine-specific render graph and memory layout. |
| Root motion extraction policy (Hips projection, ground plane, yaw rules, locomotion vs. in-place) | **Host** | Gameplay and controller dependent. |
| Cross-rig retargeting and bone-name heuristics (Mixamo/UE/VRM mapping) | **Host** (or standalone crate) | Retargeting policy and rest-pose conventions belong to the animation runtime. |
| Runtime IK, SpringBone simulation scheduling, blend graphs, sync groups, notify dispatch | **Host** | Frame-rate, ECS, and gameplay scheduling dependent. |

---

## 2. Cargo Feature Selection & Importer Policy

Disable unused formats to keep compile time and binary size minimal:

```toml
[dependencies]
baozi = { version = "0.3", default-features = false, features = [
    "format-gltf",
    "format-vrm",
    "format-fbx",
    "format-bvh",
    "format-obj",
    "postprocess",
] }
```

Enable `"eval"` when you also want Baozi's reference pose/deformation/SpringBone evaluator for
import-time verification or CPU baking, and `"image-codec"` when you want `DecodeImagesToRaw`.

### Strict vs. Lenient Import Mode & Retaining Diagnostics

Always retain the full `ImportReport` (or attach your `Pipeline` directly via
`Importer::with_postprocess`) so you inspect diagnostics, honor cancellation and limits, and
never silently accept heavily repaired assets:

```rust,ignore
use baozi::formats::gltf::{GltfOptions, GltfTangentsWithoutNormals};
use baozi::{ImportMode, Importer, Pipeline, SanitizeAnimations, SceneSpace};

let gltf = GltfOptions::khronos_validator()
    .with_tangents_without_normals(GltfTangentsWithoutNormals::Ignore);

let pipeline = Pipeline::for_character(SceneSpace::WGPU).with_sanitize_animations(
    SanitizeAnimations::for_character().with_min_key_interval_sec(1e-9),
);

let report = Importer::default()
    .with_mode(ImportMode::Strict)
    .with_option(gltf)
    .with_postprocess(pipeline)
    .read_bytes(name, bytes)?;

for diag in &report.diagnostics {
    // Surface warnings (e.g. skipped tangents, VRM 0.x missing required bones,
    // unbaked non-clamped Euler tracks, or unconverted animation pointers).
    let _ = (diag.severity, &diag.code, &diag.message);
}
let scene = report.scene;
```

> **Real-world VRM 0.x caveat & severity tiers:** Community VRM 0.x files frequently contain
> minor legacy schema quirks (such as `stiffness` instead of the VRM 0.x typo `stiffiness`,
> `*UsageName` instead of `*UssageName`, or out-of-range `dragForce`). Under
> `ImportMode::Strict`, Baozi rejects spec violations (`stiffness`, out-of-range fields, bad
> indices). If your host accepts user-supplied `.vrm` avatars, import `.vrm` with
> `ImportMode::Lenient` (or fall back to `Lenient` on strict failure) and filter
> `report.diagnostics` by `Severity`:
>
> - **`Severity::Info` (`"gltf-vrm0.exporter-quirk"`)**: Known lossless historical exporter
>   spelling aliases (`stiffness` for `stiffiness`, `*UsageName` for `*UssageName`) — safe to
>   accept silently (`!report.has_warnings() && !report.has_errors()`).
> - **`Severity::Warning` (`"gltf-vrm0"`, `"gltf-vrm0-material"`, `"gltf-vrm-hybrid"`)**:
>   Recoverable parameter clamps, unknown legacy enum strings, trailing `materialProperties` rows,
>   or hybrid VRM 0.x + 1.0 files — accept with a warning log.
> - **`Severity::Error` (`"gltf-vrm0"`, `"gltf-vrm0-material"`)**: Real data corruption (dangling
>   node/mesh/morph/texture/collider indices, `NaN`/`Inf` floats, or malformed `materialProperties`
>   JSON entries dropped in `Lenient` mode) — reject or flag via `report.has_errors()`.

> **Error recovery:** If `Pipeline::run` / `run_with` returns an error mid-pipeline, the scene
> may contain partial edits. Discard or reload the scene instead of continuing to consume it.

---

## 3. Recommended Conditioning Pipeline

### One-Line Preset for GPU Characters & VRM Avatars

`Pipeline::for_character(space)` builds on `Pipeline::for_gpu(space)` and executes passes in
invariant-preserving stage order:

1. **`PassStage::SpaceAndTransform`**
   - `NormalizeVrm` runs **before** `ConvertSpace`: upgrades VRM 0.x to VRM 1.0 facing and
     materializes explicit 7 cm `_vrm_tail` leaf nodes (no-op on non-VRM and already-V1 scenes).
   - `ConvertSpace` converts nodes, geometry, skins, spatial node/skin animation channels,
     `VrmLookAt` offsets, `VrmSpringBone` colliders (including `VRMC_springBone_extended_collider`
     shapes and preserved `extended_fallback` shapes), `VrmSpringJoint` parameters, and
     `VrmNodeConstraint` roll/aim axes into `space`.
     - *Pointer scope:* UV-transform animation pointers are flipped when UVs flip, and boolean
       visibility pointers need no conversion; other unit-bearing pointers (such as
       `/cameras/0/perspective/znear`) emit a diagnostic and remain in source units.
2. **`PassStage::Topology`** — `Triangulate` (automatically runs before `ConvertSpace` when
   front-face winding flips).
3. **`PassStage::Animation`**
   - `SanitizeAnimations::for_character()`: rebases negative timestamps (shifting `clip.markers`
     in lockstep), sorts/merges duplicate or sub-interval keys and markers, normalizes
     non-cubic quaternions within tolerance (`1e-6`), aligns hemispheres where safe, and
     lowers non-Euler `Bezier` channels to `CubicSpline` (failing with an error if `f32`
     derivatives overflow or lose precision).
   - `BakeEulerRotations`: lowers `NodeEulerRotation` channels (including native `f64` Bézier
     Euler curves) into unit, hemisphere-aligned `Slerp` (or `Step`) `NodeRotation` channels.
     Multi-axis or cubic `Linear`-extrapolated Euler channels are left untouched with a warning
     unless `.with_approximate_extrapolation(true)` is set.
4. **`PassStage::Attributes` & `PassStage::VertexLayout`** — narrows positions to `f32`,
   generates missing normals and MikkTSpace tangents (skipped with a diagnostic if a primitive
   lacks suitable UVs), and unifies attribute domains to vertex streams.
5. **`PassStage::Partitioning`**
   - `ReorderSkinPalette` (`PromoteToJoints`): reorders `Skin::joints` into deterministic DFS
     pre-order (`parent < child`), promotes intermediate ancestors between joints when bind
     matrices are invertible, and synchronously remaps `InfluenceRows.joints`.
     - *Conditional skip/fallback:* Skips with a warning if the scene contains opaque animation
       `Pointer` targets that could address skin palettes; falls back to `Preserve` if a
       promoted node has a singular bind transform. Does not pull in external ancestors above a
       skin's top-level joints unless `skin.skeleton` is an ancestor of a joint.
   - `LimitBoneWeights(4)`: **lossy cap** to at most 4 influences per vertex (renormalizing
     nonempty rows; all-zero rows may remain empty).
6. **`PassStage::Optimization`**
   - `ConvertMaterialsToMetallicRoughness`: fits legacy Phong and specular-glossiness
     **factors only** (does not bake textures) while **leaving `ShadingModel::Toon` (MToon)
     and `Unlit` untouched**.

> **Important `with_sanitize_animations` caveat:** `Pipeline::with_sanitize_animations(...)`
> replaces the entire `SanitizeAnimations` configuration. Always start from
> `SanitizeAnimations::for_character()` (not `SanitizeAnimations::default()`) when tuning
> `min_key_interval_sec` on `Pipeline::for_character(...)`, otherwise `lower_bezier_to_cubic_spline`
> reverts to `false`.

### Minimal Conditioning for Offline Animation Compilers (No Mesh Loss)

If your host is an offline animation compiler or rig extractor that does not want GPU vertex
narrowing or 4-weight influence truncation, compose only the space/animation/VRM passes on
`Pipeline::new()`:

```rust,ignore
use baozi::{
    BakeEulerRotations, ClipSplitSpec, IntermediateJointPolicy, NormalizeVrm, PassStage, Pipeline,
    ReorderSkinPalette, SanitizeAnimations, SceneSpace, SplitAnimationClips,
};

let mut pipeline = Pipeline::new()
    .with_normalize_vrm(NormalizeVrm::default())
    .with_target_space(SceneSpace::WGPU)
    .with_sanitize_animations(
        SanitizeAnimations::for_character().with_min_key_interval_sec(1e-9),
    )
    .with_bake_euler_rotations(
        BakeEulerRotations::default().with_approximate_extrapolation(true),
    )
    .with_reorder_skin_palette(
        ReorderSkinPalette::default().with_intermediates(IntermediateJointPolicy::PromoteToJoints),
    );

// Optional: split a single-timeline FBX take into clips at the end of PassStage::Animation.
// Sliced range markers are automatically re-sorted and deduplicated; note that slicing outside
// keyed ranges requires supported extrapolation modes.
if !split_specs.is_empty() {
    pipeline = pipeline.with_stage(PassStage::Animation, SplitAnimationClips::new(split_specs));
}

let report = importer.with_postprocess(pipeline).read_bytes(name, bytes)?;
```

> **Joint count budget note:** `PromoteToJoints` can increase `skin.joints.len()`. If a GPU
> shader has a tight joint cap, use `IntermediateJointPolicy::Preserve` or chain
> `.with_max_bones(limit)` (note that `SplitByBoneCount` partitions meshes per draw and drops
> unweighted joints from split palettes, so extract animation skeletons from the scene
> hierarchy rather than post-split palettes).

---

## 4. Building Skeletons (Unified Rig vs. Per-Skin Palette)

### Recommended for Animation / IK / SpringBone / VRM: Unified Scene Skeleton

Real VRM and multi-mesh characters frequently have **multiple skins** (e.g. `Body`, `Face`,
`Hair`), external animated root ancestors above `hips`, and non-skinned rig nodes (`_vrm_tail`
SpringBone leaves, collider nodes, `center` nodes, constraint drivers, eyes/jaw).

Build **one unified `parent < child` skeleton** over `Scene::nodes_preorder()`, keeping a
`NodeId -> BoneId` map and returning errors instead of panicking on shear, scale overflow, or
index narrowing:

```rust,ignore
use std::collections::HashMap;
use baozi::scene::NodeId;
use baozi::Scene;

fn extract_unified_skeleton(scene: &Scene) -> Result<HashMap<NodeId, u16>, String> {
    let order: Vec<NodeId> = scene.nodes_preorder();
    let mut bone_of_node = HashMap::with_capacity(order.len());

    for (bone_idx, &node_id) in order.iter().enumerate() {
        let bone_id = u16::try_from(bone_idx)
            .map_err(|_| format!("skeleton exceeds u16 bone limit ({})", order.len()))?;
        let node = &scene[node_id];
        let parent_bone: Option<u16> = node.parent.and_then(|p| bone_of_node.get(&p).copied());
        // Guaranteed on valid scenes: parent_bone.is_none_or(|p| p < bone_id)

        // Prefer strict shear-free TRS decomposition (or node.local_transform_f64().try_to_trs()
        // for double-precision offline cookers). Only fall back to decompose_trs_lossy() if your
        // host explicitly tolerates removing static shear and checks reconstruction error.
        let (t, r, s) = node
            .transform
            .try_to_trs()
            .ok_or_else(|| format!("node {:?} has non-TRS or sheared matrix transform", node_id))?;

        bone_of_node.insert(node_id, bone_id);
        let _ = (parent_bone, t, r, s);
    }
    Ok(bone_of_node)
}
```

### Per-Skin GPU Palette Mapping

For GPU skinning palettes, read `skin.joints` and `skin.inverse_bind_matrices` directly (or
query `skin.joint_parents(scene)` for nearest-ancestor palette links):

```rust,ignore
use baozi::Scene;

fn verify_and_read_skin(scene: &Scene, skin_index: usize) -> Result<(), String> {
    let skin = &scene.skins[skin_index];
    let parents = skin.joint_parents(scene);
    for (i, (&node_id, &parent)) in skin.joints.iter().zip(&parents).enumerate() {
        if let Some(p) = parent
            && p >= i
        {
            return Err(format!("skin {skin_index} joint {i} is not in parent < child order"));
        }
        // If `parent` is not the direct scene parent (e.g. Preserve mode or external root
        // ancestor above skin root), fold full ancestor matrices rather than copying local TRS.
        let direct_scene_parent = scene[node_id].parent;
        let expected_parent_node = parent.map(|p| skin.joints[p]);
        let is_direct = direct_scene_parent == expected_parent_node;
        let inv_bind = skin.inverse_bind_matrices[i];
        let _ = (is_direct, inv_bind);
    }
    Ok(())
}
```

Skinning matrix conventions in Baozi:
- `pose.skin_palette_for_instance(&scene, instance, &mut palette)` yields **mesh-local**
  matrices (`mesh_world⁻¹ * joint_world * inverse_bind`); apply the mesh node's world transform
  in your vertex shader.
- `pose.skin_palette_world(skin_id)` (borrowing `Option<&[Mat4]>`) and
  `skin.compute_palette(&worlds, None, &mut palette)` yield **world-space** matrices
  (`joint_world * inverse_bind`) without multiplying by `mesh_world⁻¹`.

---

## 5. Reading Conditioned Animations, Extrapolation & Markers

Always verify host acceptance explicitly rather than assuming every exotic source channel was
lowered:

```rust,ignore
use baozi::scene::{
    AnimationExtrapolation, AnimationInterpolation, AnimationTarget, AnimationValues,
    GltfAnimationPointer,
};
use baozi::Scene;

fn ingest_animations(scene: &Scene) -> Result<(), String> {
    for clip in &scene.animations {
        // 1. Transfer markers (already sorted by (time, name) after SanitizeAnimations / Split).
        //    If your runtime marker only keeps (time, name) and forbids duplicates, deduplicate
        //    on your quantized (clock_time, name) key after discarding `duration` / `metadata`.
        for marker in &clip.markers {
            let _ = (&marker.name, marker.time, marker.duration);
        }

        // 2. Transfer channels, preserving timestamps, interpolation, and extrapolation.
        for channel in &clip.channels {
            if channel.interpolation == AnimationInterpolation::Bezier {
                return Err("unlowered Bezier channel (overflow or precision loss)".into());
            }
            let _extrap: AnimationExtrapolation = channel.extrapolation;
            let _times: &[f64] = &channel.timestamps;
            let _interp: AnimationInterpolation = channel.interpolation;

            match (&channel.target, &channel.values) {
                (AnimationTarget::NodeTranslation(node), AnimationValues::Vec3(rows)) => {
                    // 1 vec3/key (Step/Linear) or 3 vec3/key [in, val, out] (CubicSpline).
                    let _ = (node, rows);
                }
                (AnimationTarget::NodeRotation(node), AnimationValues::Quat(rows)) => {
                    // Note: Linear quaternion channels evaluate via shortest-arc lerp + normalize;
                    // Slerp uses spherical interpolation; CubicSpline uses componentwise Hermite.
                    // Check unit length before encoding into strict unit-quat runtime formats:
                    // SanitizeAnimations preserves original non-unit values on near-180-deg pairs
                    // if f32 normalization would flip the hemisphere dot sign.
                    let _ = (node, rows);
                }
                (AnimationTarget::NodeScale(node), AnimationValues::Vec3(rows)) => {
                    let _ = (node, rows);
                }
                (AnimationTarget::NodeEulerRotation { node, order }, _) => {
                    return Err(format!(
                        "unbaked Euler channel on {node:?} ({order:?}); enable approximate_extrapolation or handle explicitly"
                    ));
                }
                (
                    AnimationTarget::MeshInstanceMorphWeights(inst),
                    AnimationValues::MorphWeights { target_count, values },
                ) => {
                    let _ = (inst, target_count, values);
                }
                (
                    AnimationTarget::SparseMorphWeight { instance, target_index },
                    AnimationValues::Scalar(rows),
                ) => {
                    let _ = (instance, target_index, rows);
                }
                (AnimationTarget::Pointer(path), values) => {
                    if let Some(parsed) = GltfAnimationPointer::parse(path) {
                        let _ = (parsed, values);
                    } else {
                        return Err(format!("unsupported opaque animation pointer {path:?}"));
                    }
                }
                (target, _) => {
                    return Err(format!("unsupported animation target/value pair: {target:?}"));
                }
            }
        }
    }
    Ok(())
}
```

### Fixed-Resolution Host Clocks (`Duration` / `f32`)

Treat `SanitizeAnimations::with_min_key_interval_sec(...)` as a **pre-conditioning filter**,
not an absolute final-clock guarantee:
- `BakeEulerRotations` runs after `SanitizeAnimations` and may insert adaptive keys closer than
  `min_key_interval_sec` on sharp rotations.
- At large clip times (for example `t = 100.0`), `f32` ULP exceeds `1e-6` so two `f64` keys
  more than `1e-6` apart can still round to the same `f32`.
- Conversely, `<= min_key_interval_sec` merges keys separated by *exactly* `min_key_interval_sec`.

Always perform a final pass in your host's target clock representation (`Duration` nanoseconds
or `f32` seconds) after all baking and splitting, checking strictly increasing times and
handling zero-duration (`clip.duration == 0.0`) static clips explicitly.

---

## 6. Consuming Normalized VRM 0.x / 1.0 Data

`NormalizeVrm` is a diagnostic-reporting upgrade pass; after `NormalizeVrm` + `ConvertSpace`,
both VRM 0.x and VRM 1.0 assets share the VRM 1.0 schema in `target_space`, and hosts should
check optional fields and diagnostics explicitly:

- **Humanoid mapping & profile completeness**: `VrmHumanoid::STANDARD_V1_BONES` lists all 55
  standard VRM 1.0 bone names (vocabulary reference — individual models may omit optional bones).
  Use `avatar.v1_profile_issues()` / `avatar.is_complete_v1_profile()` to check whether a
  leniently imported or `NormalizeVrm`-upgraded avatar satisfies all 15 `REQUIRED_V1_BONES` and
  required VRM 1.0 `meta` attribution/license fields before strict export or retargeting. Look up
  `vrm.human_bone(name)` into your unified `bone_of_node` table.
- **SpringBone chains**: `N joints -> N - 1 segments` (VRM 0.x chains receive explicit 7 cm
  `_vrm_tail` leaf child nodes). `spring.center` is optional and may be cleared with a warning
  during VRM 0.x upgrade if it violated VRM 1.0 ancestry rules.
- **Colliders (Core + `VRMC_springBone_extended_collider`)**:
  - `collider.shape` holds the **active** collider shape in **collider-node local coordinates**
    (already converted into `target_space` by `ConvertSpace`); `collider.extended_fallback`
    preserves any authored core fallback shape for round-trip export.
  - Per frame, transform shapes by the collider node's live world matrix `world`:
    - `sphere { offset, radius, inside }`: world center `world.transform_point3(offset)`; scale
      radius conservatively (minimum singular value / Gershgorin lower bound when `inside == true`,
      maximum singular value when `inside == false`).
    - `capsule { offset, tail, radius, inside }`: world endpoints `world.transform_point3(offset)`
      and `world.transform_point3(tail)`; same conservative radius scale.
    - `plane { offset, normal }`: `world_point = world.transform_point3(offset)` and
      `world_normal = world.transform_normal(normal)` (inverse-transpose unitized; skip if `None`
      on a singular node transform). Constrain particles to
      `dot(particle - world_point, world_normal) >= hit_radius`.
- **Node Constraints (`vrm.node_constraints`)**: `Roll(axis)`, `Aim(axis)`, and `Rotation`
  with `source: NodeId`, `node: NodeId`, and `weight: f32` (axes already in `target_space`).
- **LookAt (`avatar.look_at`)**: `offset_from_head_bone` is rebased onto `head` when `head` has
  an invertible world transform (check `first_person.first_person_bone` for the fallback case
  reported by diagnostics). `range_map_*`: `input_max_value` is in degrees; `output_scale` is in
  **degrees** when `kind == Some(VrmLookAtKind::Bone)` and a **blend weight** when
  `kind == Some(VrmLookAtKind::Expression)`.
- **Expressions (`avatar.expressions`)**: `preset` and `custom` maps with `morph_target_binds`,
  `material_color_binds`, `texture_transform_binds` (UV-flipped when V flips), `is_binary`, and
  `override_{blink,look_at,mouth}`.
- **MToon Materials (`ShadingModel::Toon`)**: read typed factors from `material.toon: Option<ToonFactors>`:
  - `shade_color`, `shading_shift`, `shading_toony`, `gi_equalization`, `matcap_color`,
    `rim_color`, `rim_fresnel_power`, `rim_lift`, `rim_lighting_mix`, `outline_width_mode`,
    `outline_width`, `outline_color`, `outline_lighting_mix`, `transparent_with_z_write`,
    `render_queue_offset`, `uv_animation_scroll_x`, `uv_animation_scroll_y`,
    `uv_animation_rotation`.
  - Read MToon textures and their per-texture `uv_set`, `transform`, and `strength` (such as
    `shadingShiftTexture` scale/offset) from `material.bindings` by `TextureRole`:

```rust,ignore
use baozi::scene::{ShadingModel, TextureRole};

for material in &scene.materials {
    if material.shading_model == ShadingModel::Toon
        && let Some(toon) = &material.toon
    {
        let shade_binding = material.bindings.iter().find(|b| b.role == TextureRole::ShadeColor);
        let shift_binding = material.bindings.iter().find(|b| b.role == TextureRole::ShadingShift);
        let matcap_binding = material.bindings.iter().find(|b| b.role == TextureRole::Matcap);
        let rim_binding = material.bindings.iter().find(|b| b.role == TextureRole::Rim);
        let outline_binding = material.bindings.iter().find(|b| b.role == TextureRole::OutlineWidth);
        let uv_mask_binding = material.bindings.iter().find(|b| b.role == TextureRole::UvAnimationMask);
        let _ = (
            toon.matcap_color,
            toon.outline_width_mode,
            shade_binding,
            shift_binding.map(|b| (b.strength, b.transform)),
            matcap_binding,
            rim_binding,
            outline_binding,
            uv_mask_binding,
        );
    }
}
```

---

## 7. Stable Source Identities & Synthesized Entities

- **glTF ordinals**: `node_source_index`, `mesh_source_index`, `skin_source_index`,
  `material_source_index`, and `animation_source_index` return `Option<u32>`.
- **glTF unique animation name**: `unique_animation_name` returns `Option<&str>` (a name, not
  an ordinal).
- **Always handle `None` gracefully — or query `ImportReport::mesh_origin_source_index` / `ArenaRemap`:**
  - `NormalizeVrm` appends synthesized `_vrm_tail` nodes with `source_index = None`.
  - `ReorderSkinPalette` clears `source_index = None` on **both** the original and cloned
    `LogicalMesh` when splitting a shared mesh across incompatible skin remaps (consistent with
    `PreTransformVertices` and `SplitByBoneCount`), so `LogicalMesh::source_index` remains a
    strict 1-to-1 glTF ordinal.
  - To recover stable pre-conditioning mesh provenance **without taking a manual pre-pipeline
    snapshot**:
    - Use `report.mesh_origin_source_index(mesh_id)` (on `ImportReport`, works automatically
      with `Importer::with_postprocess(pipeline)`) to get the original glTF mesh ordinal even
      after splits.
    - Use `report.postprocess_remap` (or `PassContext::with_arena_remap(&scene)`):
      - `remap.mesh_origin(current)` → unique pre-pipeline `MeshId` (returns `None` for
        multi-origin merges or newly synthesized meshes).
      - `remap.mesh_origin_source_index(current)` → pre-pipeline `source_index`.
      - `remap.meshes_from(original)` → deterministic ascending `MeshId` iterator over all
        variants derived from `original` (so split variants can be disambiguated deterministically
        by variant rank or bound skin).
    - When invoking `ReorderSkinPalette` standalone, `ReorderSkinPalette::run_with_report`
      directly returns `report.mesh_splits` (`original_mesh`, `origin_source_index`, `meshes`).
  - `SplitAnimationClips` creates derived clips with `source_index = None` and
    `unique_source_name = None`.
  - Non-glTF formats always have `source_index = None`.
- **`Scene::canonical_node_paths()`** provides format-agnostic keys in `NodeId` order; keys
  stay stable across reimports with the same named hierarchy and sibling order (reordering
  duplicate-named or unnamed siblings changes `#1`/`#2`/`#node-N` suffixes).

---

## 8. Reference Verification with `baozi-eval`

Enable `"eval"` to compare your host's sampled poses, constraints, and SpringBone trajectories
against Baozi's reference evaluator:

```rust,ignore
use baozi::eval::{SceneEvaluator, ScenePose, VrmSpringBoneSolver};

// Use `with_vrm_constraints(&scene)` when verifying VRM models; `SceneEvaluator::new()`
// evaluates animations without VRM node constraints.
let evaluator = SceneEvaluator::with_vrm_constraints(&scene)?;
let mut pose = ScenePose::from_rest(&scene)?;
let mut springs = VrmSpringBoneSolver::new(&scene, &pose)?;

// Per frame: sample animation (+ VRM constraints) -> advance springs -> read worlds / palettes.
// Call `springs.reset(&scene, &pose)?` after discontinuous time seeks or teleports.
if let Some((clip, _)) = scene.animations_iter().next() {
    evaluator.evaluate_clip(&scene, clip, time_seconds, &mut pose)?;
}
springs.step(&scene, &mut pose, dt_seconds)?;
```

> **Runtime IK boundary:** `ScenePose` exposes read-only world transforms and skinning palettes
> for verification and CPU deformation; mutating local pose buffers directly is crate-private.
> When a host integrates custom runtime IK between animation sampling and SpringBone stepping,
> the host should own its runtime pose buffer and run its own IK + secondary-motion pipeline
> against the conditioned `Scene` data.

---

## 9. Host Integration Checklist

- [ ] **Diagnostics checked**: `ImportReport::diagnostics` (including postprocess diagnostics)
      is surfaced rather than discarded.
- [ ] **Space & VRM parity**: `scene.space` matches your engine's target space; VRM 0.x and
      VRM 1.0 avatars produce identical facing and SpringBone tip lengths after conditioning.
- [ ] **Extended colliders**: `sphere.inside`, `capsule.inside`, and `plane` colliders are
      transformed per frame from collider-node local space (`world.transform_normal` for planes)
      and resolved without silently dropping to core fallbacks.
- [ ] **Matrix rest poses**: static joints check `try_to_trs()` (or `local_transform_f64()`)
      and handle shear / non-TRS transforms explicitly without panicking.
- [ ] **Unified skeleton vs. GPU palettes**: multi-skin / VRM rigs build a unified skeleton via
      `Scene::nodes_preorder()`, while GPU skinning checks `parent < child` and direct-parent
      assumptions explicitly.
- [ ] **No unhandled curves**: residual `NodeEulerRotation`, `Bezier`, non-`Clamp`
      extrapolations, and unconverted `Pointer` channels are handled or rejected explicitly.
- [ ] **Final clock quantization**: fixed-resolution host clocks (`Duration` / `f32`) run a
      final quantization & uniqueness pass after all baking and splitting.
- [ ] **MToon & bindings**: `ShadingModel::Toon` reads `material.toon` and toon `TextureRole`
      bindings (`uv_set`, `transform`, `strength`).
- [ ] **Oracle verification**: host poses, VRM constraints, and SpringBone motion are validated
      against `SceneEvaluator::with_vrm_constraints(&scene)` and `VrmSpringBoneSolver`.
