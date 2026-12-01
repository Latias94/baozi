# baozi-export-gltf

Export Baozi scenes as glTF 2.0 JSON or binary GLB. Register `GltfExporter` with
the Baozi export engine to write files, owned bundles, sinks, or streams.

```rust
use baozi_export::{ExportRegistry, Exporter};
use baozi_export_gltf::{GltfCompression, GltfExportOptions, GltfExporter};

let mut registry = ExportRegistry::new();
registry.register(GltfExporter)?;
let exporter = Exporter::new(registry)
    .with_option(GltfExportOptions::default().with_compression(GltfCompression::Meshopt));
let (bytes, report) = exporter.export_to_bytes("scene.glb", &scene)?;
```

GLB stores its buffer inside the container. JSON glTF defaults to a data URI when
writing a single asset and a sibling `.bin` when the destination supports sidecars.
Set `GltfBufferLayout` to choose the JSON glTF buffer layout explicitly. Use
`GltfImageLayout::SeparateFiles` to write sibling images from glTF or GLB to a
sidecar-capable destination. Both image layouts support PNG, JPEG, WebP, and Basis
KTX2. WebP and Basis KTX2 textures declare their corresponding extensions.

`GltfCompression::Quantized` writes normalized 16-bit normals and tangents using
`KHR_mesh_quantization`, and normalized colors and UVs where supported.
`GltfCompression::Meshopt` compresses eligible geometry and animation views using
`EXT_meshopt_compression` and requires the default `meshopt` feature. Both preserve
binary32 positions, UVs, and authored animation keys. Changes to directions or colors
produce `gltf.quantization` diagnostics in Lenient mode and errors in Strict mode.

`GltfExportOptions` groups the buffer layout, image layout, and compression settings.
Supply a layout or compression enum as an individual export option to override its
corresponding field. Register extension handlers independently with `GltfExportExtensions`.
A handler can emit an extension on an existing glTF object, append aligned binary
views, and report loss through the selected export mode.

Use `baozi_postprocess::TranscodeImages` with a caller-supplied codec to prepare images
for export. Mesh instance metadata is preserved in the placing node's
`extras.baoziInstanceMetadata`.
