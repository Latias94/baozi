use std::f64::consts::{FRAC_PI_2, PI};

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationTarget,
    AnimationValues, AuthoredTransform, AuthoredTransform64, CollisionRole, JointActuator,
    JointActuatorMode, JointLimits, JointMimic, KinematicJoint, KinematicJointKind, LogicalMesh,
    Mat4, Material, MetadataValue, Node, NodeId, PhysicsMaterial, Primitive, Quat, RigidBodyKind,
    RigidBodyPhysics, Scene, SceneSpace, ShadingModel, TopologyKind, Vec3,
};
use baozi_eval::{
    ContactAuditConfig, KinematicSweepConfig, SceneEvaluator, ScenePose, analyze_scene_contacts,
    audit::analyze_kinematic_sweep,
};
use baozi_export::{ExportErrorKind, ExportMode, ExportRegistry, ExportedAssets, Exporter};
use baozi_export_usd::{UsdExportOptions, UsdExporter, UsdPhysicsDialect};
use baozi_format_usd::UsdImporter;
use baozi_import::{AssetPath, ImportMode, Importer, MemoryAssetIo};
use glam::{DMat3, DQuat, DVec3};

const ENCODINGS: [&str; 3] = ["usda", "usdc", "usdz"];

fn exporter() -> Exporter {
    let mut registry = ExportRegistry::new();
    registry.register(UsdExporter).unwrap();
    Exporter::new(registry).with_mode(ExportMode::Strict)
}

fn tetrahedron() -> Primitive {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3]);
    primitive
}

fn articulated() -> Scene {
    let mut scene = Scene::new();
    scene.name = Some("Robot".into());
    scene.space = SceneSpace {
        unit_scale_to_meters: Some(0.01),
        ..SceneSpace::GLTF
    };
    let mut material = Material::default();
    material.name = Some("Grip".into());
    let mut physics = PhysicsMaterial::default();
    physics.static_friction = Some(0.75);
    physics.dynamic_friction = Some(0.5);
    physics.restitution = Some(0.25);
    physics.density_kg_m3 = Some(1000.0);
    material.physics = Some(physics);
    let material = scene.add_material(material);

    let mut base = Node::new();
    base.name = Some("Base".into());
    base.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let base = scene.add_root_node(base);
    let mut arm = Node::new();
    arm.name = Some("Arm".into());
    arm.transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [0.0, 1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [10.0, 20.0, 30.0, 1.0],
    ]));
    arm.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        2.0,
        [1.0, 2.0, 3.0],
        [6.0, 4.0, 3.0, 1.0, 0.0, 0.0],
    ));
    let mut joint = KinematicJoint::new(
        "Shoulder hinge",
        KinematicJointKind::Revolute,
        DVec3::new(1.0, 2.0, 3.0).normalize().to_array(),
    );
    let mut limits = JointLimits::new(-FRAC_PI_2, FRAC_PI_2 / 2.0);
    limits.effort = Some(0.125);
    joint.limits = Some(limits);
    joint.damping = Some(0.5);
    joint.stiffness = Some(2.0);
    arm.joint = Some(joint);
    let arm = scene.add_child_node(base, arm).unwrap();

    for (node, name, role) in [
        (base, "BaseMesh", CollisionRole::VisualAndCollision),
        (arm, "Skin", CollisionRole::Visual),
        (arm, "Proxy", CollisionRole::Collision),
    ] {
        let mut primitive = tetrahedron();
        primitive.material = Some(material);
        let mut mesh = LogicalMesh::new(vec![primitive]);
        mesh.name = Some(name.into());
        let mesh = scene.add_mesh(mesh);
        let instance = scene.add_mesh_instance(node, mesh).unwrap();
        scene[instance].collision_role = role;
    }
    scene
}

fn nested_bodies() -> Scene {
    let mut scene = Scene::new();
    scene.name = Some("Chain".into());
    scene.space = SceneSpace::GLTF;
    let quarter_turn = Quat::from_array([
        0.0,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ]);
    let transform = |translation: [f32; 3], rotation| AuthoredTransform::Trs {
        translation: translation.into(),
        rotation,
        scale: Vec3::ONE,
    };
    let mut origin = Node::new();
    origin.name = Some("Origin".into());
    origin.transform = transform([10.0, 0.0, 0.0], quarter_turn);
    let origin = scene.add_root_node(origin);
    let mut driver = Node::new();
    driver.name = Some("Driver".into());
    driver.transform = transform([2.0, 0.0, 0.0], Quat::IDENTITY);
    driver.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Kinematic,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    driver.joint = Some(KinematicJoint::new(
        "World anchor",
        KinematicJointKind::Fixed,
        [0.0; 3],
    ));
    let driver = scene.add_child_node(origin, driver).unwrap();
    let mut spacer = Node::new();
    spacer.name = Some("Spacer".into());
    spacer.transform = transform([0.0, 3.0, 0.0], quarter_turn);
    let spacer = scene.add_child_node(driver, spacer).unwrap();
    let mut link = Node::new();
    link.name = Some("Link".into());
    link.transform = transform([2.0, 0.0, 0.0], Quat::IDENTITY);
    link.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        1.0,
        [0.0; 3],
        [1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
    ));
    link.joint = Some(KinematicJoint::new(
        "Slider",
        KinematicJointKind::Prismatic,
        [1.0, 0.0, 0.0],
    ));
    let link = scene.add_child_node(spacer, link).unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![tetrahedron()]));
    let instance = scene.add_mesh_instance(link, mesh).unwrap();
    scene[instance].collision_role = CollisionRole::VisualAndCollision;
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::NodeRotation(origin),
                AnimationInterpolation::Slerp,
                vec![0.0, 1.0],
                AnimationValues::Quat(vec![Quat::IDENTITY.to_array(), quarter_turn.to_array()]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(driver),
                AnimationInterpolation::Linear,
                vec![0.25, 0.75],
                AnimationValues::Vec3(vec![[2.0, 0.0, 0.0], [4.0, 0.0, 0.0]]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeScale(spacer),
                AnimationInterpolation::Linear,
                vec![0.0, 0.5, 1.0],
                AnimationValues::Vec3(vec![[1.0; 3], [2.0; 3], [1.0; 3]]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(link),
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                AnimationValues::Vec3(vec![[2.0, 0.0, 0.0], [3.0, 0.0, 0.0]]),
            ),
        ],
    ));
    scene
}

fn usda(exporter: &Exporter, scene: &Scene) -> String {
    let (assets, report) = exporter.export_to_memory("robot.usda", scene).unwrap();
    assert!(report.diagnostics.is_empty());
    String::from_utf8(assets.primary).unwrap()
}

