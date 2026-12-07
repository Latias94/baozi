# baozi-export-usd

Export Baozi scenes as USDA text, USDC Crate 0.8, or a 64-byte-aligned,
stored USDZ archive. The encoder supports triangle and polygon meshes, material
subsets, Preview Surface, cameras, skinning, morph shapes, and one keyframed timeline.

```rust
use baozi_export::{ExportRegistry, Exporter};
use baozi_export_usd::UsdExporter;

let mut registry = ExportRegistry::new();
registry.register(UsdExporter)?;
let exporter = Exporter::new(registry);
let (assets, report) = exporter.export_to_memory("scene.usda", &scene)?;
```

USDA and USDC stage PNG and JPEG textures as companion assets. USDZ includes
them in the archive. `UsdExportOptions` selects a `UsdEncoding` when the exporter
is explicitly selected and the output name has a generic suffix. Use the `usd`
format ID with a `.usd` name for USDA or USDC. Explicit encodings must agree with
concrete `.usda`, `.usdc`, and `.usdz` suffixes.

All three encodings write authored rigid bodies, mass properties, collision
roles, physics materials, and fixed, revolute, continuous, and prismatic joints
as UsdPhysics schemas. Collision-only geometry uses the `guide` purpose. Use
`UsdExportOptions::default().with_physics(false)` to omit physics and
collision-only geometry. Scenes without authored physics data retain their
visual-only output.
