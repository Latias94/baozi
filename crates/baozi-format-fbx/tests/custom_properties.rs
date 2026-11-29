use baozi_core::{MetadataMap, MetadataValue, Vec3};
use baozi_format_fbx::FbxImporter;
use baozi_import::{
    CancellationToken, CustomPropertiesOptions, ImportErrorKind, ImportLimits, ImportMode, Importer,
};

const SOURCE: &str = r#"; FBX 7.7.0 project file
FBXHeaderExtension: { FBXVersion: 7700 }
Definitions: {
    ObjectType: "Model" {
        PropertyTemplate: "FbxNode" {
            Properties70: { P: "studio.template", "Bool", "", "U", 1 }
        }
    }
}
Objects: {
    Model: 1, "Model::Triangle", "Mesh" {
        Properties70: {
            P: "Lcl Translation", "Lcl Translation", "", "A", 3,0,0
            P: "studio.enabled", "Bool", "", "A+U", 1
            P: "studio.count", "Integer", "", "A+U", -2,-10,10
            P: "studio.mode", "Enum", "", "A+U", 1,"Low~High"
            P: "studio.ratio", "Number", "", "A+U", 0.125,0,1
            P: "Studio.note", "KString", "", "U", "Keep the casing"
            P: "studio.builtin", "KString", "", "A", "U"
        }
    }
    Material: 2, "Material::Paint", "Lambert" {
        Properties70: {
            P: "studio.label", "KString", "", "U", "表面 &quot;oak&quot;"
            P: "studio.color", "ColorRGB", "Color", "U", 0.5,0.25,1
            P: "studio.tint", "ColorAndAlpha", "", "U", 0.5,0.25,1,0.75
            P: "studio.broken_tint", "ColorAndAlpha", "", "U", 0.5,0.25
        }
    }
    Geometry: 3, "Geometry::Triangle", "Mesh" {
        Vertices: *9 { a: 0,0,0,1,0,0,0,1,0 }
        PolygonVertexIndex: *3 { a: 0,1,-3 }
        Properties70: {
            P: "studio.vector", "Vector", "", "A+U", 0.1,0.2,-0.25
        }
    }
}
Connections: {
    C: "OO", 1,0
    C: "OO", 2,1
    C: "OO", 3,1
}
"#;

fn importer() -> Importer {
    Importer::default()
        .with_format(FbxImporter)
        .with_mode(ImportMode::Strict)
}

fn user_properties(metadata: &MetadataMap) -> &MetadataMap {
    let Some(MetadataValue::Map(properties)) = metadata.get("fbx.user_properties") else {
        panic!("missing FBX user properties in {metadata:?}");
    };
    properties
}

#[test]
fn captures_typed_authored_properties_on_their_projected_entities() {
    use MetadataValue::{Array, Bool, Float, Int, String, Vec3 as Vector, Vec4};

    let scene = importer()
        .with_option(CustomPropertiesOptions::CaptureAll)
        .read_bytes("triangle.fbx", SOURCE.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(
        scene.nodes[0]
            .transform
            .to_matrix()
            .transform_point3(Vec3::ZERO),
        Vec3::new(3.0, 0.0, 0.0)
    );
    assert_eq!(
        user_properties(&scene.nodes[0].metadata),
        &MetadataMap::from([
            ("studio.enabled".into(), Bool(true)),
            ("studio.count".into(), Int(-2)),
            ("studio.mode".into(), Int(1)),
            ("studio.ratio".into(), Float(0.125)),
            ("Studio.note".into(), String("Keep the casing".into())),
        ])
    );
    assert_eq!(
        user_properties(&scene.materials[0].metadata),
        &MetadataMap::from([
            ("studio.label".into(), String("表面 \"oak\"".into())),
            ("studio.color".into(), Vector([0.5, 0.25, 1.0])),
            ("studio.tint".into(), Vec4([0.5, 0.25, 1.0, 0.75])),
        ])
    );
    assert_eq!(
        user_properties(&scene.meshes[0].metadata),
        &MetadataMap::from([(
            "studio.vector".into(),
            Array(vec![Float(0.1), Float(0.2), Float(-0.25)]),
        )])
    );
    assert!(scene.meshes[0].primitives[0].metadata.is_empty());
}

#[test]
fn default_and_explicit_disabled_skip_capture_and_allowlist_matches_source_names() {
    let disabled_limits = ImportLimits {
        max_custom_properties: 0,
        max_custom_property_bytes: 0,
        ..ImportLimits::default()
    };
    let baseline = importer();
    let disabled = importer().with_option(CustomPropertiesOptions::Disabled);
    let empty = importer().with_option(CustomPropertiesOptions::PrefixAllowlist(Vec::new()));
    for reader in [baseline, disabled, empty] {
        let scene = reader
            .with_limits(disabled_limits)
            .read_bytes("triangle.fbx", SOURCE.as_bytes())
            .unwrap()
            .scene;
        assert!(scene.nodes[0].metadata.is_empty());
        assert!(scene.materials[0].metadata.is_empty());
        assert!(scene.meshes[0].metadata.is_empty());
    }

    let scene = importer()
        .with_option(CustomPropertiesOptions::PrefixAllowlist(vec![
            "studio.e".into(),
            "studio.l".into(),
            "studio.n".into(),
        ]))
        .with_limits(ImportLimits {
            max_custom_properties: 2,
            ..ImportLimits::default()
        })
        .read_bytes("triangle.fbx", SOURCE.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(
        user_properties(&scene.nodes[0].metadata),
        &MetadataMap::from([("studio.enabled".into(), MetadataValue::Bool(true))])
    );
    assert_eq!(
        user_properties(&scene.materials[0].metadata),
        &MetadataMap::from([(
            "studio.label".into(),
            MetadataValue::String("表面 \"oak\"".into()),
        )])
    );
    assert!(scene.meshes[0].metadata.is_empty());
}

#[test]
fn lenient_import_enforces_shared_entry_and_byte_caps() {
    let reader = || {
        importer().with_mode(ImportMode::Lenient).with_option(
            CustomPropertiesOptions::PrefixAllowlist(vec![
                "studio.enabled".into(),
                "studio.label".into(),
                "studio.vector".into(),
            ]),
        )
    };
    let count_error = reader()
        .with_limits(ImportLimits {
            max_custom_properties: 2,
            ..ImportLimits::default()
        })
        .read_bytes("entry-cap.fbx", SOURCE.as_bytes())
        .unwrap_err();
    assert!(matches!(
        count_error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "custom properties",
            actual: 3,
            maximum: 2
        }
    ));

    let entry = std::mem::size_of::<(String, MetadataValue)>();
    let namespace = "fbx.user_properties".len() + entry;
    let total = 3 * (namespace + entry)
        + "studio.enabled".len()
        + "studio.label".len()
        + "表面 \"oak\"".len()
        + "studio.vector".len()
        + 3 * std::mem::size_of::<MetadataValue>();
    let total = total as u64;
    let byte_error = reader()
        .with_limits(ImportLimits {
            max_custom_property_bytes: total - 1,
            ..ImportLimits::default()
        })
        .read_bytes("byte-cap.fbx", SOURCE.as_bytes())
        .unwrap_err();
    assert!(matches!(
        byte_error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "custom property bytes",
            actual,
            maximum
        } if *actual == total && *maximum == total - 1
    ));
    reader()
        .with_limits(ImportLimits {
            max_custom_properties: 3,
            max_custom_property_bytes: total,
            ..ImportLimits::default()
        })
        .read_bytes("at-cap.fbx", SOURCE.as_bytes())
        .unwrap();
}

