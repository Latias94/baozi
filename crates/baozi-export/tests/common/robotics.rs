use std::{
    cell::Cell,
    sync::atomic::{AtomicUsize, Ordering},
};

use baozi_core::{
    AuthoredTransform, Axis, CollisionRole, JointLimits, KinematicJoint, KinematicJointKind,
    LogicalMesh, Mat4, Material, Node, PbrMetallicRoughness, PhysicsMaterial, Primitive, Quat,
    RigidBodyKind, RigidBodyPhysics, Scene, SceneSpace, TopologyKind, Vec3,
};
use baozi_export::{
    CancellationToken, ExportErrorKind, ExportedAssets, Exporter, util::is_portable_sidecar,
};

pub fn named_node(name: &str) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node
}

fn dynamic_body() -> RigidBodyPhysics {
    RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        2.5,
        [0.25, 0.5, 0.75],
        [4.0, 5.0, 6.0, 0.25, -0.5, 0.75],
    )
}

fn tetrahedron(size: f64) -> Primitive {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f64, 0.0, 0.0],
            [2.0 * size, 0.0, 0.0],
            [0.0, 3.0 * size, 0.0],
            [0.0, 0.0, 4.0 * size],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3]);
    primitive
}

pub fn robot(units: f64) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace {
        unit_scale_to_meters: Some(units),
        ..SceneSpace::GLTF
    };
    scene.name = Some("Arm & <fixture> \"x\" 'y'".into());
    let red = scene.add_material(Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [1.0, 0.25, 0.0, 0.5],
        ..PbrMetallicRoughness::default()
    }));
    let mut rubber = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.0, 0.5, 0.75, 1.0],
        ..PbrMetallicRoughness::default()
    });
    let mut physics = PhysicsMaterial::default();
    physics.static_friction = Some(0.9);
    physics.dynamic_friction = Some(0.7);
    physics.density_kg_m3 = Some(1200.0);
    rubber.physics = Some(physics);
    let rubber = scene.add_material(rubber);

    let base = scene.add_root_node(named_node("base"));
    let base_mesh = scene.add_mesh(LogicalMesh::new(vec![tetrahedron(1.0)]));
    scene.add_mesh_instance(base, base_mesh).unwrap();

    let mut arm = named_node("arm");
    arm.transform = AuthoredTransform::Trs {
        translation: Vec3::new(1.0, 2.0, 3.0),
        rotation: Quat::from_xyzw(0.0, 1.0, 0.0, 1.0),
        scale: Vec3::ONE,
    };
    arm.rigid_body = Some(dynamic_body());
    let mut hinge = KinematicJoint::new("shoulder", KinematicJointKind::Revolute, [0.0, 0.6, 0.8]);
    hinge.limits = Some(JointLimits::new(-0.5, 1.25));
    hinge.damping = Some(0.125);
    hinge.friction = Some(0.25);
    arm.joint = Some(hinge);
    let arm = scene.add_child_node(base, arm).unwrap();

    let mut visual = tetrahedron(1.0);
    visual.material = Some(red);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![visual]));
    scene.add_mesh_instance(arm, mesh).unwrap();

    let mut second_visual = tetrahedron(1.0);
    second_visual.material = Some(rubber);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![second_visual]));
    let placement = scene.add_mesh_instance(arm, mesh).unwrap();
    scene[placement].instance_transforms = Some(vec![AuthoredTransform::Trs {
        translation: Vec3::new(1.0, 2.0, 3.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }]);

    let mut proxy = tetrahedron(0.5);
    proxy.material = Some(rubber);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![proxy]));
    let placement = scene.add_mesh_instance(arm, mesh).unwrap();
    scene[placement].collision_role = CollisionRole::Collision;

    let mut slider = named_node("slider");
    slider.transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [0.0, 1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [-2.0, 1.0, 4.0, 1.0],
    ]));
    slider.rigid_body = Some(dynamic_body());
    let mut slide =
        KinematicJoint::new("extension", KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
    let mut limits = JointLimits::new(-2.0, 4.0);
    limits.effort = Some(20.0);
    limits.velocity = Some(8.0);
    slide.limits = Some(limits);
    slider.joint = Some(slide);
    let slider = scene.add_child_node(arm, slider).unwrap();
    let placement = scene.add_mesh_instance(slider, mesh).unwrap();
    scene[placement].collision_role = CollisionRole::VisualAndCollision;

    let mut tool = named_node("tool");
    tool.joint = Some(KinematicJoint::new(
        "mount",
        KinematicJointKind::Fixed,
        [0.0; 3],
    ));
    scene.add_child_node(slider, tool).unwrap();

    let mut rotor = named_node("rotor");
    rotor.rigid_body = Some(dynamic_body());
    rotor.joint = Some(KinematicJoint::new(
        "spin",
        KinematicJointKind::Continuous,
        [0.0, 0.0, 1.0],
    ));
    scene.add_child_node(arm, rotor).unwrap();
    scene.add_child_node(base, named_node("sensor")).unwrap();
    scene.validate().unwrap();
    scene
}

