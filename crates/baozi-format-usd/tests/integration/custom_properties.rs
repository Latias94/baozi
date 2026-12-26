use baozi_core::{MetadataMap, MetadataValue};
use baozi_format_usd::UsdImporter;
use baozi_import::{CustomPropertiesOptions, ImportErrorKind, ImportLimits, ImportMode, Importer};

const USDA: &[u8] = include_bytes!("../fixtures/custom_properties.usda");
const USDC: &[u8] = include_bytes!("../fixtures/custom_properties.usdc");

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
        .with_limits(ImportLimits::default().with_max_custom_properties(10));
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
    assert_eq!(
        mesh["primvars:studio:custom"],
        MetadataValue::Array(vec![
            MetadataValue::Float(1.0),
            MetadataValue::Float(2.0),
            MetadataValue::Float(3.0),
        ])
    );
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
fn packed_custom_arrays_preserve_signed_values_and_wide_float_components() {
    let source = br#"#usda 1.0
def Xform "Root" {
    custom int[] narrow = [-2147483648, 2147483647]
    custom int64[] wide = [-9223372036854775808, 9223372036854775807]
    custom float[] rounded = [0.1]
    custom double3[] triples = [(0.1, 2, 3), (0.25, 0.5, 0.75)]
    custom quatf[] rotations = [(1, 2, 3, 4)]
    custom float[] nonfinite = [0, nan]
    custom matrix4d[] matrices = [((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1))]
}
"#;
    let importer = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict);
    let options = importer
        .options()
        .clone()
        .with_option(CustomPropertiesOptions::CaptureAll);
    let scene = importer
        .read_bytes_with("packed.usda", source, &options)
        .unwrap()
        .scene;
    let properties = read_properties(&scene[scene.roots[0]].metadata);
    let array = MetadataValue::Array;
    assert_eq!(
        properties["narrow"],
        array(vec![
            MetadataValue::Int(i64::from(i32::MIN)),
            MetadataValue::Int(i64::from(i32::MAX))
        ])
    );
    assert_eq!(
        properties["wide"],
        array(vec![
            MetadataValue::Int(i64::MIN),
            MetadataValue::Int(i64::MAX)
        ])
    );
    assert_eq!(
        properties["rounded"],
        array(vec![MetadataValue::Float(f64::from(0.1f32))])
    );
    assert_eq!(
        properties["triples"],
        array(vec![
            array(vec![
                MetadataValue::Float(0.1),
                MetadataValue::Float(2.0),
                MetadataValue::Float(3.0)
            ]),
            MetadataValue::Vec3([0.25, 0.5, 0.75]),
        ])
    );
    assert_eq!(
        properties["rotations"],
        array(vec![MetadataValue::Vec4([1.0, 2.0, 3.0, 4.0])])
    );
    assert!(!properties.contains_key("nonfinite"));
    assert!(!properties.contains_key("matrices"));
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
            ImportLimits::default().with_max_custom_properties(3),
            "custom properties",
        ),
        (
            ImportLimits::default().with_max_custom_property_bytes(1),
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
