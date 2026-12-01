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
inheritance is compensated where the parent basis permits it. A translation-only track can
retain a static compensated basis. `Rrs` and Maya's `segmentScaleCompensate` can cancel a uniform
parent scale while preserving the translation it induces. A uniform animated parent uses a
bounded reciprocal scale track. Animated anisotropic compensation and noninvertible scale
tracks use `fbx.animated_inheritance`.
[Scale inheritance tests](../../crates/baozi-format-fbx/tests/scale_inheritance.rs)

## Appearance and deformation

Materials carry supported Lambert, Phong, and PBR factors and texture bindings. The importer
recognizes 3ds Max Physical, PBR and glTF materials, Arnold Standard Surface, and Maya StingrayPBS.
It reads the recognized class IDs and implementation binding tables. Enabled Stingray texture
maps replace their corresponding factors. Unsupported authored shader lobes follow the import
mode's loss policy.
[Shader profile tests](../../crates/baozi-format-fbx/tests/materials/profiles.rs)

Images may come from embedded Video content or from a relative path read through `AssetIo`.
Absolute authored paths produce unresolved dependencies. Use `list-deps` to prefetch relative
images without decoding geometry. `list-scenes` reports the animation stacks when present.

Skin clusters support Normalize, TotalOne, and pure Additive without an associate model when
per-vertex weights fit the linear remainder model. Blend shapes retain sparse offsets. Monotonic
in-between thresholds become separate morph targets with piecewise weights and independent
animation tracks. Strict rejects unrepresentable in-betweens. Lenient can keep the primary shape
and report `fbx.blend_inbetween`. OpenUSD can export independent morph weights. The GLB writer
requires grouped weights and applies its animation loss policy to independent tracks.
[Skin and morph tests](../../crates/baozi-format-fbx/tests/deform.rs) ·
[Animated in-between tests](../../crates/baozi-format-fbx/tests/deform_animation.rs)

Animation stacks become clips in seconds. The importer applies layer mute and solo controls and
reads layer-weight tracks. It handles additive quaternion rotation and multiplicative scale along
with representable step, linear and cubic curves. Weighted tangents use time-aware cubic sampling.
Linear, Cycle and Mirror extrapolation is evaluated inside the clip's authored range. Unsupported
channel combinations reject in Strict mode and produce diagnostics in Lenient mode.
[Layer tests](../../crates/baozi-format-fbx/tests/animation_layers.rs) ·
[Curve tests](../../crates/baozi-format-fbx/tests/curve_profiles.rs)

Coordinate and material conversions can produce export loss diagnostics. GLB always uses glTF
conventions. See the [export guide](../../crates/baozi-export/README.md).

## Verification

The importer uses `ImportLimits`, the shared byte budget, and cooperative cancellation for the
syntax tree, decoded geometry, and sidecar resources. The conformance consumer compares pinned
Assimp inputs against ufbx and checks GLB readback. [Conformance tests](../../tools/consumers/fbx-conformance/README.md)
