use std::{
    cell::Cell,
    sync::atomic::{AtomicUsize, Ordering},
};

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AuthoredTransform, Axis, CollisionRole, JointLimits, KinematicJoint, KinematicJointKind,
    LogicalMesh, Mat4, Material, MetadataValue, MorphDelta, MorphTargetDeltas, MorphTargetInfo,
    Node, PbrMetallicRoughness, PhysicsMaterial, Primitive, Quat, RigidBodyKind, RigidBodyPhysics,
    Scene, SceneSpace, TopologyKind, Vec3,
};
use baozi_export::{
    CancellationToken, ExportErrorKind, ExportMode, ExportedAssets, Exporter,
    util::is_portable_sidecar,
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

pub fn tetrahedron(size: f64) -> Primitive {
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
    scene[base].rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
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

pub fn rigid_visual_descendants(attachment: bool) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let mut base = named_node("base");
    base.rigid_body = Some(dynamic_body());
    let base = scene.add_root_node(base);
    let owner = if attachment {
        let mut proxy = named_node("proxy");
        proxy.metadata.insert(
            "urdf.geometry.kind".into(),
            MetadataValue::String("collision".into()),
        );
        scene.add_child_node(base, proxy).unwrap()
    } else {
        base
    };
    let collision = scene.add_mesh(LogicalMesh::new(vec![tetrahedron(0.5)]));
    let proxy = scene.add_mesh_instance(owner, collision).unwrap();
    scene[proxy].collision_role = CollisionRole::Collision;

    let mut physics = PhysicsMaterial::default();
    physics.density_kg_m3 = Some(1200.0);
    let mut material = Material::default();
    material.physics = Some(physics);
    let material = scene.add_material(material);
    let mut primitive = tetrahedron(1.0);
    primitive.material = Some(material);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let armor = scene.add_child_node(base, named_node("armor")).unwrap();
    let mut pivot = Node::new();
    pivot.transform_pivot = true;
    let pivot = scene.add_child_node(armor, pivot).unwrap();
    let cap = scene.add_child_node(pivot, named_node("cap")).unwrap();
    let mut neighbor = named_node("neighbor");
    neighbor.rigid_body = Some(dynamic_body());
    let neighbor = scene.add_child_node(armor, neighbor).unwrap();
    let mut mount = named_node("mount");
    mount.joint = Some(KinematicJoint::new(
        "fixed",
        KinematicJointKind::Fixed,
        [0.0; 3],
    ));
    let mount = scene.add_child_node(armor, mount).unwrap();
    for node in [armor, cap, neighbor, mount] {
        scene.add_mesh_instance(node, mesh).unwrap();
    }
    scene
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

fn sidecar_name(assets: &ExportedAssets, name: &str) -> String {
    let (_, format) = assets.primary_name.rsplit_once('.').unwrap();
    format!("{format}_{name}")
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
        .map(|name| sidecar_name(assets, name))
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
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 3.0 * u],
            [2.0 * u, 0.0, 0.0]
        ]
    );
    assert_eq!(
        first_facet(&assets.sidecars[3].1),
        [
            [0.0, 1.0, 0.0],
            [u, -3.0 * u, 2.0 * u],
            [u, -3.0 * u, 5.0 * u],
            [3.0 * u, -3.0 * u, 2.0 * u]
        ]
    );
    assert_eq!(
        first_facet(&assets.sidecars[4].1),
        [
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.5 * u],
            [u, 0.0, 0.0]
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
    let filename = sidecar_name(assets, "robot_arm_visual_1.stl");
    let bytes = &assets
        .sidecars
        .iter()
        .find(|(name, _)| name == &filename)
        .unwrap()
        .1;
    assert_eq!(
        first_facet(bytes),
        [
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [-2.0, 0.0, 0.0],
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
    let root = scene.add_root_node(named_node("base & / <fixture>"));
    scene[root].rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let mut first = named_node("arm?");
    first.rigid_body = Some(dynamic_body());
    first.joint = Some(KinematicJoint::new(
        "joint/ & \"轴\"",
        KinematicJointKind::Continuous,
        [1.0, 0.0, 0.0],
    ));
    let first = scene.add_child_node(root, first).unwrap();
    let mut second = named_node("ARM*");
    second.rigid_body = Some(dynamic_body());
    second.joint = Some(KinematicJoint::new(
        "joint?",
        KinematicJointKind::Continuous,
        [1.0, 0.0, 0.0],
    ));
    let second = scene.add_child_node(root, second).unwrap();
    let mut mesh = LogicalMesh::new(vec![tetrahedron(1.0)]);
    mesh.name = Some("mesh & \"fixture\" / 轴".into());
    let mesh = scene.add_mesh(mesh);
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
            "robot_ARM__visual_2.stl",
            "robot_ARM__collision_2.stl"
        ]
        .map(|name| sidecar_name(assets, name))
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

pub fn assert_explicit_sidecar_winding(filename: &str) {
    let mut scene = Scene::new();
    scene.space = SceneSpace {
        front_face_winding: None,
        ..SceneSpace::BLENDER
    };
    let root = scene.add_root_node(named_node("base"));
    scene[root].rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![tetrahedron(1.0)]));
    let instance = scene.add_mesh_instance(root, mesh).unwrap();
    let exporter = Exporter::default().with_mode(ExportMode::Strict);

    scene[instance].instance_transforms = Some(Vec::new());
    let (_, report) = exporter.export_to_bytes(filename, &scene).unwrap();
    assert!(report.written_sidecars.is_empty());

    scene[instance].instance_transforms = None;
    let error = exporter.export_to_memory(filename, &scene).unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::InvalidData(message) if message.contains("front_face_winding")
    ));
}

