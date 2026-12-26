use baozi_core::{AuthoredTransform, Axis, CameraProjection, LightKind, LocalAxes, Scene, Vec3};
use baozi_format_fbx::FbxImporter;
use baozi_import::{ImportMode, Importer};

const HEADER: &str = "; FBX 7.4.0 project file\nFBXHeaderExtension: { FBXVersion: 7400 }\n";

const PIVOTS: &str = r#"
Definitions: {
    ObjectType: "Model" {
        PropertyTemplate: "FbxNode" {
            Properties70: {
                P: "Lcl Translation", "Lcl Translation", "", "A", 100,200,300
                P: "Lcl Scaling", "Lcl Scaling", "", "A", 2,3,4
            }
        }
    }
}
Objects: {
    Model: 10, "Model::Pivot", "Null" {
        Properties70: {
            P: "Lcl Translation", "Lcl Translation", "", "A", 1,2,3
            P: "Lcl Rotation", "Lcl Rotation", "", "A", 30,60,20
            P: "RotationOrder", "enum", "", "", 2
            P: "RotationOffset", "Vector3D", "", "", 4,-2,0
            P: "RotationPivot", "Vector3D", "", "", 3,5,1
            P: "PreRotation", "Vector3D", "", "", 5,15,90
            P: "PostRotation", "Vector3D", "", "", 10,25,-15
            P: "ScalingOffset", "Vector3D", "", "", 2,3,4
            P: "ScalingPivot", "Vector3D", "", "", 2,-1,5
            P: "GeometricTranslation", "Vector3D", "", "", 9,-2,8
            P: "GeometricRotation", "Vector3D", "", "", 20,10,50
            P: "GeometricScaling", "Vector3D", "", "", 4,5,6
        }
    }
    Model: 11, "Model::Child", "Null" {
        Properties70: {
            P: "Lcl Translation", "Lcl Translation", "", "A", 2,-1,4
            P: "Lcl Scaling", "Lcl Scaling", "", "A", 1,1,1
        }
    }
    NodeAttribute: 12, "NodeAttribute::PivotCamera", "Camera" {}
}
Connections: {
    C: "OO", 10,0
    C: "OO", 11,10
    C: "OO", 12,10
}
"#;

const CAMERAS: &str = r#"
Definitions: {
    ObjectType: "NodeAttribute" {
        PropertyTemplate: "FbxCamera" {
            Properties70: {
                P: "NearPlane", "Number", "", "", 0.25
                P: "FarPlane", "Number", "", "", 250
                P: "FilmWidth", "Number", "", "", 1.5
                P: "FilmHeight", "Number", "", "", 1.0
                P: "FocalLength", "Number", "", "", 50
                P: "AspectWidth", "Number", "", "", 640
                P: "AspectHeight", "Number", "", "", 320
                P: "GateFit", "enum", "", "", 2
                P: "ApertureMode", "enum", "", "", 3
            }
        }
    }
}
Objects: {
    Model: 10, "Model::Lens", "Camera" {}
    Model: 11, "Model::Ortho", "Camera" {}
    NodeAttribute: 20, "NodeAttribute::Lens", "Camera" {
        Properties70: { P: "NearPlane", "Number", "", "", 0.5 }
    }
    NodeAttribute: 21, "NodeAttribute::Ortho", "Camera" {
        Properties70: {
            P: "CameraProjectionType", "enum", "", "", 1
            P: "OrthoZoom", "Number", "", "", 2
        }
    }
}
Connections: {
    C: "OO", 10,0
    C: "OO", 11,0
    C: "OO", 20,10
    C: "OO", 21,11
}
"#;

const LIGHTS: &str = r#"
Definitions: {
    ObjectType: "NodeAttribute" {
        PropertyTemplate: "FbxLight" {
            Properties70: {
                P: "Intensity", "Number", "", "", 150
                P: "InnerAngle", "Number", "", "", 10
                P: "OuterAngle", "Number", "", "", 30
            }
        }
    }
}
Objects: {
    Model: 10, "Model::Spot", "Light" {}
    Model: 11, "Model::Area", "Light" {}
    NodeAttribute: 20, "NodeAttribute::Spot", "Light" {
        Properties70: {
            P: "Color", "ColorRGB", "", "", 0.25,0.5,0.75
            P: "Intensity", "Number", "", "", 250
            P: "LightType", "enum", "", "", 2
            P: "HotSpot", "Number", "", "", 20
            P: "ConeAngle", "Number", "", "", 60
            P: "DecayType", "enum", "", "", 1
        }
    }
    NodeAttribute: 21, "NodeAttribute::Area", "Light" {
        Properties70: {
            P: "LightType", "enum", "", "", 3
            P: "AreaLightWidth", "Number", "", "", 2
            P: "AreaLightHeight", "Number", "", "", 4
        }
    }
}
Connections: {
    C: "OO", 10,0
    C: "OO", 11,0
    C: "OO", 20,10
    C: "OO", 21,11
}
"#;

