# glTF 2.0 and GLB

Enable `format-gltf` or the default `all-formats` feature set. The standalone `baozi-format-gltf`
crate also exports `GltfImporter` for use with a custom registry. GLB and JSON share the same
decoder. Buffers can be GLB chunks, relative files or data URIs. Accessors support dense,
interleaved, sparse and implicit-zero layouts, including normalized integers and mesh quantization.

The importer selects the document's default scene or one chosen with
`GltfOptions { scene_selection: GltfSceneSelection::Index(index) }`. In Lenient mode a document
with multiple scenes and no default uses scene zero and emits a diagnostic. Resource reads follow
retained nodes, meshes and animation, and only material-referenced images are loaded. Cyclic or
shared-child hierarchies and out-of-closure skin joints fail validation.

All seven primitive modes remain available in the scene. The importer retains TRS or matrices,
skins with inverse binds and joint palette influences, morphs, STEP/LINEAR/CUBICSPLINE animation,
cameras, and the source linear RGB and intensity of punctual lights. Orthographic image reflections
are recorded in the camera's local axes.

Supported extensions include `KHR_mesh_quantization`, `KHR_lights_punctual`,
`KHR_texture_transform`, `KHR_materials_unlit`, `KHR_materials_emissive_strength`,
`KHR_materials_clearcoat`, `KHR_materials_sheen`, `KHR_materials_ior`, `KHR_materials_specular`,
`KHR_materials_transmission`, `KHR_materials_volume`, `KHR_materials_anisotropy`,
`KHR_materials_iridescence`, and `KHR_materials_pbrSpecularGlossiness`.

Unsupported required extensions fail. Unknown optional extension JSON is preserved on retained
objects in Lenient mode. Extras use recursive metadata values. Document extras are stored under
`extras` on the scene, and `/asset/extras` is stored under `asset.extras`. Strict mode rejects
unknown extension declarations. Lenient mode also handles a UTF-8 BOM, null optional fields,
backslashes in relative URIs and bounded rounding differences in authored numeric data.
Integer fields accept decimal and exponent notation when the value is an exact integer.
Structural ranges and limits apply in both modes.
[Differential checks](../../tools/consumers/gltf-conformance/README.md)
