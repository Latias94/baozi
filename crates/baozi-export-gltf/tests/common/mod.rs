use baozi_export::{ExportRegistry, Exporter};
use baozi_export_gltf::GltfExporter;

pub fn exporter() -> Exporter {
    let mut registry = ExportRegistry::new();
    registry.register(GltfExporter).unwrap();
    Exporter::new(registry)
}