const INHERITANCE: &str = r#"
Objects: {
    Model: 10, "Model::Scaled", "Null" {
        Properties70: { P: "Lcl Scaling", "Lcl Scaling", "", "A", 2,3,4 }
    }
    Model: 11, "Model::Middle", "Null" {
        Properties70: {
            P: "InheritType", "enum", "", "", 0
            P: "Lcl Scaling", "Lcl Scaling", "", "A", 1,2,3
        }
    }
    Model: 12, "Model::Child", "Null" {
        Properties70: {
            P: "InheritType", "enum", "", "", 0
            P: "Lcl Rotation", "Lcl Rotation", "", "A", 0,0,35
            P: "Lcl Translation", "Lcl Translation", "", "A", 1,2,3
        }
    }
}
Connections: {
    C: "OO", 10,0
    C: "OO", 11,10
    C: "OO", 12,11
}
"#;

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(FbxImporter).with_mode(mode)
}

fn read(body: &str) -> Scene {
    let input = format!("{HEADER}{body}");
    let report = importer(ImportMode::Strict)
        .read_bytes("hierarchy.fbx", input.as_bytes())
        .unwrap();
    report.scene.validate().unwrap();
    report.scene
}

fn close(actual: f32, expected: f64) {
    assert!(
        (f64::from(actual) - expected).abs() < 3e-5,
        "got {actual}, expected {expected}"
    );
}

fn close_vec(actual: Vec3, expected: [f64; 3]) {
    for (actual, expected) in actual.to_array().into_iter().zip(expected) {
        close(actual, expected);
    }
}

const MODEL_VISIBILITY: &str = r#"
Definitions: {
    ObjectType: "Model" {
        PropertyTemplate: "FbxNode" {
            Properties70: { P: "Visibility", "Visibility", "", "A", 0 }
        }
    }
}
Objects: {
    Model: 10, "Model::HiddenByTemplate", "Null" {}
    Model: 11, "Model::Inherited", "Null" {
        Properties70: { P: "Visibility", "Visibility", "", "A", 0.25 }
    }
    Model: 12, "Model::HiddenByVisibility", "Null" {
        Properties70: {
            P: "Visibility", "Visibility", "", "A", 0.0
            P: "Visibility Inheritance", "Visibility Inheritance", "", "", 0
        }
    }
    Model: 13, "Model::Visible", "Null" {
        Properties70: { P: "Visibility", "Visibility", "", "A", 0.25 }
    }
}
Connections: {
    C: "OO", 10,0
    C: "OO", 11,10
    C: "OO", 12,11
    C: "OO", 13,0
}
"#;

#[test]
fn visibility_uses_the_template_and_hides_descendants() {
    let scene = read(MODEL_VISIBILITY);
    let authored: Vec<_> = scene.nodes.iter().map(|node| node.visible).collect();
    assert_eq!(authored, [false, true, false, true]);
    assert_eq!(
        scene.compute_effective_visibility(),
        [false, false, false, true]
    );
}

#[test]
fn visibility_inheritance_override_reports_an_effectively_hidden_ancestor() {
    let body = MODEL_VISIBILITY.replace(
        r#"P: "Visibility", "Visibility", "", "A", 0.0"#,
        r#"P: "Visibility", "Visibility", "", "A", 1"#,
    );
    let input = format!("{HEADER}{body}");
    let error = importer(ImportMode::Strict)
        .read_bytes("visibility.fbx", input.as_bytes())
        .unwrap_err();
    assert!(
        error.to_string().contains("Visibility Inheritance=0"),
        "{error}"
    );

    let report = importer(ImportMode::Lenient)
        .read_bytes("visibility.fbx", input.as_bytes())
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "fbx.visibility_inheritance");
    assert!(report.diagnostics[0].message.contains("model 12"));
    assert!(report.scene.nodes[2].visible);
    assert_eq!(
        report.scene.compute_effective_visibility(),
        [false, false, false, true]
    );
    report.scene.validate().unwrap();
}

