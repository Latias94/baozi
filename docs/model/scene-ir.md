# Scene IR

`Scene` owns its entity arenas. A typed `NodeId`, `MeshId`, or other ID is a `u32` index into
its corresponding vector. Editing a field leaves IDs intact. Reordering or removing arena rows
requires the caller to update the affected references. `Scene::validate` checks the full structure.

A `Node` stores its parent, children, local transform and attachments. Its mesh instances point to
logical meshes and optionally bind skins and morph-weight overrides. Many nodes can place the same
logical mesh. A logical mesh owns its primitives and its shared morph-target definitions. A primitive
stores topology, optional flat indices, polygon face sizes where applicable, positions and attributes.

Positions are F32 or F64. Other geometry channels are typically F32. Attribute lengths follow the
vertex, corner, or face domain. A corner is an index-stream entry or an implicit vertex draw entry.
Polygon face sizes partition that stream. UV seams, per-face normals and other discontinuities can
therefore survive import without permanently duplicating positions.

Images, samplers and textures are distinct arenas. Materials use typed bindings to reference textures,
assign UV sets and transforms, and express channel swizzles and color interpretation. Encoded images
use `SharedBytes`, and the scene can also describe pixels or an external image URI.

`MetadataMap` accepts string keys and recursive values. Cameras and lights use local axes and inherit
their placing nodes' transforms. The scene stores source coordinate conventions in `SceneSpace`.
[Coordinate conventions](coordinate-and-render-conventions.md) · [Animation](reading-animation.md)
