use baozi_format_usd::UsdImporter;
use baozi_import::{ImportMode, Importer};

#[test]
fn usda_inherited_materials_match_openusd() {
    assert_inherited_materials(
        "inherited_material.usda",
        include_bytes!("../fixtures/inherited_material.usda"),
    );
}

#[test]
fn usdc_inherited_materials_match_openusd() {
    assert_inherited_materials(
        "inherited_material.usdc",
        include_bytes!("../fixtures/inherited_material.usdc"),
    );
}

fn assert_inherited_materials(name: &str, bytes: &[u8]) {
    let importer = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict);
    let report = importer.read_bytes(name, bytes).unwrap();
    assert!(report.diagnostics.is_empty(), "{name}");
    let scene = report.scene;
    let assigned: Vec<_> = scene
        .meshes
        .iter()
        .map(|mesh| {
            let material = mesh.primitives[0]
                .material
                .and_then(|id| scene[id].name.as_deref());
            (mesh.name.as_deref().unwrap(), material)
        })
        .collect();
    assert_eq!(
        assigned,
        [
            ("Inherited", Some("Blue")),
            ("Local", Some("Red")),
            ("Overridden", Some("Green")),
            ("Deleted", Some("Blue")),
        ],
        "{name}"
    );
}

#[test]
fn reports_unsupported_ancestor_bindings() {
    for property in [
        "rel material:binding:preview = </World/Preview>",
        "rel material:binding = [</World/One>, </World/Two>]",
    ] {
        let children: String = ["Child", "Sibling"]
            .into_iter()
            .map(|name| {
                format!(
                    r#"def Mesh "{name}" {{
        uniform token subdivisionScheme = "none"
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
}}
"#
                )
            })
            .collect();
        let bytes = format!("#usda 1.0\ndef Xform \"World\" {{\n{property}\n{children}}}\n");
        let importer = |mode| Importer::default().with_format(UsdImporter).with_mode(mode);
        let lenient = importer(ImportMode::Lenient)
            .read_bytes("binding.usda", bytes.as_bytes())
            .unwrap();
        assert_eq!(lenient.scene.meshes.len(), 2);
        for mesh in &lenient.scene.meshes {
            assert_eq!(mesh.primitives[0].material, None);
        }
        assert_eq!(lenient.diagnostics.len(), 1);
        assert_eq!(lenient.diagnostics[0].code, "usd.material_binding");
        assert!(
            importer(ImportMode::Strict)
                .read_bytes("binding.usda", bytes.as_bytes())
                .is_err()
        );
    }
}