#[test]
fn show_hides_own_mesh_and_light_without_hiding_the_child_model() {
    let scene = read(
        r#"
Definitions: {
    ObjectType: "Model" {
        PropertyTemplate: "FbxNode" {
            Properties70: { P: "Show", "bool", "", "", 0 }
        }
    }
}
Objects: {
    Geometry: 1, "Geometry::Triangle", "Mesh" {
        Vertices: *9 { a: 0,0,0,1,0,0,0,1,0 }
        PolygonVertexIndex: *3 { a: 0,1,-3 }
    }
    Model: 10, "Model::Parent", "Mesh" {}
    Model: 11, "Model::Child", "Mesh" {
        Show: 1
        Properties70: { P: "Visibility Inheritance", "Visibility Inheritance", "", "", 0 }
    }
    NodeAttribute: 12, "NodeAttribute::Light", "Light" {}
    NodeAttribute: 13, "NodeAttribute::Camera", "Camera" {}
}
Connections: {
    C: "OO", 10,0
    C: "OO", 11,10
    C: "OO", 1,10
    C: "OO", 1,11
    C: "OO", 12,10
    C: "OO", 13,10
}
"#,
    );
    let parent = scene.roots[0];
    let hidden = scene.mesh_instances[0].node;
    let child = scene.mesh_instances[1].node;
    assert_eq!(scene[parent].name.as_deref(), Some("Parent"));
    assert_eq!(scene[child].name.as_deref(), Some("Child"));
    assert_eq!(scene[hidden].parent, Some(parent));
    assert_eq!(scene[child].parent, Some(parent));
    assert_eq!(scene[hidden].lights.len(), 1);
    assert_eq!(scene[parent].cameras.len(), 1);
    let visible = scene.compute_effective_visibility();
    assert!(visible[parent.index()]);
    assert!(!visible[hidden.index()]);
    assert!(visible[child.index()]);
}

#[test]
fn hidden_attachment_keeps_the_animated_pivot_mapping() {
    let source = include_str!("../fixtures/animation_linear.fbx");
    let importer = importer(ImportMode::Strict);
    let shown = importer
        .read_bytes("animation.fbx", source.as_bytes())
        .unwrap()
        .scene;
    let hidden = source.replace(
        "            P: \"RotationPivot\"",
        "            P: \"Show\", \"bool\", \"\", \"\", 0\n            P: \"RotationPivot\"",
    );
    let scene = importer
        .read_bytes("hidden-animation.fbx", hidden.as_bytes())
        .unwrap()
        .scene;
    let host = scene.mesh_instances[0].node;
    let model = shown.mesh_instances[0].node;
    assert_eq!(scene[host].parent, Some(model));
    assert_eq!(scene[model].name.as_deref(), Some("Animated"));
    assert!(scene.is_node_visible(model));
    assert!(!scene.is_node_visible(host));
    assert_eq!(scene.animations, shown.animations);
    assert_eq!(
        scene.compute_world_transforms()[host],
        shown.compute_world_transforms()[model]
    );
}

#[test]
fn pivots_and_fixed_axis_order_match_fbx_and_geometric_trs_only_moves_the_attachment() {
    let scene = read(PIVOTS);
    let named = |name| {
        scene
            .nodes_iter()
            .find(|(_, node)| node.name.as_deref() == Some(name))
            .unwrap()
            .0
    };
    let root = named("Pivot");
    let child = named("Child");
    assert!(matches!(
        scene[root].transform,
        AuthoredTransform::Matrix(_)
    ));
    assert!(matches!(
        scene[child].transform,
        AuthoredTransform::Trs { .. }
    ));
    assert_eq!(scene[child].parent, Some(root));
    let (camera, _) = scene
        .nodes_iter()
        .find(|(_, node)| !node.cameras.is_empty())
        .unwrap();
    assert_ne!(root, camera);

    let worlds = scene.compute_world_transforms();
    for (column, expected) in worlds[root].columns.into_iter().zip([
        [-1.584963238, 1.061693645, -0.600581501, 0.0],
        [-1.741175041, -1.515341702, 1.916259117, 0.0],
        [0.749595956, 2.721945182, 2.833570244, 0.0],
        [8.128656989, -4.758376014, -3.599838482, 1.0],
    ]) {
        for (actual, expected) in column.into_iter().zip(expected) {
            close(actual, expected);
        }
    }
    close_vec(
        worlds[child].transform_point3(Vec3::ZERO),
        [9.698289378, 9.768133706, 4.617020377],
    );
    close_vec(
        worlds[camera].transform_point3(Vec3::ZERO),
        [3.343105580, 29.603111653, 9.830971734],
    );
    close_vec(
        worlds[camera].transform_vector3(Vec3::new(1.0, 0.0, 0.0)),
        [-9.788146808, -3.775075161, 2.293650405],
    );
}