#[test]
fn default_export_of_a_visual_scene_has_no_physics_or_diagnostics() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let root = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![tetrahedron()]));
    scene.add_mesh_instance(root, mesh).unwrap();
    let text = usda(&exporter().with_option(UsdExportOptions::default()), &scene);
    assert!(text.contains("def Mesh"));
    assert!(!text.contains("Physics"));
    assert!(!text.contains("physics:"));
}

#[test]
fn articulated_physics_is_consistent_across_encodings() {
    let scene = articulated();
    check_articulated(&usda(&exporter(), &scene));
    for (name, magic) in [
        ("robot.usdc", b"PXR-USDC".as_slice()),
        ("robot.usdz", b"PK\x03\x04"),
    ] {
        let (assets, report) = exporter().export_to_memory(name, &scene).unwrap();
        assert!(report.diagnostics.is_empty());
        assert!(assets.primary.starts_with(magic));
        assert!(assets.sidecars.is_empty());
    }
}

fn check_articulated(text: &str) {
    for expected in [
        "def PhysicsScene",
        "PhysicsRigidBodyAPI",
        "PhysicsMassAPI",
        "PhysicsCollisionAPI",
        "PhysicsMeshCollisionAPI",
        "PhysicsMaterialAPI",
        "PhysicsRevoluteJoint",
        "Shoulder_hinge",
        "PhysicsDriveAPI:angular",
        "PhysicsArticulationRootAPI",
        "float physics:mass = 2",
        "point3f physics:centerOfMass = (1, 2, 3)",
        "rel physics:body0 = </Robot/Articulation0/Node0_Base>",
        "rel physics:body1 = </Robot/Articulation0/Node1_Arm>",
        "point3f physics:localPos0 = (10, 20, 30)",
        "point3f physics:localPos1 = (0, 0, 0)",
        "float physics:lowerLimit = -90",
        "float physics:upperLimit = 45",
        "float physics:staticFriction = 0.75",
        "float physics:dynamicFriction = 0.5",
        "float physics:restitution = 0.25",
        "rel material:binding:physics = </Robot/Looks/Material0_Grip>",
        "vector3f physics:gravityDirection = (0, -1, 0)",
        "float physics:gravityMagnitude = 981",
        "uniform token purpose = \"guide\"",
        "uniform token physics:approximation = \"convexHull\"",
        "uniform token physics:axis = \"Z\"",
    ] {
        assert!(text.contains(expected), "{expected} missing:\n{text}");
    }
    assert!(matches!(
        property(text, "physics:rigidBodyEnabled"),
        "0" | "false"
    ));
    assert_eq!(text.matches("PhysicsCollisionAPI").count(), 2);
    assert!(text.contains("    def Xform \"Articulation0\""));
    for body in ["Node0_Base", "Node1_Arm"] {
        assert!(
            text.lines()
                .any(|line| line == format!("        def Xform \"{body}\" (")),
            "{text}"
        );
    }
    assert_eq!(text.matches("material:binding:physics").count(), 2);
    assert_eq!(text.matches("purpose = \"guide\"").count(), 1);
    assert!((scalar(text, "physics:density") - 0.001).abs() <= 1e-9);
    let expected_damping = 0.5_f64.to_radians() / 0.01_f64.powi(2);
    assert!((scalar(text, "drive:angular:physics:damping") - expected_damping).abs() < 1e-5);
    assert_eq!(scalar(text, "drive:angular:physics:maxForce"), 1250.0);

    let child_axis = DVec3::new(1.0, 2.0, 3.0).normalize();
    let parent_axis = DVec3::new(-2.0, 1.0, 3.0).normalize();
    let local0 = quaternion(text, "physics:localRot0");
    let local1 = quaternion(text, "physics:localRot1");
    assert!((local0 * DVec3::Z - parent_axis).length() < 1e-6);
    assert!((local1 * DVec3::Z - child_axis).length() < 1e-6);
    assert!((local0 * local1.conjugate() * DVec3::X - DVec3::Y).length() < 1e-6);
    check_inertia(text, [6.0, 4.0, 3.0, 1.0, 0.0, 0.0]);
}

fn property<'a>(text: &'a str, name: &str) -> &'a str {
    text.lines()
        .filter_map(|line| line.split_once(" = "))
        .find_map(|(field, value)| (field.split_whitespace().last() == Some(name)).then_some(value))
        .unwrap_or_else(|| panic!("missing {name}:\n{text}"))
}

fn scalar(text: &str, name: &str) -> f64 {
    property(text, name).parse().unwrap()
}

fn tuple<const N: usize>(text: &str, name: &str) -> [f64; N] {
    let values: Vec<_> = property(text, name)
        .trim_matches(['(', ')'])
        .split(',')
        .map(|value| value.trim().parse().unwrap())
        .collect();
    values.try_into().unwrap()
}

fn quaternion(text: &str, name: &str) -> DQuat {
    let [w, x, y, z] = tuple(text, name);
    let quaternion = DQuat::from_xyzw(x, y, z, w);
    assert!((quaternion.length() - 1.0).abs() < 1e-6);
    quaternion.normalize()
}

fn check_inertia(text: &str, [xx, yy, zz, xy, xz, yz]: [f64; 6]) -> DMat3 {
    let [largest, middle, smallest] = tuple(text, "physics:diagonalInertia");
    assert!(largest >= middle && middle >= smallest && smallest > 0.0);
    let axes = DMat3::from_quat(quaternion(text, "physics:principalAxes"));
    let reconstructed =
        axes * DMat3::from_diagonal(DVec3::new(largest, middle, smallest)) * axes.transpose();
    let original = [xx, xy, xz, xy, yy, yz, xz, yz, zz];
    let error = reconstructed
        .to_cols_array()
        .into_iter()
        .zip(original)
        .map(|(actual, expected)| (actual - expected).powi(2))
        .sum::<f64>()
        .sqrt();
    assert!(error <= 1e-6 * (xx + yy + zz));
    assert!((axes.determinant() - 1.0).abs() < 1e-12);
    axes
}

