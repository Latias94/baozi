# baozi-format-gltf

A glTF 2.0 and GLB importer for Baozi. It decodes standard geometry, morph and skin data,
animations, cameras, punctual lights, and metallic-roughness and extension materials. Images
are retained as encoded bytes or external references. Register `GltfImporter` with
`baozi_import::FormatRegistry` or use the `baozi` facade.

`GltfOptions` selects a source scene. The default import mode tolerates common exporter quirks
and reports structured warnings. `ImportMode::Strict` rejects unsupported optional extensions
and deviations that the default mode repairs.

Licensed under MIT or Apache-2.0.