#[test]
fn camera_uses_the_effective_film_gate_and_authored_clip_distances() {
    let scene = read(CAMERAS);
    let lens = scene
        .cameras
        .iter()
        .find(|camera| camera.name.as_deref() == Some("Lens"))
        .unwrap();
    assert_eq!(
        lens.local_axes,
        LocalAxes {
            right: Axis::PosZ,
            up: Axis::PosY,
            forward: Axis::PosX
        }
    );
    let CameraProjection::Perspective {
        yfov,
        aspect_ratio,
        znear,
        zfar,
    } = lens.projection
    else {
        panic!("expected perspective projection");
    };
    // A horizontal gate fit keeps 1.5 inches horizontally, deriving 0.75 inches vertically.
    close(yfov, 2.0 * (0.75_f64 * 25.4 / 100.0).atan());
    assert_eq!(aspect_ratio, Some(2.0));
    assert_eq!(znear, 0.5);
    assert_eq!(zfar, Some(250.0));
    let optics = lens.physical_optics.unwrap();
    assert_eq!(optics.focal_length_mm, 50.0);
    close(optics.sensor_width_mm, 38.1);
    close(optics.sensor_height_mm, 25.4);
    let ortho_projection = |scene: &Scene| {
        scene
            .cameras
            .iter()
            .find(|camera| camera.name.as_deref() == Some("Ortho"))
            .unwrap()
            .projection
    };
    let ortho = |xmag, ymag| CameraProjection::Orthographic {
        xmag,
        ymag,
        znear: 0.25,
        zfar: 250.0,
    };
    assert_eq!(ortho_projection(&scene), ortho(30.0, 15.0));
    let blender = format!("Creator: \"Blender (stable FBX IO) - 4.2.0\"\n{CAMERAS}");
    assert_eq!(ortho_projection(&read(&blender)), ortho(1.0, 0.5));
}

#[test]
fn spot_light_preserves_emission_and_converts_full_cone_angles_to_half_angles() {
    let scene = read(LIGHTS);
    let spot = scene
        .lights
        .iter()
        .find(|light| light.name.as_deref() == Some("Spot"))
        .unwrap();
    assert_eq!(
        spot.local_axes,
        LocalAxes {
            right: Axis::PosX,
            up: Axis::NegZ,
            forward: Axis::NegY
        }
    );
    assert_eq!(spot.color, [0.25, 0.5, 0.75]);
    assert_eq!(spot.intensity, 2.5);
    let LightKind::Spot {
        range,
        inner_cone_angle,
        outer_cone_angle,
    } = spot.kind
    else {
        panic!("expected a spot light");
    };
    assert_eq!(range, None);
    close(inner_cone_angle, 10.0_f64.to_radians());
    close(outer_cone_angle, 30.0_f64.to_radians());
    let attenuation = spot.attenuation.unwrap();
    assert_eq!(
        [
            attenuation.constant,
            attenuation.linear,
            attenuation.quadratic
        ],
        [0.0, 1.0, 0.0]
    );
    let area = scene
        .lights
        .iter()
        .find(|light| light.name.as_deref() == Some("Area"))
        .unwrap();
    assert_eq!(
        area.kind,
        LightKind::Area {
            width: 2.0,
            height: 4.0
        }
    );
    assert_eq!(area.intensity, 1.5);
}

