# glTF 2.0 and GLB

Enable `format-gltf` or the default `all-formats` feature set. The standalone `baozi-format-gltf`
crate also exports `GltfImporter` for use with a custom registry. GLB and JSON share the same
decoder. Buffers can be GLB chunks, relative files or data URIs. Accessors support dense,
interleaved, sparse and implicit-zero layouts, including normalized integers and mesh quantization.

The importer selects the document's default scene or one chosen with
`GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(index))`.
With multiple scenes and no declared default, Lenient mode selects scene zero and emits a
diagnostic. Resource reads follow retained nodes, meshes and animation, and only
selected material textures and embedded VRM thumbnails are loaded. Cyclic or shared-child
hierarchies and out-of-closure skin joints fail validation.

Use `baozi::formats::gltf` or `baozi_format_gltf` to look up the original zero-based indices
of retained objects. `node_source_index`, `mesh_source_index`, `skin_source_index`,
`material_source_index`, `image_source_index`, `animation_source_index`, `camera_source_index`,
and `light_source_index` take the current `Scene` and the matching typed arena ID. They return
`Option<u32>` and continue to address the source array after scene selection and mesh
preparation. The mesh index is for the logical mesh and the light index is in the document's
`KHR_lights_punctual.lights` array. Objects created without a glTF declaration return `None`.
Material deduplication preserves a source index only when the merged materials share it. Indices
are local to the input document and may change when its arrays are edited. Export keeps authored
`extras`, and reimport assigns indices from the new document.

All seven primitive modes remain available in the scene. The importer retains TRS or matrices,
skins with inverse binds and joint palette influences, morphs, STEP/LINEAR/CUBICSPLINE animation,
cameras, and the source linear RGB and intensity of punctual lights. Orthographic image reflections
are recorded in the camera's local axes.

Supported extensions include `KHR_mesh_quantization`, `KHR_lights_punctual`,
`KHR_texture_transform`, `KHR_materials_unlit`, `KHR_materials_emissive_strength`,
`KHR_materials_clearcoat`, `KHR_materials_sheen`, `KHR_materials_ior`, `KHR_materials_dispersion`,
`KHR_materials_specular`, `KHR_materials_transmission`, `KHR_materials_diffuse_transmission`,
`KHR_materials_volume`, `KHR_materials_anisotropy`, `KHR_materials_iridescence`,
`KHR_materials_pbrSpecularGlossiness`, `EXT_mesh_gpu_instancing`, `KHR_materials_variants`,
`KHR_xmp_json_ld`, `KHR_texture_basisu`, and `EXT_texture_webp`. WebP and Basis KTX2 are retained
as encoded image bytes.

`KHR_xmp_json_ld` resolves root JSON-LD packets onto all seven valid host objects (`asset`,
`scene`, `node`, `mesh`, `material`, `image`, and `animation`) using entity metadata
(`asset.KHR_xmp_json_ld`, `gltf.scene["KHR_xmp_json_ld"]`, and `entity.metadata["KHR_xmp_json_ld"]`)
and deduplicates packets back into root `extensions.KHR_xmp_json_ld.packets` on export.

Instance transforms are attached to the mesh placement and contribute to scene bounds.
Custom instance accessors participate in layout and count validation and emit a diagnostic
when their values are omitted from the scene.
Variant mappings keep materials referenced only by alternatives, including their textures.

`KHR_node_visibility` stores each node's authored `visible` flag. Use
`Scene::compute_effective_visibility` to apply inherited visibility to mesh and light rendering.
Camera placements and skin deformation still use the complete hierarchy.

`KHR_animation_pointer` imports node translation, rotation, scale, and morph weights as native
animation channels. Whole properties on materials, texture transforms, cameras, and punctual
lights remain pointers, as does boolean node visibility. The scene stores pointer paths with
current arena IDs. Use `SceneEvaluator::evaluate_pointers_at` to sample those properties.

## Compression

