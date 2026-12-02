use baozi_export::{ExportMode, ExportRegistry, Exporter};
use baozi_export_gltf::GltfExporter;
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportMode, Importer};

#[test]
fn parent_xform_display_attributes_reach_glb_vertex_colors() {
    let source = br#"#usda 1.0
(metersPerUnit = 1)
def Xform "Painted" {
    color3f[] primvars:displayColor = [(0.25, 0.5, 0.75)] (interpolation = "constant")
    float[] primvars:displayOpacity = [0.5]
    def Mesh "Panel" {
        uniform token subdivisionScheme = "none"
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
    }
}
"#;
    let imported = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_bytes("painted.usda", source)
        .unwrap();
    assert!(imported.diagnostics.is_empty());
    let [channel] = imported.scene.meshes[0].primitives[0].colors.as_slice() else {
        panic!("expected one inherited color channel");
    };
    assert_eq!(channel.values, [[0.25, 0.5, 0.75, 0.5]; 3]);

    let mut registry = ExportRegistry::new();
    registry.register(GltfExporter).unwrap();
    let (glb, exported) = Exporter::new(registry)
        .with_mode(ExportMode::Strict)
        .export_to_bytes("painted.glb", &imported.scene)
        .unwrap();
    assert!(exported.diagnostics.is_empty());
    assert_eq!(&glb[..4], b"glTF");
    assert_eq!(&glb[16..20], b"JSON");
    let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let json = std::str::from_utf8(&glb[20..20 + json_len]).unwrap();
    assert!(json.contains(r#""COLOR_0":"#), "{json}");
}
