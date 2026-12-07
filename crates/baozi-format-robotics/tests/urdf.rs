#![cfg(feature = "urdf")]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Standalone URDF import tests through the format registry.

use baozi_core::{
    AlphaMode, BlendMode, CollisionRole, KinematicJointKind, LogicalMesh, MetadataValue, Node,
    Primitive, RigidBodyKind, Scene, SceneSpace, TextureRole, TopologyKind, Vec3,
};
use baozi_format_robotics::{UrdfGeometryMode, UrdfImporter, UrdfOptions};
use baozi_import::{
    AssetHandle, AssetIo, AssetPath, CancellationToken, FormatImporter, FormatInfo,
    ImageLoadPolicy, ImportContext, ImportError, ImportErrorKind, ImportLimits, ImportMode,
    Importer, IoError, MatchConfidence, MemoryAssetIo, ProbeInput,
};

fn importer() -> Importer {
    Importer::default().with_format(UrdfImporter)
}

fn robot(contents: &str) -> String {
    format!(r#"<robot name="fixture">{contents}</robot>"#)
}

fn node<'a>(scene: &'a Scene, name: &str) -> &'a Node {
    scene
        .nodes
        .iter()
        .find(|node| node.name.as_deref() == Some(name))
        .unwrap()
}

#[test]
fn recognizes_the_robot_root_and_uses_the_extension_as_a_fallback() {
    let probe = |bytes, extension| UrdfImporter.can_read(&ProbeInput::new(bytes, extension, None));
    assert_eq!(
        probe(
            b"\xef\xbb\xbf<?xml version='1.0'?><!-- <mujoco/> -->\n<robot name='arm'/>",
            None
        ),
        MatchConfidence::High
    );
    for bytes in [
        b"<robots/>".as_slice(),
        b"<mujoco/>",
        b"<COLLADA><robot/></COLLADA>",
    ] {
        assert_eq!(probe(bytes, None), MatchConfidence::None);
    }
    assert_eq!(
        probe(b"<mujoco/>", Some("URDF")),
        MatchConfidence::ExtensionOnly
    );
    let error = importer()
        .read_bytes("model.urdf", b"<mujoco/>")
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
}