#[test]
fn isotropic_and_repeated_inertias_have_canonical_axes() {
    for inertia in [
        [4.0, 4.0, 4.0, 0.0, 0.0, 0.0],
        [4.0, 3.0, 3.0, 0.0, -0.0, -1.0],
        [4.0, 3.0, 3.0, 0.0, -0.0, -1.0 + 1e-11],
    ] {
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let mut node = Node::new();
        node.rigid_body = Some(RigidBodyPhysics::new(
            RigidBodyKind::Dynamic,
            1.0,
            [0.0; 3],
            inertia,
        ));
        scene.add_root_node(node);
        let text = usda(&exporter(), &scene);
        assert_eq!(text, usda(&exporter(), &scene));
        assert_eq!(tuple(&text, "physics:gravityDirection"), [0.0, 0.0, -1.0]);
        let axes = check_inertia(&text, inertia);
        assert_eq!(axes.x_axis, DVec3::X);
        if inertia[0] == inertia[1] {
            assert_eq!(axes, DMat3::IDENTITY);
        } else {
            let second = DVec3::new(0.0, 1.0, -1.0).normalize();
            assert!((axes.y_axis - second).length() < 1e-6);
        }
    }
}

#[test]
fn tilted_and_half_turn_inertias_keep_a_right_handed_frame() {
    for inertia in [
        [6.0, 4.0, 3.0, 1.0, -0.75, 0.5],
        [4.0, 5.0, 3.0, 0.0, 0.0, 0.0],
        [4.0, 5.0, 3.0, 0.0, -1e-12, 0.0],
    ] {
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let mut node = Node::new();
        node.rigid_body = Some(RigidBodyPhysics::new(
            RigidBodyKind::Kinematic,
            1.0,
            [0.0; 3],
            inertia,
        ));
        scene.add_root_node(node);
        let text = usda(&exporter(), &scene);
        assert_eq!(property(&text, "physics:kinematicEnabled"), "true");
        check_inertia(&text, inertia);
        let [real, first, second, third] = tuple::<4>(&text, "physics:principalAxes");
        assert!(real >= 0.0);
        if inertia[3] == 0.0 && inertia[4] == 0.0 {
            assert_eq!(real.to_bits(), 0.0_f64.to_bits());
            assert!(first > 0.0 && second > 0.0 && third == 0.0);
        }
    }
}

#[test]
fn opt_out_keeps_visual_meshes_and_omits_collision_only_proxies() {
    let scene = articulated();
    let text = usda(
        &exporter().with_option(UsdExportOptions::default().with_physics(false)),
        &scene,
    );
    assert!(text.contains("Mesh0_BaseMesh"));
    assert!(text.contains("Mesh1_Skin"));
    assert!(!text.contains("Proxy"));
    assert!(!text.contains("Physics"));
    assert!(!text.contains("physics:"));
}

#[test]
fn collision_roles_and_physics_materials_independently_enable_physics() {
    let mut scene = articulated();
    for node in &mut scene.nodes {
        node.joint = None;
        node.rigid_body = None;
    }
    for instance in &mut scene.mesh_instances {
        instance.collision_role = CollisionRole::Visual;
    }
    let text = usda(&exporter(), &scene);
    assert!(text.contains("def PhysicsScene"));
    assert!(text.contains("PhysicsMaterialAPI"));
    assert!(!text.contains("PhysicsCollisionAPI"));

    scene.materials[0].physics = None;
    scene.mesh_instances[0].collision_role = CollisionRole::Collision;
    let text = usda(&exporter(), &scene);
    assert!(text.contains("def PhysicsScene"));
    assert!(text.contains("PhysicsCollisionAPI"));
    assert!(!text.contains("PhysicsMaterialAPI"));
    assert!(!text.contains("material:binding:physics"));
}

#[test]
fn reflected_stage_conversion_maps_mass_properties_and_axial_joint_direction() {
    let mut scene = articulated();
    scene.space = SceneSpace {
        unit_scale_to_meters: scene.space.unit_scale_to_meters,
        ..SceneSpace::UNITY
    };
    let text = usda(&exporter(), &scene);
    assert_eq!(tuple(&text, "physics:centerOfMass"), [-1.0, 2.0, 3.0]);
    assert_eq!(tuple(&text, "physics:localPos0"), [-10.0, 20.0, 30.0]);
    check_inertia(&text, [6.0, 4.0, 3.0, -1.0, 0.0, 0.0]);
    let child_axis = DVec3::new(1.0, -2.0, -3.0).normalize();
    let parent_axis = DVec3::new(-2.0, -1.0, -3.0).normalize();
    assert!((quaternion(&text, "physics:localRot1") * DVec3::Z - child_axis).length() < 1e-6);
    assert!((quaternion(&text, "physics:localRot0") * DVec3::Z - parent_axis).length() < 1e-6);
    assert_eq!(scalar(&text, "physics:lowerLimit"), -90.0);
}

#[test]
fn prismatic_and_fixed_joint_defaults_use_stage_frames() {
    let mut scene = articulated();
    let joint = scene[NodeId(1)].joint.as_mut().unwrap();
    joint.kind = KinematicJointKind::Prismatic;
    joint.axis = [-1.0, 0.0, 0.0];
    joint.limits = Some(JointLimits::new(-5.0, 17.0));
    let mut tip = Node::new();
    tip.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    tip.joint = Some(KinematicJoint::new(
        "Mount",
        KinematicJointKind::Fixed,
        [0.0; 3],
    ));
    scene.add_child_node(NodeId(1), tip).unwrap();
    let text = usda(&exporter(), &scene);
    assert!(text.contains("def PhysicsPrismaticJoint"));
    assert!(text.contains("def PhysicsFixedJoint"));
    assert_eq!(scalar(&text, "physics:lowerLimit"), -5.0);
    assert_eq!(scalar(&text, "physics:upperLimit"), 17.0);
    assert_eq!(property(&text, "physics:axis"), "\"X\"");
    assert_eq!(quaternion(&text, "physics:localRot1") * DVec3::X, -DVec3::X);
    assert_eq!(text.matches("PhysicsArticulationRootAPI").count(), 1);
    assert!(!text.contains("!resetXformStack!"));
}

fn joint_properties<'a>(text: &'a str, header: &str) -> &'a str {
    text.split_once(header)
        .unwrap()
        .1
        .split_once('}')
        .unwrap()
        .0
}

