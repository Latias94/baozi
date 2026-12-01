---
status: accepted
date: 2026-07-10
updated: 2026-12-01
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0030-logical-mesh-primitive-and-attribute-domain.md
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
supersedes:
  - docs/adr/0015-mesh-topology-vertex-attributes-skinning-and-animation-semantics.md
related:
  - docs/adr/0008-math-coordinate-units-and-numeric-policy.md
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0032-postprocess-remap-and-derived-data-contract.md
  - docs/adr/0036-source-identity-provenance-and-metadata.md
  - docs/adr/0039-source-document-scene-selection-and-import-closure.md
---

# ADR 0031: Animation, Skin, Morph, and Deformer Contract

## Context

The earlier IR stored exactly four joint indices and weights per vertex, stored animation time as
`f32` seconds, and attached morph defaults directly to individual targets. Those choices match one
renderer layout but lose source influence counts, authored time precision, primitive-specific morph
deltas, and per-instance weights. Assimp's fixed-revision
[`aiAnimation`](https://github.com/assimp/assimp/blob/bcc62230fc0471475528d732f4ad108a59bb7f6c/include/assimp/anim.h)
and [`aiMesh`/`aiAnimMesh`](https://github.com/assimp/assimp/blob/bcc62230fc0471475528d732f4ad108a59bb7f6c/include/assimp/mesh.h)
preserve broader data, but name-based targets and implicit matrix spaces are not sufficiently precise
for Baozi's validated IR.

## Decision

Skinning, morphing, and animation are source-preserving data contracts. The owned scene stores
authored tracks and deformer inputs. The optional `baozi-eval` crate computes sampled poses,
morphs, skinning, and palettes from that data. Applications own playback, blending, and rendering.
[Architecture charter](0049-fearless-architecture-reset-and-ecosystem-foundation.md) · [Reading animation](../model/reading-animation.md)

### Skin And Influences

A `Skin` owns an ordered joint palette and an optional source-declared skeleton-root hint. Every
joint entry references a unique `NodeId` and has one inverse-bind matrix mapping mesh-local bind
space to joint-local bind space. A format that defines identity as the default, such as glTF,
materializes that matrix for each joint. COLLADA folds the bind-shape matrix into the inverse
binds, and OpenUSD composes each inverse bind with `geomBindTransform`. Both keep the base geometry
in mesh-local space. [Skin model](../../crates/baozi-core/src/deform.rs) · [glTF palette](../../crates/baozi-format-gltf/src/scene.rs) · [COLLADA skin controller](../../crates/baozi-format-collada/src/controllers/skin.rs) · [UsdSkel projection](../../crates/baozi-format-usd/src/skel.rs)

Let `M` be the sampled world transform of the instance's owning node, `P` an optional batch
placement (identity for an unbatched instance), `Jj` the sampled joint world transform, `Bj` the
inverse bind, `p` the mesh-local position after morphing, and `wj` its weights.

```text
p_world_unbatched = sum(wj * Jj * Bj * p)
p_mesh = inverse(M) * sum(wj * Jj * Bj * p)
p_world_batched = M * P * p_mesh
```

`ScenePose::skin_palette_world` supplies `Jj * Bj`. `ScenePose::skin_palette_for_instance` supplies
the mesh-local palette used when a draw also applies its model transform. A finite inverse of `M`
is required for the mesh-local palette and for CPU evaluation of batched skinning. Vertices without
active influences follow the ordinary placement transform. [Pose palettes](../../crates/baozi-eval/src/pose.rs) · [Deformation](../../crates/baozi-eval/src/deform.rs)

Inverse-bind matrices must be finite and affine. Their fourth row must compare equal to
`[0, 0, 0, 1]`, including signed zero in the first three entries. Canonical validation admits
shear, reflection, and singular linear parts. Format-specific restrictions apply at import.
[Core validation](../../crates/baozi-core/src/validate.rs) · [glTF 2.0 skin contract](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#skins-overview)

`InfluenceRows` stores variable-length rows in parallel `joints` and `weights` arrays. Joint indices
are palette-local and `f32` weights are finite and nonnegative. Core validation allows zero weights,
repeated joint indices, and non-unit sums. The glTF importer requires paired contiguous sets and
unique positive-weight joints, retains their lane counts, and applies the profile's weight-sum
tolerance and normalization. [glTF profile](../formats/gltf.md) · [glTF weight checks](../../crates/baozi-format-gltf/src/mesh.rs)

The `u32` `offsets` array has `vertex_count + 1` entries. It starts at zero, is nondecreasing,
and ends at the length of both flat arrays. Equal consecutive offsets denote an empty row. Import
checks and charges counts and byte products before allocating the rows.

An explicit `LimitBoneWeights` pass drops zero weights, combines repeated joints, and limits each
row to its strongest influences, breaking equal-weight ties by joint index. It normalizes the
retained positive weights. Fixed-width packing is a renderer-facing choice.
[Weight limiting](../../crates/baozi-postprocess/src/passes/bone_weights.rs)

Each mesh instance may select its own skin. When it does, each joint index in the shared logical
mesh must be in that skin's palette. Two instances may use different palette nodes or orderings
with the same numeric influence rows. An instance without a skin leaves its influence rows inert.
Selecting a skin for geometry with no influence rows is also structurally valid. The skeleton-root
hint is separate from the required palette references.

```mermaid
flowchart LR
    Logical[Logical mesh] --> Primitive[Primitive vertex domain]
    Primitive --> Influences[Variable influence rows]
    Influences --> Palette[Skin joint palette]
    Palette --> Nodes[Joint nodes]
    Instance[Mesh instance] --> Logical
    Instance --> Skin[Selected skin]
    Skin --> Palette
    Instance --> Formula[Explicit matrix spaces]
```

### Morph Targets And Instances

A logical mesh owns ordered `MorphTargetInfo` entries and an equally sized vector of finite `f32`
default weights. Every primitive has one `MorphTargetDeltas` entry per target slot, with optional
position, normal, and three-component tangent payloads. Tangent handedness stays in the base
tangent. Payloads are finite `f32` triples in the Vertex domain. Dense rows follow primitive
vertex order and sparse rows use strictly increasing vertex indices. A normal or tangent payload,
including an empty sparse payload, requires a corresponding vertex-domain base attribute.
Normal generation preserves authored morph normals and their base normals. Tangent generation
preserves existing tangents on primitives with morph normals or tangents and skips generation
there. [Attribute domains](0030-logical-mesh-primitive-and-attribute-domain.md) · [Validation](../../crates/baozi-core/src/validate.rs) · [Normal pass](../../crates/baozi-postprocess/src/passes/normals.rs) · [Tangent pass](../../crates/baozi-postprocess/src/passes/tangents.rs)

`MorphMode::Relative` stores offsets, as in glTF and OpenUSD. `MorphMode::Absolute` stores
replacement values, as used for COLLADA `NORMALIZED` position morphs. For each vertex attribute,
evaluation begins at the original base value and adds every weighted contribution.

```text
relative contribution = weight * offset
absolute contribution = weight * (replacement - original_base)
```

An omitted payload or sparse row contributes zero in either mode. Both modes can contribute to
the same mesh, using the original base for each absolute target. Evaluation uses the authored
weights directly and applies morphs before skinning. Writers that encode offsets can lower
absolute targets by subtracting the base, with narrowing handled by the writer's loss policy.
[COLLADA morph controller](../../crates/baozi-format-collada/src/controllers/morph.rs) · [Blend evaluation](../../crates/baozi-eval/src/deform.rs) · [glTF morph export](../../crates/baozi-export/src/formats/gltf/geometry/deformation.rs) · [USD morph export](../../crates/baozi-export/src/formats/usd/deform/morph.rs)

A `MeshInstance` may provide a complete override vector in the mesh's target order. Evaluation
starts from that vector when present, otherwise from the logical-mesh defaults. Animation can
overlay the entire vector or individual slots. Overrides and sampled weights are finite `f32`.

### Animation

`Scene` owns `AnimationClip` values. A clip owns ordered `AnimationChannel` values, and each
channel owns its target, timestamps, sample payload, and interpolation and extrapolation rules.
The canonical clock is `f64` seconds. Each channel has at least one finite timestamp and its
timestamps strictly increase within `[0, duration]`. The finite, nonnegative clip duration is
stored separately and may extend beyond the final key. Importers convert source ticks, frames,
or time codes to seconds as required by their format. [Animation types](../../crates/baozi-core/src/animation.rs) · [Channel validation](../../crates/baozi-core/src/validate.rs)

#### Base Pose And Authored Transform

The node base pose comes from its authored transform in the scene. A TRS
channel overlays only its named component on a TRS-authored node; components without a channel retain
the materialized base-pose values. Evaluating a clip produces an evaluation result and never mutates
the stored base pose, provenance, or authored representation.

Node component channels require stored `AuthoredTransform::Trs`. An importer must explicitly
project a source representation to TRS before binding a component channel. A channel targeting a
matrix-authored node's TRS component fails central validation.

#### Targets And Sample Layout

| `AnimationTarget` variant | One payload entry |
| --- | --- |
| `NodeTranslation(NodeId)` | `Vec3` in scene length units |
| `NodeRotation(NodeId)` | `Quat` in `[x, y, z, w]` order |
| `NodeScale(NodeId)` | Dimensionless `Vec3` |
| `NodeEulerRotation { node, order }` | `Vec3` of radians in `[x, y, z]` order, with the target's intrinsic `EulerOrder` |
| `MeshInstanceMorphWeights(MeshInstanceId)` | `MorphWeights` group in logical-mesh target order |
| `SparseMorphWeight { instance, target_index }` | `Scalar` for one target slot |
| `Pointer(String)` | A typed payload whose interpretation follows the addressed property |

Validation rejects duplicate targets within a clip. Euler and quaternion channels for the same
node conflict because they write the same rotation. A grouped morph channel conflicts with any
sparse channel for the same instance. Sparse channels can coexist when their slots differ. Pointers
must be nonempty and distinct by string.

Step, Linear, and quaternion-only Slerp use one payload entry per key. `CubicSpline` stores the
incoming derivative per second, sample, and outgoing derivative per second at each key. `Bezier`
stores the incoming control value, sample, and outgoing control value. Values are finite `f32`.
Quaternion key samples must have nonzero norm. Evaluation takes the shortest spherical arc for
linear and spherical rotation channels, and normalizes a cubic component curve's sampled rotation.
Quaternion derivatives and control values retain their authored four components. Format adapters
apply their source-format unit-length rules to keys. [Animation sampling](../../crates/baozi-eval/src/animation.rs)

One extrapolation rule applies on both sides of a channel's key interval. `Clamp` holds the endpoint
values, as glTF requires. `Linear` extends the endpoint behavior, and `Repeat` and `PingPong` use the
key interval. `SourceDefault` keeps the authored TRS component or morph weight, using the instance
override before the mesh default. Evaluation resets the pose to authored inputs before applying each
clip. [Pose evaluation](../../crates/baozi-eval/src/pose.rs)

Core validation can retain opaque `Pointer` targets. `GltfAnimationPointer` resolves supported
whole scalar and vector properties for material factors and texture bindings, punctual lights, and
cameras using current scene IDs. `SceneEvaluator::evaluate_pointers_at` samples these channels in
clip order separately from the pose, and `SourceDefault` uses the addressed property's authored
value. The evaluator reports unsupported opaque paths, missing properties, or invalid samples.
[Pointer profile](../../crates/baozi-core/src/animation/pointer.rs) · [Pointer evaluation](../../crates/baozi-eval/src/pose.rs)

## Considered Options

### Option A: Fixed-four influences and normalized `f32` seconds

This feeds common shaders directly, but permanently discards weights and time precision during
import. Rejected.

### Option B: Preserve backend-specific skin and animation objects

This avoids conversion complexity, but leaks parser types and prevents common validation,
postprocess, and snapshots. Rejected.

### Option C: Variable deformer data and typed channels in `f64` seconds

This preserves authoring truth while keeping renderer conversion explicit and measurable. Chosen.

## Consequences

- The canonical glTF importer keeps all admitted skin influence lanes and stores node TRS and
  morph-weight times as `f64` seconds.
- Mesh instances, rather than logical meshes, own skin selection and morph overrides.
- Sampled palettes and transforms are evaluation results. The authored scene remains available for
  inspection and export.
- New channel target classes require a real producer, invariant definition, and fixture before
  joining the canonical model.

## Risks and Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| Matrix-space ambiguity produces plausible wrong deformation | Critical | Define each palette's input and output spaces and verify deformed fixtures against an external oracle. |
| Variable influences increase memory | Medium | Use checked compressed rows and charge influence cells before allocation. |
| Sparse morph streams are misaligned across primitives | High | Validate target counts, base attributes, and sparse indices centrally, then treat omitted rows as unchanged for that target. |
| Source interpolation cannot be sampled by Baozi | Medium | Apply the format's documented loss policy before constructing a channel. |

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Influence fidelity | Zero, four, and over-four rows remain representable in the canonical model | raw fixture and weight-limiting tests |
| Time fidelity | Distinct `f64` key times survive storage while all value, derivative, and control cardinalities match the target schema | long-time step/linear/cubic fixtures |
| Validation complexity | Skin palettes, rows, morph cells, and animation keys validate in `O(nodes + instances + cells)` work | deterministic scale counters |

## Acceptance Criteria

- Rows with zero, four, and more than four influences survive canonical storage. Explicit weight
  limiting selects joints deterministically and normalizes retained positive weights.
- A skin fixture validates the matrix equation under a non-identity mesh-instance transform and
  non-identity inverse binds.
- Two instances of one logical mesh retain different skin and morph overrides.
- The same influence rows validate against each selected skin independently; a too-short palette
  fails only the candidate scene, while an unskinned instance invents no palette.
- Dense and sparse relative and absolute morphs combine against the same original base, including
  vertices omitted from a sparse target.
- Key times in seconds that differ below `f32` precision remain distinct in `f64`.
- Cubic rotation key samples require finite quaternions with nonzero norm. Cubic derivatives and
  Bézier control values retain their authored components. Grouped weight payloads match target count.
- Invalid joint rows, palette indices, target counts, timestamps, interpolation payloads, and
  target IDs fail before a validated scene is published.
- Translation-only, rotation-only, and scale-only channels retain the other base-pose TRS
  components. Central validation rejects component channels targeting matrix-authored nodes.
- Duplicate targets, overlapping grouped and sparse morph channels, and competing Euler and
  quaternion channels fail before publication.
- `SourceDefault` extrapolation resolves to the immutable target base value, including instance-then-
  logical-mesh fallback for morph weights, and never observes another evaluation result.
- Supported glTF pointers return typed samples without mutating the addressed property. Opaque
  pointer strings can be stored and produce an unsupported evaluation error.