#[test]
fn projects_the_kinematic_tree_and_preserves_every_joint_mode() {
    let xml = robot(
        r#"
        <link name="tip"/>
        <joint name="j_planar" type="planar">
          <axis xyz="0 0 1"/><parent link="free"/><child link="tip"/>
        </joint>
        <link name="base"/>
        <link name="hinge">
          <inertial>
            <origin xyz="1 2 3" rpy="0.125 0.25 0.5"/>
            <mass value="2.5"/>
            <inertia ixx="1" ixy="0.125" ixz="-0.25" iyy="2" iyz="0.5" izz="3"/>
          </inertial>
        </link>
        <link name="fixed"/><link name="spin"/><link name="slide"/><link name="free"/>
        <joint name="j_fixed" type="fixed"><parent link="base"/><child link="fixed"/></joint>
        <joint name="j_hinge" type="revolute">
          <parent link="fixed"/><child link="hinge"/>
          <origin xyz="1 2 3" rpy="1.5707963268 0 1.5707963268"/>
          <axis xyz="0 0 2"/><limit lower="-0.5" upper="1.5" effort="20" velocity="3"/>
          <dynamics damping="0.25" friction="0.5"/>
        </joint>
        <joint name="j_spin" type="continuous"><parent link="hinge"/><child link="spin"/>
          <limit effort="5.000000001" velocity="10"/>
        </joint>
        <joint name="j_slide" type="prismatic"><parent link="spin"/><child link="slide"/>
          <axis xyz="0 1 0"/><limit lower="0" upper="0.25" effort="2" velocity="1"/>
        </joint>
        <joint name="j_free" type="floating"><parent link="slide"/><child link="free"/></joint>
        "#,
    );
    let scene = importer()
        .read_bytes("arm.urdf", xml.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(scene.name.as_deref(), Some("fixture"));
    assert_eq!(scene.space, SceneSpace::BLENDER);
    assert_eq!(scene.nodes.len(), 7);
    assert_eq!(scene.roots.len(), 1);
    assert_eq!(scene[scene.roots[0]].name.as_deref(), Some("base"));
    for (name, parent, joint, kind, axis) in [
        ("fixed", "base", "j_fixed", "fixed", None),
        (
            "hinge",
            "fixed",
            "j_hinge",
            "revolute",
            Some([0.0, 0.0, 2.0]),
        ),
        (
            "spin",
            "hinge",
            "j_spin",
            "continuous",
            Some([1.0, 0.0, 0.0]),
        ),
        (
            "slide",
            "spin",
            "j_slide",
            "prismatic",
            Some([0.0, 1.0, 0.0]),
        ),
        ("free", "slide", "j_free", "floating", None),
        ("tip", "free", "j_planar", "planar", Some([0.0, 0.0, 1.0])),
    ] {
        let child = node(&scene, name);
        assert_eq!(scene[child.parent.unwrap()].name.as_deref(), Some(parent));
        assert_eq!(
            child.metadata["urdf.joint.name"],
            MetadataValue::String(joint.into())
        );
        assert_eq!(
            child.metadata["urdf.joint.type"],
            MetadataValue::String(kind.into())
        );
        assert_eq!(
            child.metadata["urdf.joint.parent"],
            MetadataValue::String(parent.into())
        );
        assert_eq!(
            child.metadata["urdf.joint.child"],
            MetadataValue::String(name.into())
        );
        assert_eq!(
            child.metadata.get("urdf.joint.axis"),
            axis.map(MetadataValue::Vec3).as_ref()
        );
    }

    let hinge = node(&scene, "hinge");
    let point = hinge
        .transform
        .to_matrix()
        .transform_point3(Vec3::new(0.0, 1.0, 0.0));
    assert!((point - Vec3::new(1.0, 2.0, 4.0)).length() < 1e-5);
    assert_eq!(
        hinge.metadata["urdf.joint.origin.xyz"],
        MetadataValue::Vec3([1.0, 2.0, 3.0])
    );
    assert_eq!(
        hinge.metadata["urdf.link.inertial.origin.rpy"],
        MetadataValue::Vec3([0.125, 0.25, 0.5])
    );
    for (key, expected) in [
        ("urdf.joint.limit.lower", -0.5),
        ("urdf.joint.limit.upper", 1.5),
        ("urdf.joint.limit.effort", 20.0),
        ("urdf.joint.limit.velocity", 3.0),
        ("urdf.link.inertial.mass", 2.5),
        ("urdf.link.inertial.inertia.ixx", 1.0),
        ("urdf.link.inertial.inertia.ixy", 0.125),
        ("urdf.link.inertial.inertia.ixz", -0.25),
        ("urdf.link.inertial.inertia.iyy", 2.0),
        ("urdf.link.inertial.inertia.iyz", 0.5),
        ("urdf.link.inertial.inertia.izz", 3.0),
    ] {
        assert_eq!(hinge.metadata[key], MetadataValue::Float(expected));
    }
    assert!(
        !node(&scene, "spin")
            .metadata
            .contains_key("urdf.joint.limit.lower")
    );
    assert_eq!(
        node(&scene, "spin").metadata["urdf.joint.limit.effort"],
        MetadataValue::Float(5.000000001)
    );
    assert_eq!(
        node(&scene, "spin").metadata["urdf.joint.limit.velocity"],
        MetadataValue::Float(10.0)
    );
    for (link, kind, axis) in [
        ("fixed", KinematicJointKind::Fixed, [0.0, 0.0, 1.0]),
        ("hinge", KinematicJointKind::Revolute, [0.0, 0.0, 1.0]),
        ("spin", KinematicJointKind::Continuous, [1.0, 0.0, 0.0]),
        ("slide", KinematicJointKind::Prismatic, [0.0, 1.0, 0.0]),
    ] {
        let joint = node(&scene, link).joint.as_ref().unwrap();
        assert_eq!(joint.name, format!("j_{link}"));
        assert_eq!(joint.kind, kind);
        assert_eq!(joint.axis, axis);
    }
    let joint = hinge.joint.as_ref().unwrap();
    let limits = joint.limits.unwrap();
    assert_eq!((limits.lower, limits.upper), (-0.5, 1.5));
    assert_eq!(limits.effort, Some(20.0));
    assert_eq!(limits.velocity, Some(3.0));
    assert_eq!(joint.damping, Some(0.25));
    assert_eq!(joint.friction, Some(0.5));
    assert!(
        node(&scene, "spin")
            .joint
            .as_ref()
            .unwrap()
            .limits
            .is_none()
    );
    assert!(node(&scene, "free").joint.is_none());
    assert!(node(&scene, "tip").joint.is_none());
    assert_eq!(scene.validate(), Ok(()));
}

#[test]
fn defaults_each_omitted_joint_bound_and_preserves_actuator_limits() {
    for (kind, attributes, lower, upper) in [
        ("revolute", "upper='1.25'", 0.0, 1.25),
        ("prismatic", "lower='-0.3'", -0.3, 0.0),
        ("revolute", "", 0.0, 0.0),
    ] {
        let xml = robot(&format!(
            "<link name='base'/><link name='child'/><joint name='motion' type='{kind}'>\
             <parent link='base'/><child link='child'/>\
             <limit {attributes} effort='20.000000001' velocity='0.125'/></joint>"
        ));
        let scene = importer()
            .with_mode(ImportMode::Strict)
            .read_bytes("bounds.urdf", xml.as_bytes())
            .unwrap()
            .scene;
        let child = node(&scene, "child");
        let limits = child.joint.as_ref().unwrap().limits.unwrap();
        assert_eq!((limits.lower, limits.upper), (lower, upper));
        assert_eq!(limits.effort, Some(20.000000001));
        assert_eq!(limits.velocity, Some(0.125));
        assert_eq!(
            child.metadata["urdf.joint.limit.effort"],
            MetadataValue::Float(20.000000001)
        );
    }
    let invalid = robot(
        "<link name='base'/><link name='child'/><joint name='motion' type='revolute'>\
         <parent link='base'/><child link='child'/><limit lower='1'/></joint>",
    );
    let error = importer()
        .with_mode(ImportMode::Strict)
        .read_bytes("bounds.urdf", invalid.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("motion"));
    assert!(error.to_string().contains("lower"));
}

#[test]
fn mimic_joints_preserve_their_declaration_without_an_independent_dof() {
    let xml = robot(
        r#"<link name="base"/><link name="driver"/><link name="follower"/>
        <joint name="drive" type="continuous">
          <parent link="base"/><child link="driver"/>
        </joint>
        <joint name="follow" type="continuous">
          <parent link="driver"/><child link="follower"/>
          <mimic joint="drive" multiplier="-2" offset="0.125"/>
        </joint>"#,
    );
    let strict = importer()
        .with_mode(ImportMode::Strict)
        .read_bytes("mimic.urdf", xml.as_bytes())
        .unwrap_err();
    assert!(strict.to_string().contains("urdf.mimic_joint"));
    assert!(strict.to_string().contains("follow"));

    let report = importer().read_bytes("mimic.urdf", xml.as_bytes()).unwrap();
    assert!(report.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "urdf.mimic_joint" && diagnostic.message.contains("follow")
    }));
    let scene = report.scene;
    assert!(node(&scene, "driver").joint.is_some());
    let follower = node(&scene, "follower");
    assert!(follower.joint.is_none());
    let MetadataValue::Map(mimic) = &follower.metadata["urdf.joint.mimic"] else {
        panic!("expected mimic declaration metadata");
    };
    assert_eq!(mimic["joint"], MetadataValue::String("drive".into()));
    assert_eq!(mimic["multiplier"], MetadataValue::Float(-2.0));
    assert_eq!(mimic["offset"], MetadataValue::Float(0.125));
    scene.validate().unwrap();
}

