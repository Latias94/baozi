# baozi-format-gltf

A glTF 2.0 and GLB importer for Baozi. It decodes standard geometry, morph and skin data,
animations, cameras, punctual lights, and metallic-roughness and extension materials. Images
are retained as encoded bytes or external references. Register `GltfImporter` with
`baozi_import::FormatRegistry` or use the `baozi` facade.

The default `meshopt` feature includes a pure Rust decoder for `EXT_meshopt_compression`.
The importer also reads GPU instance transforms and material variants. Use `GltfOptions`
to select a source scene or supply a `DracoDecoder` implementation. The optional `vrm`
feature adds VRM 1.0 `.vrm` assets, MToon surfaces, and typed avatar, SpringBone, and node
constraint data in `Scene::vrm`. The `vrm` module re-exports the core schema.

Use `GltfOptions::tangents_without_normals` with `GltfTangentsWithoutNormals::Ignore` to drop
authored tangents and their morph deltas from primitives without `NORMAL` while keeping Strict
mode. Consumers can then generate flat normals. `unique_animation_name` returns the original
name of a retained clip only if it is nonempty and unique in the complete source animation array.
Otherwise, use `animation_source_index` to address the clip by its original ordinal.

The optional `parallel` feature uses a caller-owned Rayon pool supplied through
`ImportOptions::with_thread_pool`. It decodes resident primitives within a mesh in bounded
batches, including meshopt views and Draco payloads. The importer appends results and
diagnostics in source order. A third-party `DracoDecoder` stays serial unless it opts in
through `supports_parallel_decode`. A decoder can declare its scratch bound with
`working_memory_limit`, charge the shared byte budget through `decode_with_budget`, and
report its remaining batch capacity with `parallel_work_capacity`. The built-in decoder
uses all three. A batch is admitted in source order against its byte and work bounds.
Cancellation cannot interrupt a synchronous Draco call already in progress. First access
to a buffer URI, imports without a pool, and WebAssembly imports are serial.

Register custom names and host types with `GltfOptions::with_extension`. A `GltfImportExtension`
can interpret its JSON payload, read budgeted binary data and resolve source IDs in the selected
scene. Strict import checks declarations and host placement. The default mode tolerates selected
exporter quirks and reports structured warnings.

Licensed under MIT or Apache-2.0.
