use baozi_core::{Axis, FrontFaceWinding, Handedness, TopologyKind, Vec3};
use baozi_format_fbx::FbxImporter;
use baozi_import::{FormatRegistry, ImportErrorKind, ImportLimits, ImportMode, Importer};

const TRIANGLE: &str = r#"; FBX 7.4.0 project file
FBXHeaderExtension:  {
    FBXVersion: 7400
}
GlobalSettings: {
    Properties70: {
        P: "UpAxis", "int", "Integer", "", 2
        P: "FrontAxis", "int", "Integer", "", 1
        P: "CoordAxis", "int", "Integer", "", 0
        P: "UnitScaleFactor", "double", "Number", "", 50
    }
}
Objects: {
    Geometry: 17, "Geometry::Triangle", "Mesh" {
        Vertices: *9 { a: 0,0,0,1,0,0,0,1,0 }
        PolygonVertexIndex: *3 { a: 0,1,-3 }
    }
    Model: 31, "Model::Parent", "Mesh" {
        Properties70: {
            P: "Lcl Translation", "Lcl Translation", "", "A", 2,0,0
            P: "GeometricTranslation", "Vector3D", "", "A", 3,0,0
        }
    }
    Model: 32, "Model::Child", "Null" {
        Properties70: {
            P: "Lcl Translation", "Lcl Translation", "", "A", 0,1,0
        }
    }
}
Connections: {
    C: "OO", 31,0
    C: "OO", 32,31
    C: "OO", 17,31
}
"#;

fn importer() -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(FbxImporter).unwrap();
    Importer::new(registry).with_mode(ImportMode::Strict)
}

#[test]
fn geometric_transform_moves_the_mesh_without_moving_children() {
    let report = importer()
        .read_bytes("triangle.fbx", TRIANGLE.as_bytes())
        .unwrap();
    let scene = report.scene;
    assert_eq!(scene.space.up_axis, Some(Axis::PosZ));
    assert_eq!(scene.space.front_axis, Some(Axis::PosY));
    assert_eq!(scene.space.handedness, Some(Handedness::LeftHanded));
    assert_eq!(
        scene.space.front_face_winding,
        Some(FrontFaceWinding::Clockwise)
    );
    assert_eq!(scene.space.unit_scale_to_meters, Some(0.5));
    let worlds = scene.compute_world_transforms();
    let child = scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("Child"))
        .unwrap()
        .0;
    assert_eq!(
        worlds[child].transform_point3(Vec3::ZERO),
        Vec3::new(2.0, 1.0, 0.0)
    );
    let draw = &scene.mesh_instances[0];
    assert_eq!(
        worlds[draw.node].transform_point3(Vec3::ZERO),
        Vec3::new(5.0, 0.0, 0.0)
    );
    let primitive = &scene[draw.mesh].primitives[0];
    assert_eq!(primitive.topology, TopologyKind::Triangles);
    assert!(primitive.positions.as_f64().is_some());
}

#[test]
fn rejects_model_cycles_and_limits_synthetic_geometric_nodes() {
    let source = TRIANGLE.replace("31,0", "31,32");
    let error = importer()
        .read_bytes("cycle.fbx", source.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("cycle"), "{error}");

    let error = importer()
        .with_limits(ImportLimits {
            max_nodes: 2,
            ..ImportLimits::default()
        })
        .read_bytes("limited.fbx", TRIANGLE.as_bytes())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "nodes",
            ..
        }
    ));
}

#[test]
fn discovers_texture_paths_only_within_the_asset_io_namespace() {
    let source = TRIANGLE.replace(
        "Objects: {",
        r#"Objects: {
        Video: 42, "Video::Portable", "Clip" {
            RelativeFilename: "images\base.png"
            Filename: "D:\Artist\base.png"
        }
        Video: 43, "Video::Absolute", "Clip" {
            Filename: "D:\Artist\other.png"
        }
    "#,
    );
    let deps = importer()
        .list_dependencies_bytes("assets/mesh.fbx", source.as_bytes())
        .unwrap();
    assert_eq!(deps.len(), 2);
    let relative = deps
        .iter()
        .find(|dependency| dependency.reference.contains("base.png"))
        .unwrap();
    assert_eq!(
        relative.resolved.as_ref().unwrap().as_str(),
        "assets/images/base.png"
    );
    let absolute = deps
        .iter()
        .find(|dependency| dependency.reference.contains("other.png"))
        .unwrap();
    assert!(absolute.resolved.is_none());
}

#[test]
fn animated_scale_inheritance_is_checked_when_rest_scales_are_identity() {
    let source = include_str!("fixtures/animation_linear.fbx")
        .replace(
            "    AnimationStack:",
            r#"
    Model: 12, "Model::Unscaled", "Null" {
        Properties70: { P: "InheritType", "enum", "", "", 2 }
    }
    AnimationStack:"#,
        )
        .replace(
            "    C: \"OO\", 10,11",
            "    C: \"OO\", 10,11\n    C: \"OO\", 12,11",
        )
        .replace(
            "\"Lcl Translation\"\n    C: \"OP\", 23",
            "\"Lcl Scaling\"\n    C: \"OP\", 23",
        );
    let error = importer()
        .read_bytes("scaled.fbx", source.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("scale inheritance"), "{error}");
    let report = importer()
        .with_mode(ImportMode::Lenient)
        .read_bytes("scaled.fbx", source.as_bytes())
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|warning| warning.code == "fbx.animated_inheritance")
    );
}