#[test]
fn rotates_inertia_into_the_link_frame_without_narrowing_typed_values() {
    let xml = robot(
        r#"
        <link name="base">
          <inertial>
            <origin xyz="0.123456789012 2 3" rpy="0 0 1.5707963267948966"/>
            <mass value="2.0000000001"/>
            <inertia ixx="1" iyy="2" izz="3" ixy="0.125" ixz="-0.25" iyz="0.5"/>
          </inertial>
        </link>
        <link name="legacy">
          <inertial><mass value="0"/>
            <inertia ixx="0" iyy="0" izz="0" ixy="0" ixz="0" iyz="0"/>
          </inertial>
        </link>
        <joint name="static_mount" type="fixed"><parent link="base"/><child link="legacy"/></joint>
    "#,
    );
    let scene = importer()
        .with_mode(ImportMode::Strict)
        .read_bytes("arm.urdf", xml.as_bytes())
        .unwrap()
        .scene;
    let base = node(&scene, "base");
    let body = base.rigid_body.unwrap();
    assert_eq!(body.kind, RigidBodyKind::Dynamic);
    assert_eq!(body.mass_kg, 2.0000000001);
    assert_eq!(body.center_of_mass, [0.123456789012, 2.0, 3.0]);
    for (actual, expected) in body
        .inertia_tensor
        .into_iter()
        .zip([2.0, 1.0, 3.0, -0.125, -0.5, -0.25])
    {
        assert!((actual - expected).abs() < 1e-12, "{actual} != {expected}");
    }
    assert_eq!(
        base.metadata["urdf.link.inertial.mass"],
        MetadataValue::Float(2.0)
    );
    let legacy = node(&scene, "legacy");
    assert_eq!(
        legacy.metadata["urdf.link.inertial.mass"],
        MetadataValue::Float(0.0)
    );
    assert!(legacy.rigid_body.is_none());
    assert_eq!(scene.validate(), Ok(()));
}