#[test]
fn nonstandard_inheritance_compensates_the_parent_basis_and_keeps_translation() {
    let leaf_mode = r#"P: "InheritType", "enum", "", "", 0
            P: "Lcl Rotation""#;
    let ignore_parent = INHERITANCE.replace(leaf_mode, &leaf_mode.replacen(", 0", ", 2", 1));
    for (body, expected_scale) in [
        (INHERITANCE, [2.0, 6.0, 12.0]),
        (&ignore_parent, [2.0, 3.0, 4.0]),
    ] {
        let scene = read(body);
        let child = scene
            .nodes_iter()
            .find(|(_, node)| node.name.as_deref() == Some("Child"))
            .unwrap()
            .0;
        assert!(matches!(
            scene[child].transform,
            AuthoredTransform::Matrix(_)
        ));
        let worlds = scene.compute_world_transforms();
        close_vec(
            worlds[child].transform_point3(Vec3::ZERO),
            [2.0, 12.0, 36.0],
        );
        let (sin, cos) = 35.0_f64.to_radians().sin_cos();
        let [x, y, z] = expected_scale;
        close_vec(
            worlds[child].transform_vector3(Vec3::new(1.0, 0.0, 0.0)),
            [x * cos, x * sin, 0.0],
        );
        close_vec(
            worlds[child].transform_vector3(Vec3::new(0.0, 1.0, 0.0)),
            [-y * sin, y * cos, 0.0],
        );
        close_vec(
            worlds[child].transform_vector3(Vec3::new(0.0, 0.0, 1.0)),
            [0.0, 0.0, z],
        );
    }
}

fn with_animation(body: &str, objects: &str, connections: &str) -> String {
    body.replace("Objects: {", &format!("Objects: {{\n{objects}"))
        .replace("Connections: {", &format!("Connections: {{\n{connections}"))
}

#[test]
fn orphan_curves_leave_pivots_and_inheritance_static() {
    let body = INHERITANCE.replace(
        r#"P: "Lcl Rotation", "Lcl Rotation", "", "A", 0,0,35"#,
        r#"P: "Lcl Rotation", "Lcl Rotation", "", "A", 0,0,35
            P: "RotationPivot", "Vector3D", "", "", 1,2,0"#,
    );
    let body = with_animation(
        &body,
        r#"    AnimationStack: 20, "AnimStack::Empty", "" {}
    AnimationLayer: 21, "AnimLayer::Unattached", "" {}
    AnimationCurveNode: 22, "AnimCurveNode::R", "" {}
    AnimationCurve: 23, "AnimCurve::Z", "" {
        KeyTime: *2 { a: 0,46186158000 }
        KeyValueFloat: *2 { a: 35,45 }
    }"#,
        r#"    C: "OP", 21,20,"Unrelated"
    C: "OO", 22,21
    C: "OP", 23,22,"d|Z"
    C: "OP", 22,12,"Lcl Rotation""#,
    );
    let scene = read(&body);
    assert!(scene.animations.is_empty());
    assert_eq!(scene.nodes.len(), 3);
    let child = scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("Child"))
        .unwrap()
        .0;
    let angle = 35.0_f64.to_radians();
    close_vec(
        scene.compute_world_transforms()[child].transform_vector3(Vec3::new(1.0, 0.0, 0.0)),
        [2.0 * angle.cos(), 2.0 * angle.sin(), 0.0],
    );
}

#[test]
fn reachable_constant_rotation_from_a_template_requires_inheritance_compensation() {
    let body = INHERITANCE.replace(
        "Objects:",
        r#"Definitions: {
    ObjectType: "AnimationCurveNode" {
        PropertyTemplate: "FbxAnimCurveNode" {
            Properties70: { P: "Z", "Number", "", "A", 45 }
        }
    }
}
Objects:"#,
    );
    let body = with_animation(
        &body,
        r#"    AnimationStack: 20, "AnimStack::Constant", "" {}
    AnimationLayer: 21, "AnimLayer::Base", "" {}
    AnimationCurveNode: 22, "AnimCurveNode::R", "" {}"#,
        r#"    C: "OO", 21,20
    C: "OO", 22,21
    C: "OP", 22,11,"Lcl Rotation""#,
    );
    let input = format!("{HEADER}{body}");
    let error = importer(ImportMode::Strict)
        .read_bytes("constant-inherit.fbx", input.as_bytes())
        .unwrap_err();
    assert!(
        error.to_string().contains("FBX model 11 requires dynamic"),
        "{error}"
    );
    let report = importer(ImportMode::Lenient)
        .read_bytes("constant-inherit.fbx", input.as_bytes())
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "fbx.animated_inheritance")
    );
    assert_eq!(report.scene.animations[0].channels.len(), 1);
}