pub fn text(assets: &ExportedAssets) -> &str {
    std::str::from_utf8(&assets.primary).unwrap()
}

pub fn find<'a>(xml: &'a str, start: &str) -> &'a str {
    xml.lines()
        .find(|line| line.trim_start().starts_with(start))
        .unwrap_or_else(|| panic!("missing {start:?} in {xml}"))
}

pub fn attr<'a>(element: &'a str, name: &str) -> &'a str {
    element
        .split_once(&format!(" {name}=\""))
        .unwrap_or_else(|| panic!("missing {name} in {element}"))
        .1
        .split_once('"')
        .unwrap()
        .0
}

pub fn values<const N: usize>(element: &str, name: &str) -> [f64; N] {
    attr(element, name)
        .split_ascii_whitespace()
        .map(|value| value.parse::<f64>().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

pub fn assert_close<const N: usize>(actual: [f64; N], expected: [f64; N]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!(
            (a - b).abs() <= 1e-10 * b.abs().max(1.0),
            "actual {actual:?}, expected {expected:?}"
        );
    }
}

pub fn assert_sidecars(assets: &ExportedAssets, units: f64, reference: &str) {
    let names: Vec<_> = assets
        .sidecars
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "robot_base_visual.stl",
            "robot_base_collision.stl",
            "robot_arm_visual_1.stl",
            "robot_arm_visual_2.stl",
            "robot_arm_collision.stl",
            "robot_slider_visual.stl",
            "robot_slider_collision.stl",
        ]
    );
    for (filename, bytes) in &assets.sidecars {
        assert!(is_portable_sidecar(filename));
        assert!(!filename.contains(['/', '\\']));
        assert_eq!(
            text(assets)
                .matches(&format!("{reference}=\"{filename}\""))
                .count(),
            1
        );
        assert_eq!(bytes.len(), 84 + 4 * 50);
        assert_eq!(u32::from_le_bytes(bytes[80..84].try_into().unwrap()), 4);
    }
    assert_eq!(assets.sidecars[0].1, assets.sidecars[1].1);
    assert_eq!(assets.sidecars[5].1, assets.sidecars[6].1);
    let u = units as f32;
    assert_eq!(
        first_facet(&assets.sidecars[2].1),
        [
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 3.0 * u],
            [-2.0 * u, 0.0, 0.0]
        ]
    );
    assert_eq!(
        first_facet(&assets.sidecars[3].1),
        [
            [0.0, -1.0, 0.0],
            [-u, 3.0 * u, 2.0 * u],
            [-u, 3.0 * u, 5.0 * u],
            [-3.0 * u, 3.0 * u, 2.0 * u]
        ]
    );
    assert_eq!(
        first_facet(&assets.sidecars[4].1),
        [
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.5 * u],
            [-u, 0.0, 0.0]
        ]
    );
}

fn first_facet(bytes: &[u8]) -> [[f32; 3]; 4] {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| {
            let start = 84 + 12 * row + 4 * column;
            f32::from_le_bytes(bytes[start..start + 4].try_into().unwrap())
        })
    })
}

pub fn assert_reflected_geometry(assets: &ExportedAssets) {
    let bytes = &assets
        .sidecars
        .iter()
        .find(|(name, _)| name == "robot_arm_visual_1.stl")
        .unwrap()
        .1;
    assert_eq!(
        first_facet(bytes),
        [
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 0.0, 3.0]
        ]
    );
}

