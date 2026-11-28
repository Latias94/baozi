# FBX 7.1–7.7

Enable `baozi/format-fbx` or register `baozi_format_fbx::FbxImporter` directly.
The importer reads ASCII and binary files, including zlib-compressed binary property arrays and
32-bit and 64-bit record offsets. Mesh positions retain their source precision in `Positions::F64`.

```sh
baozi list-scenes character.fbx
baozi list-deps character.fbx --json
baozi convert character.fbx character.glb --compress meshopt
```

## Geometry and placement

Polygon corner order and the authored axis and unit settings are carried into `SceneSpace`.
When FBX omits its settings, the importer uses a right-handed Y-up and Z-front basis, centimeters,
and bottom-left texture coordinates. Geometry splits at material boundaries. Vertex and corner
layers retain normal, tangent, binormal, UV, color, and smoothing data where the source supplies
representable mappings.

The importer evaluates local translation, rotation, scale, offsets, and pivots in FBX order.
Geometric transforms attach to the placed geometry, camera, or light through a separate child
node. Authored descendants inherit the model transform. Animated pivots use additional TRS
nodes so translation, rotation, and scale remain independently addressable. Static scale
inheritance is compensated where the parent basis permits it. Animated scale inheritance that
requires time-varying compensation produces `fbx.animated_inheritance`.

## Appearance and deformation

Materials carry supported Lambert, Phong, and metallic-roughness factors and texture bindings.
Images may come from embedded Video content or from a relative path read through `AssetIo`.
Absolute authored paths produce unresolved dependencies. Use `list-deps` to prefetch relative
images without decoding geometry. `list-scenes` reports the animation stacks when present.

Skin clusters support Normalize and TotalOne, and blend shapes retain sparse offsets per
primitive. Animation stacks become clips with timestamps in seconds, with support for step,
linear, and representable cubic tracks and layer combinations. Unsupported payloads include
Additive skin clusters, multi-target in-between shapes, weighted key tangents, mixed step and
continuous segments on one channel, and animated layer weights. Strict import rejects these cases.
Lenient import reports the loss and uses the remaining scene data.

Coordinate and material conversions can produce export loss diagnostics. GLB always uses glTF
conventions. See the [export guide](../../crates/baozi-export/README.md).

## Verification

The importer uses `ImportLimits`, the shared byte budget, and cooperative cancellation for the
syntax tree, decoded geometry, and sidecar resources. The conformance consumer compares pinned
Assimp inputs against ufbx and checks GLB readback. [Conformance tests](../../tools/consumers/fbx-conformance/README.md)