#[test]
fn cancellation_at_parse_is_fatal_with_capture_enabled() {
    let token = CancellationToken::new();
    let cancel = token.clone();
    let error = importer()
        .with_mode(ImportMode::Lenient)
        .with_option(CustomPropertiesOptions::CaptureAll)
        .with_cancellation(token)
        .with_progress(move |event| {
            if event.stage == "parse" {
                cancel.cancel();
            }
        })
        .read_bytes("cancelled.fbx", SOURCE.as_bytes())
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}

#[test]
fn captures_only_the_final_authored_row_for_each_name() {
    let source = r#"; FBX 7.4.0 project file
Objects: {
    Model: 1, "Model::Node", "Null" {
        Properties70: {
            P: "old_user", "KString", "", "U", "overridden"
            P: "kept", "int", "Integer", "A", 2
            P: "kept", "int", "Integer", "U", -4
            P: "kept", "int", "Integer", "U", 9007199254740993
            P: "old_user", "KString", "", "", "ordinary"
        }
        Properties60: { Property: "old_table", "KString", "U", "legacy" }
    }
}"#;
    let scene = importer()
        .with_option(CustomPropertiesOptions::CaptureAll)
        .with_limits(ImportLimits {
            max_custom_properties: 1,
            ..ImportLimits::default()
        })
        .read_bytes("overrides.fbx", source.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(
        user_properties(&scene.nodes[0].metadata),
        &MetadataMap::from([("kept".into(), MetadataValue::Int(9_007_199_254_740_993))])
    );
}

#[test]
fn animated_pivot_keeps_the_property_on_the_named_model_node() {
    let source = include_str!("fixtures/animation_linear.fbx").replace(
        "            P: \"RotationPivot\"",
        "            P: \"studio.tag\", \"KString\", \"\", \"U\", \"animated\"\n            P: \"RotationPivot\"",
    );
    let scene = importer()
        .with_option(CustomPropertiesOptions::CaptureAll)
        .read_bytes("animated.fbx", source.as_bytes())
        .unwrap()
        .scene;
    let model = &scene[scene.mesh_instances[0].node];
    assert_eq!(model.name.as_deref(), Some("Animated"));
    assert_eq!(
        user_properties(&model.metadata)["studio.tag"],
        MetadataValue::String("animated".into())
    );
    assert!(scene[scene.roots[0]].metadata.is_empty());
}

#[test]
fn properties_are_charged_once_per_materialized_mesh_variant() {
    let source = SOURCE
        .replace(
            "Objects: {",
            r#"Objects: {
    Model: 4, "Model::Shared", "Mesh" {}
    Model: 5, "Model::Override", "Mesh" {}
    Material: 6, "Material::Override", "Lambert" {}"#,
        )
        .replace(
            "Connections: {",
            r#"Connections: {
    C: "OO", 2,4
    C: "OO", 3,4
    C: "OO", 6,5
    C: "OO", 3,5"#,
        );
    let reader = || {
        importer().with_option(CustomPropertiesOptions::PrefixAllowlist(vec![
            "studio.vector".into(),
        ]))
    };
    let error = reader()
        .with_limits(ImportLimits {
            max_custom_properties: 1,
            ..ImportLimits::default()
        })
        .read_bytes("variants.fbx", source.as_bytes())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "custom properties",
            actual: 2,
            maximum: 1
        }
    ));
    let scene = reader()
        .with_limits(ImportLimits {
            max_custom_properties: 2,
            ..ImportLimits::default()
        })
        .read_bytes("variants.fbx", source.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(scene.mesh_instances.len(), 3);
    assert_eq!(scene.meshes.len(), 2);
    for mesh in &scene.meshes {
        assert!(user_properties(&mesh.metadata).contains_key("studio.vector"));
    }
}