#[test]
fn selects_geometry_and_resolves_named_and_inline_materials() {
    let xml = robot(
        r#"
        <link name="base">
          <visual name="painted">
            <origin xyz="0 2 0" rpy="0 0 1.5707963268"/>
            <geometry><box size="2 4 6"/></geometry><material name="paint"/>
          </visual>
          <visual name="painted_too">
            <geometry><sphere radius="1"/></geometry><material name="paint"/>
          </visual>
          <visual name="inline">
            <geometry><cylinder radius="1" length="2"/></geometry>
            <material name="inline"><color rgba="0 1 0 1"/></material>
          </visual>
          <collision name="hull"><geometry><capsule radius="1" length="2"/></geometry></collision>
        </link>
        <material name="paint"><color rgba="0.25 0.5 0.75 0.5"/></material>
        "#,
    );
    let default = importer()
        .read_bytes("arm.urdf", xml.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(default.meshes.len(), 3);
    assert_eq!(default.nodes.len(), 4);
    assert_eq!(
        default.metadata["baozi.robotics.collision_omitted"],
        MetadataValue::Bool(true)
    );
    assert!(
        default
            .mesh_instances
            .iter()
            .all(|instance| instance.collision_role == CollisionRole::Visual)
    );
    assert_eq!(default.validate(), Ok(()));
    let painted = node(&default, "painted");
    let position = painted
        .transform
        .to_matrix()
        .transform_point3(Vec3::new(1.0, 0.0, 0.0));
    assert!((position - Vec3::new(0.0, 3.0, 0.0)).length() < 1e-5);
    assert_eq!(
        painted.metadata["urdf.geometry.kind"],
        MetadataValue::String("visual".into())
    );

    let material = |node: &Node| {
        let instance = &default[node.mesh_instances[0]];
        default[instance.mesh].primitives[0].material.unwrap()
    };
    let paint = material(painted);
    assert_eq!(paint, material(node(&default, "painted_too")));
    assert_ne!(paint, material(node(&default, "inline")));
    assert_eq!(
        default[paint].pbr_metallic_roughness.unwrap().base_color,
        [0.25, 0.5, 0.75, 0.5]
    );
    assert_eq!(
        default[paint].alpha_mode,
        AlphaMode::Blend(BlendMode::Alpha)
    );

    for (mode, count) in [
        (UrdfGeometryMode::CollisionOnly, 1),
        (UrdfGeometryMode::VisualAndCollision, 4),
    ] {
        let scene = importer()
            .with_option(
                UrdfOptions::default()
                    .with_geometry_mode(mode)
                    .with_primitive_segments(12),
            )
            .read_bytes("arm.urdf", xml.as_bytes())
            .unwrap()
            .scene;
        assert_eq!(scene.meshes.len(), count);
        assert!(
            !scene
                .metadata
                .contains_key("baozi.robotics.collision_omitted")
        );
        assert_eq!(
            scene[node(&scene, "hull").mesh_instances[0]].collision_role,
            CollisionRole::Collision
        );
        assert_eq!(scene.validate(), Ok(()));
        assert_eq!(
            node(&scene, "hull").metadata["urdf.geometry.kind"],
            MetadataValue::String("collision".into())
        );
        if mode == UrdfGeometryMode::CollisionOnly {
            assert!(scene.materials.is_empty());
        } else {
            let sphere_vertices = |scene: &Scene| {
                let instance = &scene[node(scene, "painted_too").mesh_instances[0]];
                scene[instance.mesh].primitives[0].positions.len()
            };
            assert!(sphere_vertices(&scene) < sphere_vertices(&default));
        }
    }
}

#[derive(Clone, Copy)]
struct TriangleImporter;

impl FormatImporter for TriangleImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("testmesh", "Fixture mesh", &["testmesh"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        assert_eq!(ctx.read_primary()?.as_ref(), b"triangle");
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
        );
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        let root = scene.add_root_node(Node::new());
        scene.add_mesh_instance(root, mesh)?;
        Ok(scene)
    }
}