fn check_joint_chain(text: &str, sign: f64) {
    let world = joint_properties(text, "def PhysicsFixedJoint \"Joint1_World_anchor\"");
    assert!(!world.contains("physics:body0"));
    assert_eq!(
        property(world, "physics:body1"),
        "</Chain/Node0_Origin/Articulation1/Node1_Driver>"
    );
    assert_eq!(tuple(world, "physics:localPos0"), [sign * 10.0, 2.0, 0.0]);
    assert_eq!(tuple(world, "physics:localPos1"), [0.0; 3]);
    assert!((quaternion(world, "physics:localRot0") * DVec3::X - sign * DVec3::Y).length() < 1e-6);
    assert_eq!(quaternion(world, "physics:localRot1"), DQuat::IDENTITY);

    let slider = joint_properties(text, "def PhysicsPrismaticJoint \"Joint3_Slider\"");
    assert_eq!(
        property(slider, "physics:body0"),
        "</Chain/Node0_Origin/Articulation1/Node1_Driver>"
    );
    assert_eq!(
        property(slider, "physics:body1"),
        "</Chain/Node0_Origin/Articulation1/Node3_Link>"
    );
    assert_eq!(tuple(slider, "physics:localPos0"), [0.0, 5.0, 0.0]);
    assert_eq!(tuple(slider, "physics:localPos1"), [0.0; 3]);
    assert!((quaternion(slider, "physics:localRot0") * DVec3::X - DVec3::Y).length() < 1e-6);
    assert!((quaternion(slider, "physics:localRot1") * DVec3::X - sign * DVec3::X).length() < 1e-6);
    assert!(text.contains("PhysicsArticulationRootAPI"));
    assert!(!text.contains("!resetXformStack!"));
}

#[test]
fn joint_endpoints_resolve_to_nearest_bodies_or_world_in_stage_space() {
    let mut scene = nested_bodies();
    check_joint_chain(&usda(&exporter(), &scene), 1.0);
    scene.space = SceneSpace::UNITY;
    check_joint_chain(&usda(&exporter(), &scene), -1.0);
}

fn read_back(assets: ExportedAssets) -> Scene {
    let path = AssetPath::new(&assets.primary_name).unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), assets.primary);
    Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Lenient)
        .read_asset(&io, &path)
        .unwrap()
        .scene
}

#[test]
fn usd_physics_roundtrip_reconstructs_bodies_joints_material_and_roles() {
    let mut scene = articulated();
    let arm = NodeId(1);
    scene[arm].rigid_body.as_mut().unwrap().inertia_tensor = [6.0, 4.0, 3.0, 1.0, -0.75, 0.5];
    let mut slide = Node::new();
    slide.name = Some("Slide".into());
    slide.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Kinematic,
        1.5,
        [0.25, 0.0, -0.5],
        [2.0, 3.0, 4.0, 0.0, 0.0, 0.0],
    ));
    let mut joint = KinematicJoint::new(
        "Slide axis",
        KinematicJointKind::Prismatic,
        [0.0, -1.0, 0.0],
    );
    joint.limits = Some(JointLimits::new(-5.0, 17.0));
    slide.joint = Some(joint);
    let mut tip = Node::new();
    tip.name = Some("Tip".into());
    tip.rigid_body = scene[NodeId(0)].rigid_body;
    tip.joint = Some(KinematicJoint::new(
        "Mount",
        KinematicJointKind::Fixed,
        [0.0; 3],
    ));
    let slide = scene.add_child_node(arm, slide).unwrap();
    scene.add_child_node(slide, tip).unwrap();

    for encoding in ENCODINGS {
        let path = format!("robot.{encoding}");
        let (assets, _) = exporter().export_to_memory(&path, &scene).unwrap();
        let restored = read_physics(assets);
        let node = |name: &str| {
            restored
                .nodes
                .iter()
                .position(|n| n.name.as_deref() == Some(name))
                .map(|id| NodeId(id as u32))
                .unwrap()
        };
        for (original, decoded) in scene
            .nodes
            .iter()
            .zip(["Base", "Arm", "Slide", "Tip"].map(node))
        {
            let source = original.rigid_body.unwrap();
            let body = restored[decoded].rigid_body.unwrap();
            assert_eq!(body.kind, source.kind);
            assert_eq!(body.mass_kg, source.mass_kg);
            assert_eq!(body.center_of_mass, source.center_of_mass);
            for (a, b) in body.inertia_tensor.into_iter().zip(source.inertia_tensor) {
                assert!((a - b).abs() < 5e-7, "{a} != {b}");
            }
            if let Some(expected) = &original.joint {
                let joint = restored[decoded].joint.as_ref().unwrap();
                assert_eq!(joint.name, expected.name);
                assert_eq!(joint.kind, expected.kind);
                assert_eq!(
                    restored[decoded].parent,
                    original
                        .parent
                        .map(|id| node(scene[id].name.as_deref().unwrap()))
                );
                assert!(
                    (DVec3::from_array(joint.axis) - DVec3::from_array(expected.axis)).length()
                        < 1e-7
                );
                assert_eq!(joint.limits, expected.limits);
            }
        }
        let material = restored.materials[0].physics.unwrap();
        assert_eq!(material.static_friction, Some(0.75));
        assert_eq!(material.dynamic_friction, Some(0.5));
        assert_eq!(material.restitution, Some(0.25));
        assert!((material.density_kg_m3.unwrap() - 1000.0).abs() < 1e-4);
        let role = |name| {
            restored
                .mesh_instances
                .iter()
                .find(|instance| restored[instance.mesh].name.as_deref() == Some(name))
                .unwrap()
                .collision_role
        };
        assert_eq!(role("Skin"), CollisionRole::Visual);
        assert_eq!(role("Proxy"), CollisionRole::Collision);
        assert_eq!(role("BaseMesh"), CollisionRole::VisualAndCollision);
        let contacts =
            analyze_scene_contacts(&restored, &ContactAuditConfig::default(), None).unwrap();
        assert_eq!(contacts.report.body_count, 2);
        assert_eq!(contacts.report.status_counts.intersecting, 0);
        let (_, report) = exporter().export_to_memory(&path, &restored).unwrap();
        assert!(report.diagnostics.is_empty());
    }
}

fn read_physics(assets: ExportedAssets) -> Scene {
    let path = AssetPath::new(&assets.primary_name).unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), assets.primary);
    let report = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &path)
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene
}

fn sweep_scene() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut base = Node::new();
    base.name = Some("Base".into());
    base.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let base = scene.add_root_node(base);
    let frame = scene.add_child_node(base, Node::new()).unwrap();
    let mut slide = Node::new();
    slide.name = Some("Slide".into());
    slide.transform = AuthoredTransform::Trs {
        translation: Vec3::new(3.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    slide.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        1.0,
        [0.0; 3],
        [1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
    ));
    let mut joint =
        KinematicJoint::new("Slide axis", KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
    joint.limits = Some(JointLimits::new(-3.0, 0.0));
    slide.joint = Some(joint);
    let slide = scene.add_child_node(frame, slide).unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![tetrahedron()]));
    for node in [base, slide] {
        scene.add_mesh_instance(node, mesh).unwrap();
    }
    scene
}

