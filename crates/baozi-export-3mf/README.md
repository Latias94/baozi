# baozi-export-3mf

Export Baozi scenes as self-contained 3MF ZIP packages with shared triangle meshes,
build components, base materials, corner colors, and PNG or JPEG textures.

```rust
use baozi_export::{ExportRegistry, Exporter};
use baozi_export_3mf::{ThreeMfCompression, ThreeMfExportOptions, ThreeMfExporter};

let mut registry = ExportRegistry::new();
registry.register(ThreeMfExporter)?;
let exporter = Exporter::new(registry)
    .with_option(ThreeMfExportOptions::new(ThreeMfCompression::Best));
let (bytes, report) = exporter.export_to_bytes("scene.3mf", &scene)?;
```

XML parts use fast DEFLATE compression by default. Choose `Balanced` or `Best`
through `ThreeMfExportOptions` to spend more time compressing XML. The package
stores encoded textures as supplied at every compression level.
