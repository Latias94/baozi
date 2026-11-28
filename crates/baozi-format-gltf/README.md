# baozi-format-gltf

A glTF 2.0 and GLB importer for Baozi. It decodes standard geometry, morph and skin data,
animations, cameras, punctual lights, and metallic-roughness and extension materials. Images
are retained as encoded bytes or external references. Register `GltfImporter` with
`baozi_import::FormatRegistry` or use the `baozi` facade.

The default `meshopt` feature includes a pure Rust decoder for `EXT_meshopt_compression`.
The importer also reads GPU instance transforms and material variants. Use `GltfOptions`
to select a source scene or supply a `DracoDecoder` implementation. The optional `vrm`
feature adds VRM 1.0 `.vrm` assets, MToon surfaces, and typed avatar and SpringBone metadata.

Register custom names and host types with `GltfOptions::with_extension`. A `GltfImportExtension`
can interpret its JSON payload, read budgeted binary data and resolve source IDs in the selected
scene. Strict import checks declarations and host placement. The default mode tolerates selected
exporter quirks and reports structured warnings.

Licensed under MIT or Apache-2.0.