The standalone crate enables its pure Rust `meshopt` feature by default. It decodes
`EXT_meshopt_compression` for vertex attributes, triangle lists, and index sequences, including
the octahedral, quaternion, and exponential filters. The decoder supports vertex streams
version 0 and index streams versions 0 and 1. Each expanded buffer view is charged
once to the same budget as geometry, skins, and animation. Disabling the feature uses the
uncompressed fallback for optional meshopt assets and rejects the required extension.

Enable `baozi/draco` to decode `KHR_draco_mesh_compression` for Draco 2.2 meshes. Set
`GltfOptions::with_draco_decoder` to use a custom decoder with the facade or the standalone
importer. Baozi passes the compressed bytes and exact output layout, counts, and byte limit,
then validates the returned accessors. The built-in decoder temporarily charges its working
storage to the same import byte budget as the packed outputs. Its working and cumulative
work limits derive from `ImportLimits::max_total_bytes`, and parallel admission falls back
to serial when the next batch cannot fit. A custom decoder can participate through
`DracoDecoder::decode_with_budget`. A decoder that declares no working allowance remains
responsible for limiting its own allocations.

Lenient mode reports stale Draco accessor extrema and uses the decoded geometry. Without
a decoder, optional Draco assets need readable uncompressed accessors to fall back. An
implicit all-zero accessor needs explicit zero `min` and `max` values.

## VRM 0.x and 1.0

Enable `baozi/format-vrm` (included in `all-formats`) or standalone `baozi-format-gltf/vrm`
for VRM 1.0 (`VRMC_vrm`, `VRMC_springBone`, `VRMC_node_constraint`, `VRMC_materials_mtoon`) and
VRM 0.x (`extensions.VRM`) GLB avatars. Both versions populate the same typed `Scene::vrm` model
(`VrmSpecVersion::V0` or `VrmSpecVersion::V1`). MToon 0.x and 1.0 materials are represented as
typed `ToonFactors` and texture bindings. `Scene::vrm` holds the avatar profile, SpringBone
settings, and authored node constraints with typed scene IDs that scene editing and optimization
remap automatically. Embedded thumbnails (including VRM 0.x `meta.texture` glTF texture-to-image
indirection) can be retained without opening a new external dependency. Hybrid documents declaring
both `VRM` and `VRMC_vrm` fail in Strict mode and prefer VRM 1.0 with a diagnostic in Lenient mode.
Required extensions report an error when the selected scene omits their node or material
references. Optional VRM references outside the selected scene are filtered with a diagnostic.
Strict VRM 1.0 import and export enforce the complete `VRMC_vrm` 1.0 profile via
`VrmAvatar::v1_profile_issues()` (`meta` required `name`, non-empty `authors`, canonical
`licenseUrl` `https://vrm.dev/licenses/1.0/`, valid license enums, and all 15 required humanoid
bones on distinct nodes). Lenient import retains partial or non-conforming authored avatars with
`vrm.avatar_profile`, `vrm.avatar_meta`, and `vrm.avatar_humanoid` warnings without inventing
license terms; Lenient export detaches incomplete profiles into `extras.baoziVrmMetadata` with
`gltf.vrm_avatar`. Scene selection and subtree extraction clear the avatar profile if they remove
an authored bone required by VRM 1.0. `baozi-eval` (with
feature `vrm`) evaluates both `VrmConstraints` and real-time Verlet `VrmSpringBoneSolver` in the
authored glTF basis. glTF export writes native VRM 1.0 extensions and reports `gltf.vrm_version`
for `VrmSpecVersion::V0` payloads instead of silently stamping them as VRM 1.0.

## Export

The `export-gltf` feature supports GLB and `.gltf`. GLB writes aligned JSON and binary chunks, and
`.gltf` can embed the binary payload or use a sibling `.bin`. The exporter converts scene space
to glTF conventions, triangulates polygons, and promotes corner and face streams to vertex
attributes where needed. Geometry defaults to uncompressed accessors. Choose `GltfCompression`
to quantize eligible attributes or write meshopt-compressed buffer views and a virtual fallback
buffer. Positions and animation key times keep their binary32 representation. Quantization
loss is reported as `gltf.quantization`.