pub fn assert_animation_loss(filename: &str) {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let root = scene.add_root_node(named_node("base"));
    let mut geometry = named_node("geometry");
    geometry
        .metadata
        .insert("mjcf.geom.group".into(), MetadataValue::Int(0));
    let unused = scene.add_child_node(root, geometry.clone()).unwrap();
    let visible = scene.add_child_node(root, geometry).unwrap();
    let mut primitive = tetrahedron(1.0);
    primitive.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![[0.25, 0.0, 0.0]; 4]))),
    );
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(0.0);
    let mesh = scene.add_mesh(mesh);
    let empty = scene.add_mesh_instance(unused, mesh).unwrap();
    scene[empty].instance_transforms = Some(Vec::new());
    let instance = scene.add_mesh_instance(visible, mesh).unwrap();

    let translation = |node| {
        AnimationChannel::new(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3], [1.0, 0.0, 0.0]]),
        )
    };
    let sparse_morph = |instance| {
        AnimationChannel::new(
            AnimationTarget::SparseMorphWeight {
                instance,
                target_index: 0,
            },
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.0, 1.0]),
        )
    };
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![translation(unused), sparse_morph(empty)],
    ));
    let strict = Exporter::default().with_mode(ExportMode::Strict);
    strict.export_to_memory(filename, &scene).unwrap();

    let grouped_morph = AnimationChannel::new(
        AnimationTarget::MeshInstanceMorphWeights(instance),
        AnimationInterpolation::Linear,
        vec![0.0, 1.0],
        AnimationValues::MorphWeights {
            target_count: 1,
            values: vec![0.0, 1.0],
        },
    );
    for channel in [
        translation(root),
        translation(visible),
        grouped_morph,
        sparse_morph(instance),
    ] {
        scene.animations[0].channels.push(channel);
        let published = Cell::new(0);
        let error = strict
            .export_to_sink(filename, &scene, |_: &str, _: &[u8]| {
                published.set(published.get() + 1);
                Ok(())
            })
            .unwrap_err();
        assert_eq!(error.code(), "robotics.animations");
        assert_eq!(published.get(), 0);

        let (_, report) = Exporter::default()
            .export_to_memory(filename, &scene)
            .unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "robotics.animations");
        scene.animations[0].channels.pop();
    }
}

pub fn assert_mjcf_joint_reference(filename: &str) {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let root = scene.add_root_node(named_node("base"));
    scene[root].rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let mut link = named_node("moving");
    let mut pivot = KinematicJoint::new("pivot", KinematicJointKind::Revolute, [0.0, 0.0, 1.0]);
    let mut limits = JointLimits::new(-1.0, 1.0);
    if filename.ends_with(".urdf") {
        limits.effort = Some(100.0);
        limits.velocity = Some(10.0);
    }
    pivot.limits = Some(limits);
    link.joint = Some(pivot);
    link.rigid_body = Some(dynamic_body());
    let moving = scene.add_child_node(root, link).unwrap();

    let strict = Exporter::default().with_mode(ExportMode::Strict);
    scene[moving]
        .metadata
        .insert("mjcf.joint.ref".into(), MetadataValue::Float(-0.0));
    strict.export_to_bytes(filename, &scene).unwrap();

    scene[moving]
        .metadata
        .insert("mjcf.joint.ref".into(), MetadataValue::Float(0.5));
    if filename.ends_with(".mjcf") {
        let (xml, report) = strict.export_to_bytes(filename, &scene).unwrap();
        let pivot = find(std::str::from_utf8(&xml).unwrap(), "<joint name=\"pivot\"");
        assert_eq!(attr(pivot, "ref"), "0.5");
        assert_eq!(values(pivot, "range"), [-0.5, 1.5]);
        assert!(report.is_lossless());
        return;
    }
    let error = strict.export_to_bytes(filename, &scene).unwrap_err();
    assert_eq!(error.code(), "urdf.joint_ref");
    let message = error.to_string();
    assert!(
        message.contains("pivot") && message.contains("0.5"),
        "{message}"
    );

    let (_, report) = Exporter::default()
        .export_to_bytes(filename, &scene)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    let loss = &report.diagnostics[0];
    assert_eq!(loss.code, "urdf.joint_ref");
    assert_eq!(
        loss.message,
        r#"export uses zero reference for joint "pivot" on link "moving", omitting its authored qpos0 reference 0.5 (SI)"#
    );
}
