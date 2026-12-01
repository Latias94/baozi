#![cfg(any(
    feature = "export-gltf",
    feature = "export-stl",
    feature = "export-obj",
    feature = "export-ply",
    feature = "export-3mf",
    feature = "export-usd",
))]

use baozi::Scene;
use baozi_core::{LogicalMesh, Node, Primitive, SceneSpace, TopologyKind};

#[test]
fn enabled_export_features_register_working_encoders() {
    let primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene.add_mesh_instance(node, mesh).unwrap();

    let formats: &[(&str, &[u8])] = &[
        #[cfg(feature = "export-gltf")]
        ("triangle.glb", b"glTF"),
        #[cfg(feature = "export-stl")]
        ("triangle.stl", b""),
        #[cfg(feature = "export-obj")]
        ("triangle.obj", b""),
        #[cfg(feature = "export-ply")]
        ("triangle.ply", b"ply\n"),
        #[cfg(feature = "export-3mf")]
        ("triangle.3mf", b"PK\x03\x04"),
        #[cfg(feature = "export-usd")]
        ("triangle.usda", b"#usda 1.0\n"),
    ];
    assert_eq!(
        baozi::Exporter::default().registry().formats().count(),
        formats.len()
    );
    for &(name, signature) in formats {
        let (bytes, _) = baozi::export_bytes(name, &scene).unwrap();
        assert!(bytes.len() > signature.len());
        assert!(bytes.starts_with(signature), "{name}");
        match name {
            "triangle.stl" => assert_eq!(bytes[80..84], 1_u32.to_le_bytes()),
            "triangle.obj" => assert!(bytes.windows(8).any(|row| row == b"f 1 2 3\n")),
            _ => {}
        }
    }
}

#[test]
fn enabled_export_features_expose_the_shared_diagnostic_view() {
    let diagnostic = baozi::export::ExportDiagnostic::new("export.example", "export warning");
    let view: &dyn baozi::DiagnosticView = &diagnostic;
    assert_eq!(view.severity(), baozi::Severity::Warning);
    assert_eq!(view.code(), "export.example");
    assert_eq!(view.message(), "export warning");
    assert_eq!(view.location(), None);
}