#[test]
fn exact_prismatic_origin_survives_usd_roundtrip_and_flush_contact() {
    let mut scene = sweep_scene();
    let base = scene.roots[0];
    let slide = NodeId(2);
    scene[slide].set_transform_f64(AuthoredTransform64::Trs {
        translation: [0.027, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    });
    scene[slide].joint.as_mut().unwrap().limits = Some(JointLimits::new(0.0, 0.01));
    let mut moving = tetrahedron();
    moving.positions = vec![
        [0.0_f32; 3],
        [0.027, 0.0, 0.0],
        [0.0, 0.03125, 0.0],
        [0.0, 0.0, 0.03125],
    ]
    .into();
    let mut stationary = moving.clone();
    stationary.positions = vec![
        [0.027_f32, 0.0, 0.0],
        [0.0; 3],
        [0.027, 0.03125, 0.0],
        [0.027, 0.0, 0.03125],
    ]
    .into();
    for triangle in stationary.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
        triangle.swap(1, 2);
    }
    scene.meshes[0].primitives[0] = moving;
    let base_mesh = scene.add_mesh(LogicalMesh::new(vec![stationary]));
    let base_instance = scene[base].mesh_instances[0];
    scene[base_instance].mesh = base_mesh;

    for ext in ENCODINGS {
        let (assets, _) = exporter()
            .export_to_memory(&format!("flush.{ext}"), &scene)
            .unwrap();
        if ext == "usda" {
            let layer = std::str::from_utf8(&assets.primary).unwrap();
            assert!(layer.contains("(0.027, 0, 0, 1)"), "{layer}");
        }
        let restored = read_physics(assets);
        let (moving, node) = restored
            .nodes_iter()
            .find(|(_, node)| node.joint.is_some())
            .unwrap();
        assert_eq!(
            node.local_transform_f64().to_matrix_f64()[3],
            [0.027, 0.0, 0.0, 1.0]
        );
        assert_eq!(
            restored.compute_world_transforms_f64()[moving.index()][3],
            [0.027, 0.0, 0.0, 1.0]
        );
        let contacts =
            analyze_scene_contacts(&restored, &ContactAuditConfig::default(), None).unwrap();
        assert_eq!(contacts.report.status_counts.intersecting, 0);
        assert_eq!(contacts.report.status_counts.contact, 1);
        let sweep =
            analyze_kinematic_sweep(&restored, &KinematicSweepConfig::default(), None).unwrap();
        assert!(sweep.passed, "{sweep:?}");
    }
}

#[test]
fn flattened_usd_rest_hierarchy_coupling_filters_and_sweep_round_trip_exactly() {
    let mut source = sweep_scene();
    let base = source.roots[0];
    let slider = NodeId(2);
    let transform = |translation| AuthoredTransform64::Trs {
        translation,
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };
    source[base].set_transform_f64(transform([16_777_216.125, 0.0, 0.0]));
    source[slider].set_transform_f64(transform([0.027, 0.0, 0.0]));
    source[slider].joint.as_mut().unwrap().limits = Some(JointLimits::new(-0.018, 0.003));
    source[NodeId(1)].name = Some("Spacer".into());
    let mut follower = Node::new();
    follower.name = Some("Follower".into());
    let mut joint = KinematicJoint::new(
        "Coupled axis",
        KinematicJointKind::Prismatic,
        [0.0, 0.6, 0.8],
    );
    joint.mimic = Some(JointMimic {
        joint: "Slide axis".into(),
        multiplier: -0.375,
        offset: 0.00017,
    });
    follower.joint = Some(joint);
    follower.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    follower.rigid_body.as_mut().unwrap().virtual_inertia = true;
    follower.set_transform_f64(transform([0.03, 0.05, 0.0001875]));
    let follower = source.add_child_node(slider, follower).unwrap();
    source.collision_filter_pairs = vec![[slider, base], [base, slider]];
    let config = KinematicSweepConfig::default();
    let expected = analyze_kinematic_sweep(&source, &config, None).unwrap();
    assert!(expected.passed && !expected.incomplete);
    assert_eq!(expected.movable_joints, ["Slide axis"]);
    assert_eq!(expected.filtered_pairs, 10);
    let worlds = source.compute_world_transforms_f64();

    let error = exporter().export_to_memory("coupled.usda", &source).err();
    assert_eq!(
        error.as_ref().map(|error| error.code()),
        Some("usd.mimic_no_core_schema")
    );
    for encoding in ENCODINGS {
        let (assets, report) = exporter()
            .with_mode(ExportMode::Lenient)
            .export_to_memory(&format!("coupled.{encoding}"), &source)
            .unwrap();
        assert!(report.has_losses());
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "usd.mimic_no_core_schema");
        if encoding == "usda" {
            let text = std::str::from_utf8(&assets.primary).unwrap();
            assert_eq!(text.matches("PhysicsArticulationRootAPI").count(), 1);
            assert_eq!(text.matches("PhysicsFilteredPairsAPI").count(), 2);
            assert!(
                text.contains("rel physics:filteredPairs = [</Scene/Articulation0/Node2_Slide>]")
            );
            assert!(text.contains("custom string baozi:mimicJoint = \"Slide axis\""));
            assert!(text.contains("custom double baozi:mimicMultiplier = -0.375"));
            assert!(text.contains("custom double baozi:mimicOffset = 0.00017"));
        }
        let restored = read_physics(assets);
        let find = |name: &str| {
            restored
                .nodes_iter()
                .find(|(_, node)| node.name.as_deref() == Some(name))
                .unwrap()
                .0
        };
        let mapped = [
            find("Base"),
            find("Spacer"),
            find("Slide"),
            find("Follower"),
        ];
        let after = restored.compute_world_transforms_f64();
        for (id, mapped) in source.nodes_iter().map(|(id, _)| id).zip(mapped) {
            assert_eq!(
                after[mapped.index()],
                worlds[id.index()],
                "{encoding} node {id}"
            );
            assert_eq!(
                restored[mapped].joint, source[id].joint,
                "{encoding} node {id}"
            );
        }
        assert_eq!(restored[mapped[1]].parent, Some(mapped[0]));
        assert_eq!(restored[mapped[2]].parent, Some(mapped[1]));
        assert_eq!(restored[mapped[follower.index()]].parent, Some(mapped[2]));
        assert!(
            restored[mapped[follower.index()]]
                .rigid_body
                .unwrap()
                .virtual_inertia
        );
        assert_eq!(restored.collision_filter_pairs, [[mapped[0], mapped[2]]]);
        assert_eq!(
            analyze_kinematic_sweep(&restored, &config, None).unwrap(),
            expected
        );
    }
}