#[test]
fn resolves_package_meshes_and_textures_through_the_backend() {
    let source = AssetPath::new("robots/arm.urdf").unwrap();
    let mesh = AssetPath::new("packages/arm/meshes/link.testmesh").unwrap();
    let xml = robot(
        r#"<link name="base"><visual>
          <geometry><mesh filename="package://my_arm/meshes/../meshes/link.testmesh" scale="2 3 4"/></geometry>
          <material name="skin"><texture filename="package://my_arm/skin.png"/></material>
        </visual></link>"#,
    );
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), xml.into_bytes());
    io.insert(mesh.clone(), b"triangle".as_slice());
    let mut options = UrdfOptions::default();
    options
        .package_roots
        .insert("my_arm".into(), "../packages/arm".into());
    let report = importer()
        .with_format(TriangleImporter)
        .with_option(options)
        .with_image_load_policy(ImageLoadPolicy::ExternalRefOnly)
        .read_asset(&io, &source)
        .unwrap();
    assert!(report.loaded_assets().any(|path| path == &mesh));
    let scene = report.scene;
    let worlds = scene.compute_world_transforms();
    let placement = scene.placements(&worlds).next().unwrap();
    let primitive = &scene[placement.mesh].primitives[0];
    let positions = primitive.positions.as_f32().unwrap();
    assert_eq!(
        placement.transform.transform_point3(positions[1].into()),
        Vec3::new(2.0, 0.0, 0.0)
    );
    assert_eq!(
        placement.transform.transform_point3(positions[2].into()),
        Vec3::new(0.0, 3.0, 0.0)
    );
    let binding = scene[primitive.material.unwrap()]
        .binding(TextureRole::BaseColor)
        .unwrap();
    let texture = scene.resolve_texture_binding(binding).unwrap();
    let baozi_core::ImageData::External { uri, .. } = &texture.image.data else {
        panic!("expected an external image reference");
    };
    assert_eq!(uri, "packages/arm/skin.png");
}

#[test]
fn rejects_package_paths_that_escape_the_mapped_directory() {
    let source = AssetPath::new("arm.urdf").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(
        AssetPath::new("packages/escape.testmesh").unwrap(),
        b"triangle".as_slice(),
    );
    let mut options = UrdfOptions::default();
    options
        .package_roots
        .insert("my_arm".into(), "packages/arm".into());
    let importer = importer()
        .with_format(TriangleImporter)
        .with_option(options);
    for suffix in [
        "../escape.testmesh",
        "meshes/../../escape.testmesh",
        "//abs.testmesh",
        "C:escape.testmesh",
        "..\\escape.testmesh",
        "%2e%2e/escape.testmesh",
    ] {
        let xml = robot(&format!(
            r#"<link name="base"><visual><geometry><mesh filename="package://my_arm/{suffix}"/></geometry></visual></link>"#
        ));
        io.insert(source.clone(), xml.into_bytes());
        let error = importer.read_asset(&io, &source).unwrap_err();
        assert!(
            matches!(error.io_error(), Some(IoError::OutsideRoot)),
            "{suffix}: {error}"
        );
        assert_eq!(error.observed_assets().len(), 1, "{suffix}: {error}");
    }
}

