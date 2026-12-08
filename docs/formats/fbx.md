# FBX 7.1–7.7

Enable `baozi/format-fbx` or register `baozi_format_fbx::FbxImporter` directly.
The importer reads ASCII and binary files, including zlib-compressed binary property arrays and
32-bit and 64-bit record offsets. Mesh positions retain their source precision in `Positions::F64`.

```sh
baozi inspect character.fbx --scenes
baozi inspect character.fbx --deps --json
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
recognizes Blender Principled compatibility properties, 3ds Max Physical, PBR, glTF and OpenPBR
materials, Arnold Standard Surface, and Maya StingrayPBS. It reads recognized class IDs and
implementation binding tables. Enabled Stingray texture maps replace their corresponding
factors. Unsupported authored shader lobes follow the import mode's loss policy.
[Shader profile tests](../../crates/baozi-format-fbx/tests/materials/profiles.rs)

Images may come from embedded Video content or from a relative path read through `AssetIo`.
Absolute authored paths produce unresolved dependencies. Use `inspect --deps` to prefetch relative
images without decoding geometry. `inspect --scenes` reports the animation stacks when present.

Skin clusters support Normalize, TotalOne, and pure Additive without an associate model when
per-vertex weights fit the linear remainder model. Blend shapes retain sparse offsets. Monotonic
in-between thresholds become separate morph targets with piecewise weights and independent
animation tracks. Strict rejects unrepresentable in-betweens. Lenient can keep the primary shape
and report `fbx.blend_inbetween`. OpenUSD can export independent morph weights. The GLB writer
groups sparse tracks per mesh instance into one glTF `weights` sampler. Clamped tracks that are
all linear or all step merge losslessly across different key times. Clamped cubic spline tracks
with identical key times preserve their tangents. Mixed interpolation, differing cubic timelines,
Bézier, or non-clamp extrapolation require Lenient resampling with `gltf.animation_morph_resample`.
Non-clamp extrapolation also reports `gltf.animation_extrapolation`. Key times follow the
writer's F32 timestamp limits (`gltf.animation_time_precision`, `gltf.animation_time_range`).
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

## DCC provenance and FBX to GLB scorecard

Preservation applies to the observables and inputs named here. The shader fixtures exercise
Baozi-authored FBX properties and connections. Max, Arnold, and Stingray reuse shader seeds
with independent ufbx references for the original material projection. The GLB tests attach
UV-mapped triangles and use valid embedded PNGs. Lenient GLB export converts their centimeters
to meters (`gltf.unit_scale`) and narrows F64 positions (`gltf.position_precision`). Strict export
rejects the unit conversion before checking material bindings. [Shader GLB tests][fbx-glb-shaders] ·
[Oracle inventory](../testing/fbx-oracle.md)

| Source or feature | Fixture provenance | Preserved | Approximated in Lenient or within profile | Rejected in Strict |
| --- | --- | --- | --- | --- |
| Autodesk static geometry, pivots and reflections | Three upstream Assimp files with Autodesk FBX SDK headers. The mirrored-pivot file identifies Maya. The animated-pivot case is Baozi-authored. | World-space polygon corners against ufbx. Static bounds and sampled animated-pivot bounds after GLB readback. | GLB narrows F64 positions (`gltf.position_precision`), converts non-meter units (`gltf.unit_scale`) and triangulates polygons (`gltf.polygon_triangulation`) when applicable. | Strict export rejects those reported conversions. [Geometry and pivot tests][geometry-oracle] |
| Animated skin | Baozi-authored `animated_skin.fbx` with a pinned ufbx reference. | World-space skinned corners at rest and three sampled poses, including nonidentity bind and geometry transforms and mixed linear weights. Evidence for this fixture covers FBX evaluation. | Lenient import can keep rigid geometry for unsupported skinning methods (`fbx.skinning_type`). | Strict import rejects unsupported skinning methods. [Skin oracle][geometry-oracle] |
| Uniform animated `Rrs` and Maya `segmentScaleCompensate` | Baozi-authored `Rrs` fixture with ufbx world-basis samples. The `segmentScaleCompensate` variant is a local importer test. | Child world translation and compensated scale on the tested uniform parent. Evidence covers FBX evaluation. | A bounded reciprocal track approximates continuous uniform compensation without a loss diagnostic. Unsupported dynamic compensation can fall back with `fbx.animated_inheritance`. | Strict import rejects unsupported cases such as animated anisotropy or a zero crossing. [Rrs oracle][rrs-oracle] · [Importer tests][scale-inheritance] |
| Independent blend shapes and in-betweens | Baozi-authored independent step/linear and cubic in-between fixtures. | Deformed world-space vertices match within `2e-6 m` through GLB at the tested poses, including cubic threshold crossings and static weights. | Mixed tracks use `gltf.animation_morph_resample`. The cubic fixture needs `gltf.animation_time_precision`, `gltf.position_precision` and `gltf.unit_scale`. Unsupported in-between thresholds can keep the primary shape with `fbx.blend_inbetween`. | Strict export rejects reported precision losses and resampling. Strict import rejects unrepresentable in-betweens. [Morph GLB tests][fbx-glb-morphs] |
| Blender Principled | Local fixture based on Blender-style Phong compatibility properties. | Metallic, roughness and scalar opacity, with straight-alpha blending. | Lenient drops the separate Metallic, Roughness and Opacity maps (`gltf.texture_role`). | Strict export rejects those map losses. |
| 3ds Max Physical | Local Max shader seed, with ufbx material evidence. | Base PBR factors, IOR, transmission and volume, coat and its normal map, specular tint and anisotropy. | Lenient drops separate Glossiness and Opacity maps (`gltf.texture_role`). | Strict export rejects those map losses. |
| 3ds Max PBR | Same local Max seed, with metallic/roughness and specular/glossiness materials. | Metallic/roughness factors and base color map on one material. On the other, specular/glossiness factors with the legacy extension declared required. | Lenient drops the standalone Roughness map and separate Specular and Glossiness maps (`gltf.texture_role`). | Strict export rejects those map losses. |
| 3ds Max glTF | Same local Max seed. | Base PBR factors, alpha mask, sidedness, IOR, transmission, emissive factor and emissive texture. | Geometry conversions above. | Unit conversion on the raw fixture. |
| 3ds Max OpenPBR | Same local Max seed. | Base PBR factors, IOR, specular weight, anisotropy, fuzz mapped to sheen and its color map, and emissive factor and strength. | Geometry conversions above. | Unit conversion on the raw fixture. |
| Arnold Standard Surface | Local Arnold and unsupported-lobe seeds. The supported material seed has ufbx material evidence. | Base PBR factors, IOR, transmission and volume, coat, iridescence, anisotropy, emission, normal map and coat normal map. | Lenient import projects non-grayscale opacity to scalar luminance (`fbx.material_opacity`) and omits unsupported authored lobes (`fbx.material_lobe`). | Strict import rejects both losses. |
| Maya StingrayPBS | Local Stingray seed with ufbx map activation evidence. | Map replacement factors, base color and emissive textures, and emissive strength. | Lenient drops separately bound Metallic and Roughness maps (`gltf.texture_role`). | Strict export rejects those map losses. |

## Verification

The importer uses `ImportLimits`, the shared byte budget, and cooperative cancellation for the
syntax tree, decoded geometry, and sidecar resources. The conformance consumer compares pinned
Assimp inputs against ufbx and checks GLB readback. [Conformance tests](../../tools/consumers/fbx-conformance/README.md)

[geometry-oracle]: ../../tools/consumers/fbx-conformance/tests/conformance.rs
[rrs-oracle]: ../../tools/consumers/fbx-conformance/tests/scale_inheritance.rs
[scale-inheritance]: ../../crates/baozi-format-fbx/tests/scale_inheritance.rs
[fbx-glb-morphs]: ../../tools/consumers/fbx-conformance/tests/gltf_roundtrip/morphs.rs
[fbx-glb-shaders]: ../../tools/consumers/fbx-conformance/tests/gltf_roundtrip/shaders.rs