#[test]
fn usdz_visual_fallback_colliders_intersect_during_sweep() {
    let (assets, _) = exporter()
        .export_to_memory("sweep.usdz", &sweep_scene())
        .unwrap();
    let restored = read_physics(assets);
    let (assets, report) = exporter()
        .export_to_memory("sweep.usdz", &restored)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    for scene in [&restored, &read_physics(assets)] {
        assert_eq!(scene.mesh_instances.len(), 2);
        for instance in &scene.mesh_instances {
            assert_eq!(instance.collision_role, CollisionRole::VisualAndCollision);
            assert!(matches!(
                instance.metadata.get("baozi.usd.collider_approximation"),
                Some(MetadataValue::String(approximation)) if approximation == "none"
            ));
        }
    }
    let contacts = analyze_scene_contacts(&restored, &ContactAuditConfig::default(), None).unwrap();
    assert_eq!(contacts.report.status_counts.intersecting, 0);
    let sweep = analyze_kinematic_sweep(&restored, &KinematicSweepConfig::default(), None).unwrap();
    assert_eq!(sweep.movable_joints, ["Slide axis"]);
    assert_eq!(sweep.pose_evaluations, 10);
    assert!(!sweep.incomplete && !sweep.passed);
    assert!(!sweep.collisions.is_empty());
    assert!(
        sweep
            .collisions
            .iter()
            .all(|collision| collision.pose_label != "rest" && collision.is_direct_joint_neighbor)
    );
    let mut config = KinematicSweepConfig::default();
    config.exempt_direct_joint_neighbors = true;
    let exempt = analyze_kinematic_sweep(&restored, &config, None).unwrap();
    assert!(!exempt.incomplete && exempt.passed);
}

#[test]
fn flattened_rigid_bodies_preserve_world_pose_and_motion() {
    let mut source = nested_bodies();
    let evaluator = SceneEvaluator::new();
    for animated in [true, false] {
        if !animated {
            source.animations.clear();
        }
        for extension in ENCODINGS {
            let (assets, report) = exporter()
                .export_to_memory(&format!("chain.{extension}"), &source)
                .unwrap();
            assert!(report.diagnostics.is_empty());
            let restored = read_back(assets);
            let node_id = |name| {
                restored
                    .nodes
                    .iter()
                    .position(|node| node.name.as_deref() == Some(name))
                    .map(|index| NodeId(index as u32))
                    .unwrap()
            };
            let driver = node_id("Driver");
            let link = node_id("Link");
            assert_eq!(
                restored[link].parent,
                Some(node_id("Spacer")),
                "{extension}"
            );
            assert!(
                std::iter::successors(restored[link].parent, |&id| restored[id].parent)
                    .any(|id| id == driver),
                "{extension}"
            );

            let mut expected = ScenePose::from_rest(&source).unwrap();
            let mut actual = ScenePose::from_rest(&restored).unwrap();
            let times = [0.0, 0.125, 0.25, 0.5, 0.625, 0.75, 1.0];
            for time in
                std::iter::once(None).chain(times.into_iter().filter(|_| animated).map(Some))
            {
                if let Some(time) = time {
                    evaluator
                        .evaluate_clip(&source, AnimationClipId(0), time, &mut expected)
                        .unwrap();
                    evaluator
                        .evaluate_clip(&restored, AnimationClipId(0), time, &mut actual)
                        .unwrap();
                }
                let expected = expected.worlds()[NodeId(3)].to_cols_array_2d();
                let actual = actual.worlds()[link].to_cols_array_2d();
                for (expected, actual) in expected
                    .into_iter()
                    .flatten()
                    .zip(actual.into_iter().flatten())
                {
                    assert!(
                        (expected - actual).abs() < 2e-5,
                        "{extension} {time:?}: {expected} != {actual}"
                    );
                }
            }
        }
    }
}

fn export_with_loss(scene: &Scene, code: &str) -> (String, String) {
    let mut bytes = Vec::new();
    let error = exporter()
        .export_to_writer("robot.usda", scene, &mut bytes)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::UnsupportedFeature { code: actual, .. } if *actual == code)
    );
    assert!(bytes.is_empty());
    let (assets, report) = exporter()
        .with_mode(ExportMode::Lenient)
        .export_to_memory("robot.usda", scene)
        .unwrap();
    assert!(report.has_losses());
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, code);
    (
        String::from_utf8(assets.primary).unwrap(),
        report.diagnostics[0].message.clone(),
    )
}

#[test]
fn movable_joints_without_two_rigid_endpoints_are_rejected_in_both_modes() {
    let mut scene = nested_bodies();
    scene.animations.clear();
    scene[NodeId(1)].joint = None;
    scene[NodeId(3)].rigid_body = None;
    for has_body in [true, false] {
        if !has_body {
            scene[NodeId(1)].rigid_body = None;
        }
        for mode in [ExportMode::Strict, ExportMode::Lenient] {
            let error = exporter()
                .with_mode(mode)
                .export_to_memory("robot.usdz", &scene)
                .unwrap_err();
            assert_eq!(error.code(), "physics.joint_on_non_rigid_pivot");
            assert!(error.to_string().contains("Slider"));
        }
    }
}

#[test]
fn authored_effort_creates_a_drive_without_spring_coefficients() {
    for (kind, drive, expected) in [
        (KinematicJointKind::Revolute, "angular", 1250.0),
        (KinematicJointKind::Prismatic, "linear", 12.5),
    ] {
        let mut scene = articulated();
        let joint = scene[NodeId(1)].joint.as_mut().unwrap();
        joint.kind = kind;
        joint.stiffness = None;
        joint.damping = None;
        let text = usda(&exporter(), &scene);
        assert!(text.contains(&format!("PhysicsDriveAPI:{drive}")));
        assert_eq!(
            scalar(&text, &format!("drive:{drive}:physics:maxForce")),
            expected
        );
    }
}

#[test]
fn usda_applies_force_drives_with_linear_and_angular_stage_units() {
    let mut scene = articulated();
    let hinge = NodeId(1);
    let mut slider = Node::new();
    slider.rigid_body = scene[hinge].rigid_body;
    let mut joint = scene[hinge].joint.clone().unwrap();
    joint.name = "Slider".into();
    joint.kind = KinematicJointKind::Prismatic;
    slider.joint = Some(joint);
    let slider = scene.add_child_node(hinge, slider).unwrap();
    let mut actuator = JointActuator::new(JointActuatorMode::Position);
    actuator.kp = Some(50.0);
    actuator.kd = Some(5.0);
    actuator.gear = Some(-2.0);
    actuator.effort = Some(12.0);
    for units in [0.01_f64, 0.001, 1.0] {
        scene.space.unit_scale_to_meters = Some(units);
        for (actuator, [kp, kd, effort]) in [
            (None, [2.0, 0.5, 0.125]),
            (Some(actuator), [50.0, 5.0, 12.0]),
        ] {
            for id in [hinge, slider] {
                scene[id].joint.as_mut().unwrap().actuator = actuator;
            }
            let text = usda(&exporter(), &scene);
            for (drive, gain_scale, force_scale) in [
                ("angular", (PI / 180.0) / units.powi(2), 1.0 / units.powi(2)),
                ("linear", 1.0, 1.0 / units),
            ] {
                assert!(text.contains(&format!("token drive:{drive}:physics:type = \"force\"")));
                for (field, expected) in [
                    ("stiffness", kp * gain_scale),
                    ("damping", kd * gain_scale),
                    ("maxForce", effort * force_scale),
                ] {
                    let name = format!("drive:{drive}:physics:{field}");
                    assert_eq!(scalar(&text, &name) as f32, expected as f32, "{name}");
                }
            }
        }
    }
}