#[test]
fn package_mappings_respect_backend_reference_denials() {
    struct PrimaryOnly(MemoryAssetIo);

    impl AssetIo for PrimaryOnly {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            self.0.open(path)
        }

        fn resolve(&self, _origin: &AssetPath, _reference: &str) -> Result<AssetPath, IoError> {
            Err(IoError::ExternalDenied)
        }
    }

    let source = AssetPath::new("arm.urdf").unwrap();
    let xml = robot(
        r#"<link name="base"><visual><geometry><mesh filename="package://my_arm/part.testmesh"/></geometry></visual></link>"#,
    );
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), xml.into_bytes());
    io.insert(
        AssetPath::new("packages/arm/part.testmesh").unwrap(),
        b"triangle".as_slice(),
    );
    let mut options = UrdfOptions::default();
    options
        .package_roots
        .insert("my_arm".into(), "packages/arm".into());
    let error = importer()
        .with_format(TriangleImporter)
        .with_option(options)
        .read_asset(&PrimaryOnly(io), &source)
        .unwrap_err();
    assert!(matches!(error.io_error(), Some(IoError::ExternalDenied)));
    assert_eq!(error.observed_assets().len(), 1);
}

#[test]
fn diagnoses_an_available_mesh_with_no_registered_reader() {
    let source = AssetPath::new("arm.urdf").unwrap();
    let xml = robot(
        r#"<link name="base"><visual><geometry><mesh filename="link.unregistered"/></geometry></visual></link>"#,
    );
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), xml.into_bytes());
    io.insert(
        AssetPath::new("link.unregistered").unwrap(),
        b"unrecognized data".as_slice(),
    );
    let report = importer().read_asset(&io, &source).unwrap();
    assert!(report.scene.meshes.is_empty());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "urdf.mesh_format")
    );
    assert!(
        importer()
            .with_mode(ImportMode::Strict)
            .read_asset(&io, &source)
            .is_err()
    );
}

#[test]
fn rejects_invalid_kinematic_trees_in_both_modes() {
    let cases = [
        r#"<link name="a"/><link name="a"/>"#,
        r#"<link name="a"/><link name="b"/>"#,
        r#"<link name="a"/><joint name="j" type="fixed"><parent link="a"/><child link="missing"/></joint>"#,
        r#"<link name="a"/><joint name="j" type="fixed"><parent link="a"/><child link="a"/></joint>"#,
        r#"<link name="a"/><link name="b"/><link name="c"/>
           <joint name="j" type="fixed"><parent link="a"/><child link="b"/></joint>
           <joint name="k" type="fixed"><parent link="c"/><child link="b"/></joint>"#,
        r#"<link name="a"/><link name="b"/><link name="c"/>
           <joint name="j" type="fixed"><parent link="a"/><child link="b"/></joint>
           <joint name="j" type="fixed"><parent link="b"/><child link="c"/></joint>"#,
        r#"<link name="root"/><link name="a"/><link name="b"/>
           <joint name="j" type="fixed"><parent link="a"/><child link="b"/></joint>
           <joint name="k" type="fixed"><parent link="b"/><child link="a"/></joint>"#,
    ];
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        let importer = importer().with_mode(mode);
        for body in cases {
            let xml = robot(body);
            let error = importer.read_bytes("arm.urdf", xml.as_bytes()).unwrap_err();
            assert!(
                matches!(error.kind(), ImportErrorKind::InvalidData { .. }),
                "{body}: {error}"
            );
        }
    }
}