#[test]
fn translation_only_compensation_keeps_descendant_scale_under_a_static_parent() {
    let body = INHERITANCE
        .replace(
            r#"P: "Lcl Scaling", "Lcl Scaling", "", "A", 1,2,3"#,
            r#"P: "Lcl Scaling", "Lcl Scaling", "", "A", 1,2,3
            P: "Visibility", "Visibility", "", "A", 0
            P: "Lcl Rotation", "Lcl Rotation", "", "A", 0,0,30"#,
        )
        .replace(
            r#"P: "InheritType", "enum", "", "", 0
            P: "Lcl Rotation""#,
            r#"P: "InheritType", "enum", "", "", 2
            P: "Lcl Rotation""#,
        );
    let body = with_animation(
        &body,
        r#"    AnimationStack: 20, "AnimStack::Constant", "" {}
    AnimationLayer: 21, "AnimLayer::Base", "" {}
    AnimationCurveNode: 22, "AnimCurveNode::T", "" {
        Properties70: { P: "d|X", "Number", "", "A", 9 }
    }"#,
        r#"    C: "OO", 21,20
    C: "OO", 22,21
    C: "OP", 22,11,"Lcl Translation""#,
    );
    let input = format!("{HEADER}{body}");
    let report = importer(ImportMode::Strict)
        .read_bytes("translation-inherit.fbx", input.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    assert_eq!(scene.animations[0].channels.len(), 1);
    let child = scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("Child"))
        .unwrap()
        .0;
    let middle = scene[child].parent.unwrap();
    assert_eq!(scene[middle].name.as_deref(), Some("Middle"));
    assert!(!scene[middle].visible);
    assert!(scene[scene[middle].parent.unwrap()].visible);
    assert!(!scene.compute_effective_visibility()[child.index()]);
    let angle = 65.0_f64.to_radians();
    close_vec(
        scene.compute_world_transforms()[child].transform_vector3(Vec3::new(1.0, 0.0, 0.0)),
        [2.0 * angle.cos(), 2.0 * angle.sin(), 0.0],
    );
}

#[test]
fn a_collapsed_parent_axis_reports_inheritance_that_cannot_be_compensated() {
    let body = INHERITANCE.replace("2,3,4", "0,3,4");
    let input = format!("{HEADER}{body}");
    let error = importer(ImportMode::Strict)
        .read_bytes("inheritance.fbx", input.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("RrSs"), "{error}");
    let report = importer(ImportMode::Lenient)
        .read_bytes("inheritance.fbx", input.as_bytes())
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "fbx.inherit_type")
    );
}

#[test]
fn malformed_authored_transforms_cannot_fall_back_to_the_template() {
    for value in [r#""bad",2,3"#, "1e100,2,3"] {
        let body = PIVOTS.replace(r#""A", 1,2,3"#, &format!(r#""A", {value}"#));
        let input = format!("{HEADER}{body}");
        let error = importer(ImportMode::Lenient)
            .read_bytes("invalid.fbx", input.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains("Lcl Translation"), "{error}");
    }
}

#[test]
fn camera_offsets_and_cubic_light_decay_are_reported() {
    let shifted_lens = CAMERAS.replace(
        r#"P: "NearPlane", "Number", "", "", 0.5"#,
        r#"P: "NearPlane", "Number", "", "", 0.5
           P: "FilmOffsetX", "Number", "", "", 0.1"#,
    );
    let cubic_light = LIGHTS.replace(
        r#"P: "DecayType", "enum", "", "", 1"#,
        r#"P: "DecayType", "enum", "", "", 3"#,
    );
    for (body, code, property) in [
        (shifted_lens, "fbx.camera_gate", "FilmOffsetX"),
        (cubic_light, "fbx.light_decay", "DecayType"),
    ] {
        let input = format!("{HEADER}{body}");
        let error = importer(ImportMode::Strict)
            .read_bytes("optional.fbx", input.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains(property), "{error}");
        let report = importer(ImportMode::Lenient)
            .read_bytes("optional.fbx", input.as_bytes())
            .unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code)
        );
        if code == "fbx.light_decay" {
            let spot = report
                .scene
                .lights
                .iter()
                .find(|light| matches!(light.kind, LightKind::Spot { .. }))
                .unwrap();
            let attenuation = spot.attenuation.unwrap();
            assert_eq!(
                [
                    attenuation.constant,
                    attenuation.linear,
                    attenuation.quadratic
                ],
                [0.0, 0.0, 1.0]
            );
        }
        report.scene.validate().unwrap();
    }
}