fn mimic_pair(
    leader_kind: KinematicJointKind,
    follower_kind: KinematicJointKind,
) -> (Scene, KinematicJoint) {
    let mut scene = articulated();
    let leader = NodeId(1);
    let leader_joint = scene[leader].joint.as_mut().unwrap();
    leader_joint.kind = leader_kind;
    leader_joint.qpos0 = Some(0.5);

    let mut follower_joint = KinematicJoint::new("Follower", follower_kind, [0.0, 1.0, 0.0]);
    follower_joint.limits = Some(JointLimits::new(-1.0, 1.0));
    follower_joint.qpos0 = Some(-0.125);
    follower_joint.mimic = Some(JointMimic {
        joint: "Shoulder hinge".into(),
        multiplier: -0.75,
        offset: 0.0625,
    });
    let mut follower = Node::new();
    follower.rigid_body = scene[leader].rigid_body;
    follower.joint = Some(follower_joint.clone());
    scene.add_child_node(leader, follower).unwrap();
    (scene, follower_joint)
}

#[test]
fn strict_usd_reports_all_projection_loss_codes_before_writing() {
    let (mut scene, _) = mimic_pair(KinematicJointKind::Revolute, KinematicJointKind::Revolute);
    scene.materials[0].shading_model = ShadingModel::Unlit;
    for mesh in &mut scene.meshes {
        let primitive = &mut mesh.primitives[0];
        let mut points = std::mem::take(&mut primitive.positions).into_f64_vec();
        points[0][0] = 0.1;
        primitive.positions = points.into();
    }
    let exporter = exporter().with_max_diagnostics(0);
    for encoding in ENCODINGS {
        let name = format!("robot.{encoding}");
        for check_precision in [true, false] {
            let options = exporter
                .options()
                .clone()
                .with_f32_position_precision_check(check_precision);
            let mut bytes = Vec::new();
            let error = exporter
                .export_to_writer_with(&name, &scene, &mut bytes, &options)
                .unwrap_err();
            assert!(bytes.is_empty(), "{name}");
            assert!(matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "usd.shading_model",
                    ..
                }
            ));
            let message = error.to_string();
            for code in ["usd.shading_model", "usd.mimic_no_core_schema"] {
                assert_eq!(message.matches(code).count(), 1, "{name}: {message}");
            }
            assert_eq!(
                message.matches("usd.position_precision").count(),
                usize::from(check_precision),
                "{name}: {message}"
            );
        }
    }
}

#[test]
fn physx_mimic_writes_positive_zero_coefficients() {
    let (mut scene, _) = mimic_pair(KinematicJointKind::Revolute, KinematicJointKind::Revolute);
    let follower = scene[NodeId(2)].joint.as_mut().unwrap();
    follower.qpos0 = Some(0.0);
    let mimic = follower.mimic.as_mut().unwrap();
    mimic.multiplier = 0.0;
    mimic.offset = 0.0;

    let exporter = exporter()
        .with_option(UsdExportOptions::default().with_physics_dialect(UsdPhysicsDialect::Physx));
    let text = usda(&exporter, &scene);
    assert!(text.contains("PhysxMimicJointAPI:rotY"));
    assert_eq!(property(&text, "physxMimicJoint:rotY:gearing"), "0");
    assert_eq!(property(&text, "physxMimicJoint:rotY:offset"), "0");
}

fn check_native_mimic(text: &str, dialect: UsdPhysicsDialect, coef0: f64, coef1: f64) {
    let (schema, relationship, coef0_attr, coef1_attr, sign) = match dialect {
        UsdPhysicsDialect::Newton => (
            "NewtonMimicAPI",
            "newton:mimicJoint",
            "newton:mimicCoef0",
            "newton:mimicCoef1",
            1.0,
        ),
        UsdPhysicsDialect::Physx => (
            "PhysxMimicJointAPI:rotY",
            "physxMimicJoint:rotY:referenceJoint",
            "physxMimicJoint:rotY:offset",
            "physxMimicJoint:rotY:gearing",
            -1.0,
        ),
        _ => panic!("native mimic dialect required"),
    };
    assert!(text.contains(&format!("\"{schema}\"")));
    assert_eq!(
        property(text, relationship),
        "</Robot/Articulation0/Joints/Joint1_Shoulder_hinge>"
    );
    assert_eq!(scalar(text, coef0_attr) as f32, (sign * coef0) as f32);
    assert_eq!(scalar(text, coef1_attr) as f32, (sign * coef1) as f32);
}

#[test]
fn native_mimic_dialects_write_joint_unit_coefficients_and_keep_baozi_references() {
    let units = 0.01_f64;
    let revolute = KinematicJointKind::Revolute;
    let prismatic = KinematicJointKind::Prismatic;
    let multiplier = -0.75;
    // offset + multiplier * leader.qpos0 - follower.qpos0
    let displacement = -0.1875_f64;
    for (leader_kind, follower_kind, coef0, coef1) in [
        (revolute, revolute, displacement.to_degrees(), multiplier),
        (prismatic, prismatic, displacement / units, multiplier),
        (
            revolute,
            prismatic,
            displacement / units,
            multiplier * (PI / 180.0) / units,
        ),
        (
            prismatic,
            revolute,
            displacement.to_degrees(),
            multiplier * (180.0 / PI) * units,
        ),
    ] {
        let (scene, follower_joint) = mimic_pair(leader_kind, follower_kind);
        for dialect in [UsdPhysicsDialect::Newton, UsdPhysicsDialect::Physx] {
            let exporter =
                exporter().with_option(UsdExportOptions::default().with_physics_dialect(dialect));
            let mixed_newton = dialect == UsdPhysicsDialect::Newton && leader_kind != follower_kind;
            let exporter = if mixed_newton {
                assert_eq!(
                    exporter
                        .export_to_memory("robot.usda", &scene)
                        .unwrap_err()
                        .code(),
                    "usd.newton_mimic_mixed_kind"
                );
                exporter.with_mode(ExportMode::Lenient)
            } else {
                exporter
            };
            for encoding in ENCODINGS {
                let (assets, report) = exporter
                    .export_to_memory(&format!("robot.{encoding}"), &scene)
                    .unwrap();
                if mixed_newton {
                    assert_eq!(report.diagnostics.len(), 1);
                    assert_eq!(report.diagnostics[0].code, "usd.newton_mimic_mixed_kind");
                } else {
                    assert!(report.diagnostics.is_empty());
                }
                if encoding == "usda" {
                    let text = std::str::from_utf8(&assets.primary).unwrap();
                    check_native_mimic(text, dialect, coef0, coef1);
                }
                let restored = read_physics(assets);
                let mut joints = restored.nodes.iter().filter_map(|node| node.joint.as_ref());
                assert_eq!(
                    joints.clone().find(|joint| joint.name == "Follower"),
                    Some(&follower_joint)
                );
                assert_eq!(
                    joints
                        .find(|joint| joint.name == "Shoulder hinge")
                        .unwrap()
                        .qpos0,
                    Some(0.5)
                );
            }
        }
    }
}

