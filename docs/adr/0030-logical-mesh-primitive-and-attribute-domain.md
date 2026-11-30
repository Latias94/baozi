---
status: accepted
date: 2026-07-10
updated: 2026-11-18
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
supersedes:
  - docs/adr/0015-mesh-topology-vertex-attributes-skinning-and-animation-semantics.md
related:
  - docs/adr/0008-math-coordinate-units-and-numeric-policy.md
  - docs/adr/0012-material-texture-image-and-color-space-policy.md
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0023-material-and-custom-attribute-extension-model.md
  - docs/adr/0031-animation-skin-morph-and-deformer-contract.md
  - docs/adr/0032-postprocess-remap-and-derived-data-contract.md
---

# ADR 0030: Logical Mesh, Primitive, and Attribute Domains

## Context

Source formats disagree about what “mesh” means. glTF groups multiple material/topology primitives
under one logical mesh; OBJ corners can select position, normal, and UV independently; PLY attaches
properties to vertices or faces; STL is effectively one triangle primitive. Assimp 6.0.6's pinned
[`aiMesh`](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/include/assimp/mesh.h)
allows mixed primitive flags but still has one material index and mesh-owned per-vertex arrays.
Its [`aiNode`](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/include/assimp/scene.h)
supplies a transform and mesh references for placement. A single topology and material field on
Baozi `Mesh` would likewise split logical identity or force silent attribute expansion.

## Decision

A `LogicalMesh` owns its name, primitives, morph target definitions, and default morph weights.
A `Primitive` owns its topology, index stream, material and variant assignments, attributes,
morph deltas, and optional local bounds. A mesh instance places a logical mesh on one node and
can select a skin, override morph weights, or supply additional local placement transforms.

`MeshId` and `MeshInstanceId` are scene-local arena IDs. Primitives and morph targets use slots
in their owning mesh. An operation that changes a collection must remap its affected references.
A format can preserve its own source index independently of these slots.

```mermaid
classDiagram
    class LogicalMesh {
      Primitive[] primitives
      MorphTargetInfo[] morph_targets
      f32[] default_morph_weights
    }
    class Primitive {
      TopologyKind topology
      u32[] indices
      MaterialId material
      Aabb bounds
    }
    class MeshInstance {
      NodeId node
      MeshId mesh
      SkinId skin
      f32[] morph_weights
    }
    LogicalMesh "1" *-- "0..*" Primitive
    LogicalMesh "1" <-- "0..*" MeshInstance
    Node "1" <-- "0..*" MeshInstance
```

### Topology and cardinality

Each primitive has one `TopologyKind` and an optional base material. Variant overrides can select
another material for that primitive. Supported topologies include points, line lists, strips, and
loops, triangle lists, strips, and fans, and polygons with explicit face boundaries.

`indices = None` uses the positions in order. `Some(vec![])` defines zero corners. An explicit
index addresses the primitive's vertex domain and must be in range. The corner count is the index
count when indexed and the position count otherwise. `polygon_face_sizes` is present only for
polygons. Each polygon has at least three corners and the checked sum of its sizes equals the corner
count. Lists require complete line pairs or triangle triples. A nonempty line strip or loop needs
at least two corners, and a nonempty triangle strip or fan needs at least three.

| Topology | Face count |
| --- | --- |
| Points | One per corner |
| Lines | One per pair |
| Line strip | `max(corner_count - 1, 0)` |
| Line loop | One per corner for a nonempty loop, including the closing edge |
| Triangles | One per triple |
| Triangle strip or fan | `max(corner_count - 2, 0)` |
| Polygons | One per face size |

### Attribute domains

| Domain | Cardinality | Examples |
| --- | --- | --- |
| Vertex | Position count | Authored positions, vertex normals, custom vertex properties |
| Corner | Explicit or implicit corner count | OBJ split normals and UVs, per-corner tangents |
| Face | Topology-derived face count | Smoothing groups and PLY face properties |

`Primitive::domain_len` returns the expected element count. Built-in streams store F32 normal,
tangent, bitangent, UV, and color values. Positions support F32 and F64. UV tuples retain two or
three lanes, colors use RGBA, and smoothing groups carry one `u32` per face with zero for a hard
face. A tangent carries its basis and signed tangents use `w` to reconstruct the image-up
bitangent. The coordinate policy defines that convention.
[Coordinate conventions](../model/coordinate-and-render-conventions.md)