pub fn assert_invalid_inputs(filename: &str) {
    let exporter = Exporter::default();
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    for space in [
        SceneSpace::default(),
        SceneSpace {
            up_axis: None,
            ..SceneSpace::GLTF
        },
        SceneSpace {
            front_axis: None,
            ..SceneSpace::GLTF
        },
        SceneSpace {
            handedness: None,
            ..SceneSpace::GLTF
        },
        SceneSpace {
            unit_scale_to_meters: None,
            ..SceneSpace::GLTF
        },
    ] {
        scene.space = space;
        let error = exporter.export_to_bytes(filename, &scene).unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::InvalidData(message) if message == "robotics export requires an explicit SceneSpace (up_axis, front_axis, handedness, unit_scale_to_meters)")
        );
    }
    scene.space = SceneSpace {
        up_axis: Some(Axis::PosZ),
        ..SceneSpace::GLTF
    };
    assert!(matches!(
        exporter
            .export_to_bytes(filename, &scene)
            .unwrap_err()
            .kind(),
        ExportErrorKind::Validation(_)
    ));
    scene.space = SceneSpace::GLTF;
    for transform in [
        Mat4::from_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::new(1.0, 2.0, 1.0)),
        Mat4::from_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::new(1.0, 0.0, 1.0)),
        Mat4::from_trs(Vec3::ZERO, Quat::IDENTITY, Vec3::new(-1.0, 1.0, 1.0)),
        Mat4::from_cols_array_2d([
            [1.0, 0.0, 0.0, 0.0],
            [0.25, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]),
    ] {
        scene[root].transform = AuthoredTransform::Matrix(transform);
        assert!(
            matches!(exporter.export_to_bytes(filename, &scene).unwrap_err().kind(), ExportErrorKind::InvalidData(message) if message.contains("requires a rigid transform"))
        );
    }
    scene[root].transform = AuthoredTransform::IDENTITY;
    let child = scene.add_child_node(root, Node::new()).unwrap();
    scene[root].children.push(child);
    assert!(matches!(
        exporter
            .export_to_bytes(filename, &scene)
            .unwrap_err()
            .kind(),
        ExportErrorKind::Validation(_)
    ));
}

pub fn assert_cancellation(filename: &str) {
    let scene = robot(1.0);
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let error = Exporter::default()
        .with_cancellation(cancelled)
        .export_to_memory(filename, &scene)
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));

    let token = CancellationToken::new();
    let callback_token = token.clone();
    let calls = AtomicUsize::new(0);
    let exporter = Exporter::default()
        .with_cancellation(token)
        .with_progress(move |event| {
            if event.stage == "encode"
                && event.fraction.is_none()
                && calls.fetch_add(1, Ordering::Relaxed) == 2
            {
                callback_token.cancel();
            }
        });
    let published = Cell::new(0);
    let error = exporter
        .export_to_sink(filename, &scene, |_: &str, _: &[u8]| {
            published.set(published.get() + 1);
            Ok(())
        })
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    assert_eq!(published.get(), 0);
    assert_eq!(
        Exporter::default()
            .export_to_bytes(filename, &scene)
            .unwrap_err()
            .code(),
        "export.sidecars"
    );
}

pub fn duplicate_names() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let root = scene.add_root_node(named_node("base & /"));
    let mut first = named_node("arm?");
    first.joint = Some(KinematicJoint::new(
        "joint/",
        KinematicJointKind::Continuous,
        [1.0, 0.0, 0.0],
    ));
    let first = scene.add_child_node(root, first).unwrap();
    let mut second = named_node("ARM*");
    second.joint = Some(KinematicJoint::new(
        "joint?",
        KinematicJointKind::Continuous,
        [1.0, 0.0, 0.0],
    ));
    let second = scene.add_child_node(root, second).unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![tetrahedron(1.0)]));
    scene.add_mesh_instance(first, mesh).unwrap();
    scene.add_mesh_instance(second, mesh).unwrap();
    scene
}

pub fn assert_unique_sidecars(assets: &ExportedAssets) {
    let names: Vec<_> = assets
        .sidecars
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "robot_arm__visual.stl",
            "robot_arm__collision.stl",
            "robot_ARM__2_visual.stl",
            "robot_ARM__2_collision.stl"
        ]
    );
    assert!(names.iter().all(|name| is_portable_sidecar(name)));
}

pub fn assert_long_sidecar_names(extension: &str, reference: &str) {
    let mut scene = duplicate_names();
    for (index, node) in scene.nodes.iter_mut().enumerate() {
        node.name = Some(format!("{}_{index}", "a".repeat(60)));
    }
    let filename = format!("{}.{extension}", "s".repeat(120));
    let (assets, _) = Exporter::default()
        .export_to_memory(&filename, &scene)
        .unwrap();
    let names: std::collections::HashSet<_> = assets
        .sidecars
        .iter()
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect();
    assert_eq!(names.len(), 4);
    for (name, _) in &assets.sidecars {
        assert!(is_portable_sidecar(name));
        assert_eq!(
            text(&assets)
                .matches(&format!("{reference}=\"{name}\""))
                .count(),
            1
        );
    }
}