#[test]
fn bounds_kinematic_depth_and_nodes_and_honors_cancellation() {
    let mut body = String::from(r#"<link name="link0"/>"#);
    for child in 1..2048 {
        use std::fmt::Write;
        let parent = child - 1;
        write!(body, r#"<link name="link{child}"/><joint name="j{child}" type="fixed"><parent link="link{parent}"/><child link="link{child}"/></joint>"#).unwrap();
    }
    let xml = robot(&body);
    let limits = ImportLimits::new().with_max_depth(2048);
    let report = importer()
        .with_limits(limits)
        .read_bytes("chain.urdf", xml.as_bytes())
        .unwrap();
    assert_eq!(report.scene.nodes.len(), 2048);
    for (limits, expected) in [
        (limits.with_max_depth(32), "node depth"),
        (limits.with_max_nodes(2047), "nodes"),
    ] {
        let error = importer()
            .with_limits(limits)
            .read_bytes("chain.urdf", xml.as_bytes())
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource, .. } if *resource == expected),
            "{error}"
        );
    }

    let token = CancellationToken::new();
    token.cancel();
    let error = importer()
        .with_cancellation(token)
        .read_bytes("chain.urdf", xml.as_bytes())
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}

#[test]
fn charges_geometry_and_decoded_data_to_the_import_limits() {
    let xml = robot(
        r#"<link name="base"><visual><geometry><sphere radius="1"/></geometry></visual></link>"#,
    );
    for (limits, expected) in [
        (ImportLimits::new().with_max_vertices(8), Some("vertices")),
        (ImportLimits::new().with_max_nodes(1), Some("nodes")),
        (
            ImportLimits::new().with_max_total_bytes(xml.len() as u64),
            None,
        ),
    ] {
        let error = importer()
            .with_limits(limits)
            .read_bytes("bounded.urdf", xml.as_bytes())
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource, .. } if expected.is_none_or(|name| name == *resource)),
            "{error}"
        );
    }
}

#[test]
fn inline_named_material_reused_by_later_link_negative_mass_rejected_and_dependencies_listed() {
    let xml = robot(
        r#"
        <link name="a">
            <visual>
                <geometry><mesh filename="package://pkg/body.stl"/></geometry>
                <material name="shared_blue">
                    <color rgba="0 0 1 1"/>
                    <texture filename="package://pkg/blue.png"/>
                </material>
            </visual>
        </link>
        <link name="b">
            <visual>
                <geometry><box size="1 1 1"/></geometry>
                <material name="shared_blue"/>
            </visual>
        </link>
        <joint name="ab" type="fixed"><parent link="a"/><child link="b"/></joint>
    "#,
    );
    let mut io = MemoryAssetIo::new();
    io.insert(AssetPath::new("bot.urdf").unwrap(), xml.as_bytes());
    let opts = UrdfOptions::default().with_package_root("pkg", "assets");
    let deps = importer()
        .with_option(opts.clone())
        .list_dependencies_asset(&io, &AssetPath::new("bot.urdf").unwrap())
        .unwrap();
    assert!(
        deps.iter().any(|d| d.reference == "assets/body.stl"),
        "{deps:?}"
    );
    assert!(
        deps.iter().any(|d| d.reference == "assets/blue.png"),
        "{deps:?}"
    );

    // Inline named material is reused by link `b` without diagnostics even in Strict mode.
    let inline_xml = robot(
        r#"
        <link name="a">
            <visual>
                <geometry><box size="1 1 1"/></geometry>
                <material name="shared_blue"><color rgba="0 0 1 1"/></material>
            </visual>
        </link>
        <link name="b">
            <visual>
                <geometry><box size="1 1 1"/></geometry>
                <material name="shared_blue"/>
            </visual>
        </link>
        <joint name="ab" type="fixed"><parent link="a"/><child link="b"/></joint>
    "#,
    );
    let report = importer()
        .with_mode(ImportMode::Strict)
        .read_bytes("inline.urdf", inline_xml.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.scene.materials.len(), 1);

    // Negative mass is rejected.
    let neg_mass = robot(
        r#"<link name="a"><inertial><mass value="-1"/><inertia ixx="1" ixy="0" ixz="0" iyy="1" iyz="0" izz="1"/></inertial></link>"#,
    );
    assert!(
        importer()
            .read_bytes("neg.urdf", neg_mass.as_bytes())
            .is_err()
    );
}
