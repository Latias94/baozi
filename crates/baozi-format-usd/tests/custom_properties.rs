use baozi_core::{MetadataMap, MetadataValue};
use baozi_format_usd::UsdImporter;
use baozi_import::{CustomPropertiesOptions, ImportErrorKind, ImportLimits, ImportMode, Importer};

const USDA: &[u8] = include_bytes!("fixtures/custom_properties.usda");
const USDC: &[u8] = include_bytes!("fixtures/custom_properties.usdc");

fn read_properties(metadata: &MetadataMap) -> &MetadataMap {
    let Some(MetadataValue::Map(values)) = metadata.get("usd.custom") else {
        panic!("missing USD custom properties");
    };
    values
}

#[test]
fn custom_properties_and_unconsumed_primvars_use_their_authored_types() {
    let importer = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict);
    let plain = importer.read_bytes("properties.usda", USDA).unwrap().scene;
    assert!(plain.nodes.iter().all(|node| node.metadata.is_empty()));
    assert!(plain.meshes[0].metadata.is_empty());
    assert!(plain.materials[0].metadata.is_empty());

    let options = importer
        .options()
        .clone()
        .with_option(CustomPropertiesOptions::CaptureAll)
        .with_limits(ImportLimits {
            max_custom_properties: 10,
            ..ImportLimits::default()
        });
    let report = importer
        .read_bytes_with("properties.usda", USDA, &options)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let binary = importer
        .read_bytes_with("properties.usdc", USDC, &options)
        .unwrap();
    assert!(binary.diagnostics.is_empty());
    assert_eq!(binary.scene, report.scene);
    let scene = report.scene;
    assert_eq!(scene.compute_bounds(), plain.compute_bounds());
    let node = read_properties(&scene[scene.roots[0]].metadata);
    assert_eq!(node.len(), 5);
    assert_eq!(node["studio:take"], MetadataValue::String("Idle 04".into()));
    assert_eq!(node["studio:rate"], MetadataValue::Float(29.97));
    assert_eq!(node["studio:window"], MetadataValue::Vec2([0.25, 1.0]));
    assert_eq!(node["render:priority"], MetadataValue::Int(-4));
    assert_eq!(node["render:job"], MetadataValue::Uint(u64::MAX));
    let mesh = read_properties(&scene.meshes[0].metadata);
    assert_eq!(mesh.len(), 4);
    for skipped in ["printed", "sides", "uniform", "varying"] {
        assert!(!mesh.contains_key(format!("primvars:studio:{skipped}").as_str()));
    }
    assert_eq!(
        mesh["studio:surface"],
        MetadataValue::String("paint".into())
    );
    assert_eq!(
        mesh["primvars:studio:direction"],
        MetadataValue::Vec3([0.0, 0.0, 1.0])
    );
    assert_eq!(
        mesh["primvars:studio:flags"],
        MetadataValue::Array(vec![
            MetadataValue::Bool(true),
            MetadataValue::Bool(false),
            MetadataValue::Bool(true),
        ])
    );
    assert!(mesh.contains_key("primvars:studio:custom"));
    assert_eq!(
        scene.meshes[0].primitives[0].texcoords,
        plain.meshes[0].primitives[0].texcoords
    );
    let material = read_properties(&scene.materials[0].metadata);
    assert_eq!(material.len(), 1);
    assert_eq!(
        material["studio:finish"],
        MetadataValue::String("eggshell".into())
    );
}

#[test]
fn prefixes_and_capture_limits_apply_across_nodes_and_meshes() {
    let importer = Importer::default().with_format(UsdImporter);
    let selection = CustomPropertiesOptions::PrefixAllowlist(vec!["studio:".into()]);
    let options = importer.options().clone().with_option(selection);
    let report = importer
        .read_bytes_with("properties.usda", USDA, &options)
        .unwrap();
    assert_eq!(
        read_properties(&report.scene[report.scene.roots[0]].metadata).len(),
        3
    );
    let mesh = read_properties(&report.scene.meshes[0].metadata);
    assert_eq!(
        mesh.keys().map(String::as_str).collect::<Vec<_>>(),
        ["studio:surface"]
    );

    for (limits, resource) in [
        (
            ImportLimits {
                max_custom_properties: 3,
                ..Default::default()
            },
            "custom properties",
        ),
        (
            ImportLimits {
                max_custom_property_bytes: 1,
                ..Default::default()
            },
            "custom property bytes",
        ),
    ] {
        let options = options.clone().with_limits(limits);
        let error = importer
            .read_bytes_with("properties.usda", USDA, &options)
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: actual, .. } if *actual == resource),
            "{error}"
        );
    }
}