Supported scene data includes skins with normalized joint sets, dense and sparse morphs, core
animation interpolation modes, cameras, punctual lights, PBR materials, variants, GPU instances,
encoded PNG, JPEG, WebP, and Basis KTX2 images, extras, and supported VRM extensions. Strict reports unsupported
representation as an error, including F64 position narrowing and animation features without a
glTF 2.0 mapping. [Exporter options](../../crates/baozi-export-gltf/README.md)

## Validation

Unsupported required extensions fail. Strict mode rejects unknown extensions on child objects
as well as at the document level and requires recognized extensions to be used on the right
glTF objects and declared in `extensionsUsed`.
Lenient mode reports each unknown extension once and preserves its raw JSON on objects retained
with metadata. Document extras are stored under `extras`, and `/asset/extras` under `asset.extras`.

Register a handler with `GltfOptions::with_extension` to recognize a custom extension in Strict
mode. The handler can resolve selected scene IDs and use the import's byte budget to decode its
binary data. Pair it with `GltfExportExtensions` to emit custom payloads and buffer views.
[Extension authoring](../contributing/format-onboarding.md#extending-the-gltf-codec)

The importer retains authored UV slot numbers even when a file skips a set. Missing UV slots
are zero-filled within the geometry budget. Component-aware tolerances distinguish valid
quantized normals, tangents and weights from values that need repair. Lenient mode also handles
a UTF-8 BOM, null optional fields, backslashes in relative URIs, extra GLB BIN padding, and
bounded color rounding. Integer fields accept decimal and exponent notation when the value is
an exact integer. Structural ranges and limits apply in both modes.
[Differential checks](../../tools/consumers/gltf-conformance/README.md)

### Strict numeric tolerances

In Baozi 0.2.0, Strict import uses `GltfStrictPreset::KhronosValidator` by default. Its
numeric rules follow Khronos `glTF-Validator 2.0.0-dev.3.10` for the checks described below.
Select Baozi's 0.1.x rules with `GltfStrictPreset::Exact` or `--strict --gltf-strict-preset exact`.
[Validator release](https://github.com/KhronosGroup/glTF-Validator/releases/tag/2.0.0-dev.3.10)

```rust
let importer = importer
    .with_mode(ImportMode::Strict)
    .with_option(GltfStrictPreset::Exact);
```

`KhronosValidator` allows a unit-length error of `0.00674` for normals and tangent XYZ and `0.00769`
for node and animation rotations. Authored node rotation components must be in `[-1, 1]`.
Skin weight sums use F32 accumulation and a tolerance of `2e-7` per nonzero weight.
Accepted directions, rotations and weights that require rounding recovery are normalized
with a warning. Zero lengths, zero weight sums and invalid tangent signs still fail Strict
validation.

`Exact` uses Baozi's encoding-aware tolerances and skin weight checks. It has no separate
component bound for node quaternions that pass its unit-length check. `GltfOptions::exact_strict()`
also selects this profile. In 0.2.0, `GltfOptions.strict_tolerances` is an `Option`. Assign `Some`
or use `with_strict_tolerances` to override the import preset. Start with
`GltfStrictTolerances::khronos_validator()` or `GltfStrictTolerances::exact()` to customize
individual checks. Scene selection alone leaves the preset in effect.

Both profiles check F32 accessor extrema and every F32 `COLOR_n` set exactly. The Validator
enforces the color range on `COLOR_0`. Baozi uses encoding-aware instance rotation checks
and a `1e-6` node matrix orthogonality tolerance in both profiles. Explicit overrides can
accept bounded discrepancies in these checks and emit warnings. All configured tolerances
must be finite and nonnegative.

On export, glTF and GLB normalize near-unit node TRS quaternions whose components stray outside
`[-1, 1]`. Already-valid near-unit rotations keep their component precision. For example,
`[0, 0, 0, 1.0000001]` becomes `[0, 0, 0, 1]` and reads back under both Strict presets.
[0.2.0 glTF conformance coverage](../standards-compliance.md)