A custom stream has a nonempty semantic name, a domain, a positive lane count, and F32, F64, I32,
or U32 scalar storage. Its scalar count equals the checked product of its domain size and lane
count. Importers decode source byte order and normalize source encodings before storing typed
values. Floating-point streams contain finite values. Preserve F64 values throughout the owned
stream and make any narrowing explicit at an application boundary.

An `InfluenceRows` stream has one row per vertex and addresses the placing instance's joint
palette. Morph deltas use the target slots of their owning mesh. Each present stream has one
vertex-domain delta per vertex or a sparse set of sorted, unique vertex indices and matching
values. Missing morph deltas represent zero. The skin and animation contract defines how such
streams are evaluated.
[Deformer semantics](0031-animation-skin-morph-and-deformer-contract.md)

### Processing and application layout

A strip, fan, or loop corner is one original index-stream element. When lowering to independent
faces, preserve strip winding, loop closure, vertex references, and corner and face attributes.
A repeated fan hub can belong to several faces while retaining the same source vertex. A topology
or coordinate edit must preserve applicable normals, tangents, and bounds, or update or clear them
with the relevant processing or export diagnostics.

Keep triangulation, domain unification, vertex packing, and precision lowering explicit. Use
`Scene::compute_bounds` for base-pose bounds and `baozi-eval` for sampled deformation. Use
`UnifyAndJoinVertices` when rendering requires vertex-domain data, and choose a vertex layout when
packing the resulting primitive. Both original and derived buffers are bounded by the limits of
the operation producing them.
[Reading scenes](../model/reading-scenes.md) · [Engine integration](../guides/engine-integration.md)

## Considered Options

### Option A: One primitive per mesh object

This keeps the type small, but splits glTF logical mesh identity, duplicates morph defaults, and
makes source-level animation/provenance harder to address. Rejected.

### Option B: One mesh with mixed topology/material faces

This preserves one identity but makes validation and renderer lowering implicit and permits
attributes with ambiguous cardinality. Rejected.

### Option C: Logical mesh owning homogeneous primitives

This preserves source grouping while giving every topology and attribute a deterministic owner and
count. Chosen.

## Consequences

- STL, OBJ, PLY, and glTF share one logical mesh and primitive model.
- OBJ may preserve corner-domain streams without importer-time vertex explosion.
- Passes that split, merge, or expand geometry must remap affected domains and keep scene-local
  references consistent.
- Convenience accessors can expose typed positions and triangle views, but they never redefine the
  canonical owner.

## Risks and Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| Domain-aware processing is more complex | Medium | Centralize cardinality/remap utilities and require operations to declare supported domains. |
| Sparse morph deltas hide invalid defaults | High | Validate the vertex domain, sorted indices and value count, with zero as the implicit delta. |
| Importers over-split logical meshes | Medium | Golden tests assert source logical identity and primitive grouping per format. |
| Custom packed formats complicate consumers | Medium | Provide checked typed views and explicit conversion helpers with loss policy. |

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Cardinality determinism | Domain counts derive only from topology/owner and exact/off-by-one payloads have deterministic outcomes | all topology/domain matrix tests |
| Validation complexity | Topology, attributes, sparse indices, and influence cells are visited in `O(primitives + attributes + cells)` work | validator work counters at 1x/10x/100x fixtures |
| Source structure | glTF multi-primitive meshes, OBJ corner streams, PLY face streams, and glTF line loops retain their distinct domains | facade fixtures |

## Acceptance Criteria

- A glTF mesh with multiple primitives remains one logical mesh with distinct materials.
- An OBJ fixture preserves separate position/normal/UV corner semantics without mandatory vertex
  expansion.
- PLY vertex and face properties validate against different domain counts and preserve scalar type.
- Zero, exact, and off-by-one cardinalities are tested for all three domains and sparse morphs.
- Zero, one, exact, and excess line-loop counts preserve closing-edge semantics and deterministic
  Corner/Face remaps when lowered.
- Validation checks stream cardinality against its domain and rejects malformed index or face
  boundaries. Adapter tests cover the scalar kinds, lane counts, and normalization of source values.
- Primitive split, merge, triangulation, and vertex join tests cover deterministic remapping for
  every affected domain, including UV seams, face values, influences, and morph deltas.
- Draw preparation covers strip parity, loop closure, indexed and implicit streams, explicit empty
  indices, and an explicit choice to retain or narrow F64 positions.

The earlier generation-qualified views and full-scene encoding remain documented in superseded
records. Historical fixture evidence retains its original source and revision binding.
[Earlier scene storage](0045-canonical-scene-ownership-construction-and-generation.md) · [Historical snapshot decisions](0026-validation-snapshot-and-fuzz-gates.md)