#[test]
fn reports_omitted_rolling_or_torsional_friction() {
    for (rolling, torsional) in [(Some(0.1), None), (None, Some(0.2))] {
        let mut scene = articulated();
        let material = scene.materials[0].physics.as_mut().unwrap();
        material.rolling_friction = rolling;
        material.torsional_friction = torsional;
        let (text, message) = export_with_loss(&scene, "usd.contact_friction");
        assert_eq!(scalar(&text, "physics:staticFriction"), 0.75);
        assert!(message.contains("Grip") && message.contains("friction"));
        assert_eq!(message.contains("rolling"), rolling.is_some());
        assert_eq!(message.contains("torsional"), torsional.is_some());
    }
}

#[test]
fn velocity_and_unrepresentable_effort_report_actuator_losses() {
    let mut scene = articulated();
    let limits = scene[NodeId(1)]
        .joint
        .as_mut()
        .unwrap()
        .limits
        .as_mut()
        .unwrap();
    limits.velocity = Some(2.0);
    let (text, _) = export_with_loss(&scene, "usd.joint_velocity_limit");
    assert_eq!(scalar(&text, "drive:angular:physics:maxForce"), 1250.0);
    for effort in [f64::MAX, f64::MIN_POSITIVE] {
        let limits = scene[NodeId(1)]
            .joint
            .as_mut()
            .unwrap()
            .limits
            .as_mut()
            .unwrap();
        limits.velocity = None;
        limits.effort = Some(effort);
        let (text, _) = export_with_loss(&scene, "usd.joint_actuator_limits");
        assert!(!text.contains("physics:maxForce"));
        assert!(text.contains("drive:angular:physics:damping"));
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn pixar_tools_validate_and_read_back_every_encoding() {
    use std::{io::ErrorKind, path::Path, process::Command};

    let executable = |system: &'static str, name| {
        if Path::new(system).is_file() {
            system
        } else {
            name
        }
    };
    let checker = executable("/usr/bin/usdchecker", "usdchecker");
    let cat = executable("/usr/bin/usdcat", "usdcat");
    let temporary = tempfile::tempdir().unwrap();
    let revolute = KinematicJointKind::Revolute;
    let prismatic = KinematicJointKind::Prismatic;
    use UsdPhysicsDialect::{Core, Newton, Physx};
    for (stem, scene, dialect, check) in [
        ("robot", articulated(), Core, check_articulated as fn(&str)),
        ("chain", nested_bodies(), Core, |text| {
            check_joint_chain(text, 1.0)
        }),
        ("sweep", sweep_scene(), Core, |text| {
            assert_eq!(text.matches("PhysicsCollisionAPI").count(), 2);
            assert_eq!(text.matches("physics:approximation = \"none\"").count(), 2);
        }),
        ("newton", mimic_pair(revolute, revolute).0, Newton, |text| {
            check_native_mimic(text, Newton, (-0.1875_f64).to_degrees(), -0.75);
        }),
        ("physx", mimic_pair(revolute, prismatic).0, Physx, |text| {
            check_native_mimic(text, Physx, -18.75, -0.75 * (PI / 180.0) / 0.01);
        }),
    ] {
        let exporter =
            exporter().with_option(UsdExportOptions::default().with_physics_dialect(dialect));
        for extension in ENCODINGS {
            let filename = format!("{stem}.{extension}");
            let path = temporary.path().join(&filename);
            let (assets, report) = exporter.export_to_memory(&filename, &scene).unwrap();
            assert!(report.diagnostics.is_empty());
            std::fs::write(&path, assets.primary).unwrap();

            // OpenUSD 25.x on macOS can race inside `usdShade/connectableAPIBehavior.cpp`
            // during parallel validation and emit a benign duplicate-registration message
            // on stderr even when `usdchecker --strict` succeeds.
            let checked = match Command::new(checker)
                .env("PXR_WORK_THREAD_LIMIT", "1")
                .arg("--strict")
                .arg(&path)
                .output()
            {
                Err(error) if error.kind() == ErrorKind::NotFound => return,
                result => result.unwrap(),
            };
            let checked_stderr = unexpected_usd_stderr(&checked.stderr);
            assert!(
                checked.status.success() && checked_stderr.is_empty(),
                "usdchecker {filename}: {}\n{checked_stderr}",
                String::from_utf8_lossy(&checked.stdout),
            );
            let loaded = Command::new(cat)
                .arg("--loadOnly")
                .arg(&path)
                .output()
                .unwrap();
            let loaded_stderr = unexpected_usd_stderr(&loaded.stderr);
            assert!(
                loaded.status.success() && loaded_stderr.is_empty(),
                "usdcat --loadOnly {filename}: {}\n{loaded_stderr}",
                String::from_utf8_lossy(&loaded.stdout),
            );
            let converted = Command::new(cat).arg(&path).output().unwrap();
            let converted_stderr = unexpected_usd_stderr(&converted.stderr);
            assert!(
                converted.status.success() && converted_stderr.is_empty(),
                "usdcat {filename}: {converted_stderr}",
            );
            check(&String::from_utf8(converted.stdout).unwrap());
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn unexpected_usd_stderr(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            !trimmed.is_empty()
                && !(trimmed.contains("RegisterBehaviorForPrimTypeId")
                    && trimmed.contains("usdShade/connectableAPIBehavior.cpp")
                    && trimmed.contains("UsdShade Connectable behavior already registered"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}
