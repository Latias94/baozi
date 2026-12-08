#![cfg(feature = "mjcf")]
#![forbid(unsafe_code)]
//! MJCF mass properties, joint frames, and contact materials.

use std::f64::consts::{FRAC_PI_2, PI};

use baozi_core::{
    AuthoredTransform, JointActuatorMode, KinematicJointKind, Mat4, MetadataMap, MetadataValue,
    NodeId, Quat, RigidBodyKind, Scene, Vec3,
};
use baozi_format_robotics::{MjcfGeometryMode, MjcfImporter, MjcfOptions};
use baozi_import::{AssetPath, ImportErrorKind, ImportMode, Importer, MemoryAssetIo};

#[path = "mjcf/triangle.rs"]
mod triangle;

fn importer() -> Importer {
    Importer::default().with_format(MjcfImporter)
}

fn node(scene: &Scene, name: &str) -> NodeId {
    scene
        .nodes_iter()
        .find_map(|(id, node)| (node.name.as_deref() == Some(name)).then_some(id))
        .unwrap_or_else(|| panic!("missing node {name}"))
}

fn joint_item<'a>(scene: &'a Scene, body: &str) -> &'a MetadataMap {
    let MetadataValue::Array(items) = &scene[node(scene, body)].metadata["mjcf.joint.items"] else {
        panic!("expected joint items for {body}");
    };
    let [MetadataValue::Map(item)] = items.as_slice() else {
        panic!("expected one joint for {body}");
    };
    item
}

fn assert_close<const N: usize>(actual: [f64; N], expected: [f64; N]) {
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() < 1e-11, "{actual:?} != {expected:?}");
    }
}

fn assert_position(actual: Vec3, expected: [f32; 3]) {
    assert!(
        (actual - Vec3::from(expected)).length() < 1e-5,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn folds_framed_hinge_pivot_and_preserves_rest_attachments() {
    let xml = br#"
      <mujoco><worldbody><frame pos="1 -2 0" euler="0 0 90">
        <body name="arm" pos="0 1 0">
          <frame pos="2 -1 0" euler="0 0 90">
            <joint name="hinge" pos="0 1 0" range="-90 90"/>
          </frame>
          <frame pos="1 -1 0">
            <inertial pos="2 0 -2" mass="4" diaginertia="1 2 3"/>
          </frame>
          <geom name="ball" size="0.2" pos="2 -1 0"/>
          <frame pos="2 -1 0">
            <site name="marker"/>
            <camera name="view" pos="0 0 1"/>
            <light name="lamp" pos="0 0 2"/>
          </frame>
          <body name="child" pos="2 -1 0.5">
            <geom name="tip" size="0.1" pos="0 1 0"/>
          </body>
        </body>
      </frame></worldbody></mujoco>"#;
    let scene = importer()
        .with_mode(ImportMode::Strict)
        .read_bytes("pivot.mjcf", xml)
        .unwrap()
        .scene;
    scene.validate().unwrap();
    let arm = node(&scene, "arm");
    let joint = scene[arm].joint.as_ref().unwrap();
    assert_eq!(joint.kind, KinematicJointKind::Revolute);
    assert_close(joint.axis, [0.0, 0.0, 1.0]);
    let inertial = scene[arm].rigid_body.unwrap();
    assert_eq!(inertial.mass_kg, 4.0);
    assert_close(inertial.center_of_mass, [2.0, 0.0, -2.0]);
    assert_close(inertial.inertia_tensor, [1.0, 2.0, 3.0, 0.0, 0.0, 0.0]);

    let rest = scene.compute_world_transforms();
    for (name, expected) in [
        ("arm", [1.0, -1.0, 0.0]),
        ("ball", [1.0, 0.0, 0.0]),
        ("marker", [1.0, 0.0, 0.0]),
        ("view", [1.0, 0.0, 1.0]),
        ("lamp", [1.0, 0.0, 2.0]),
        ("child", [1.0, 0.0, 0.5]),
        ("tip", [0.0, 0.0, 0.5]),
    ] {
        assert_position(
            rest[node(&scene, name)].transform_point3(Vec3::ZERO),
            expected,
        );
    }
    let (sin, cos) = (FRAC_PI_2 * 0.5).sin_cos();
    let [x, y, z] = joint.axis.map(|value| (value * sin) as f32);
    let rotation = Mat4::from_trs(Vec3::ZERO, Quat::from_xyzw(x, y, z, cos as f32), Vec3::ONE);
    let mut locals = scene
        .nodes
        .iter()
        .map(|node| node.transform)
        .collect::<Vec<_>>();
    locals[arm.index()] = AuthoredTransform::Matrix(scene[arm].transform.to_matrix() * rotation);
    let swung = scene.compute_world_transforms_with(&locals);
    for (name, expected) in [
        ("arm", [1.0, -1.0, 0.0]),
        ("ball", [0.0, -1.0, 0.0]),
        ("child", [0.0, -1.0, 0.5]),
        ("tip", [0.0, -2.0, 0.5]),
    ] {
        assert_position(
            swung[node(&scene, name)].transform_point3(Vec3::ZERO),
            expected,
        );
    }
}

#[test]
fn rebases_joint_limits_from_mjcf_references_in_si_units() {
    let xml = br#"
      <mujoco><default><joint ref="30"/></default><worldbody>
        <body name="hinged"><joint name="hinge" range="-90 90"/></body>
        <body name="sliding" pos="1 2 0">
          <joint name="slide" type="slide" pos="2 -1 0" range="-1 3" ref="0.5"/>
          <geom name="slider_geom" size="0.2" pos="1 1 0"/>
        </body>
      </worldbody></mujoco>"#;
    let scene = importer().read_bytes("reference.mjcf", xml).unwrap().scene;
    for (name, reference, expected_bounds, raw_bounds) in [
        (
            "hinged",
            30_f64.to_radians(),
            [-2.0 * PI / 3.0, PI / 3.0],
            [-FRAC_PI_2 as f32, FRAC_PI_2 as f32],
        ),
        ("sliding", 0.5, [-1.5, 2.5], [-1.0, 3.0]),
    ] {
        let body = &scene[node(&scene, name)];
        let joint = body.joint.as_ref().unwrap();
        assert_eq!(joint.qpos0, Some(reference));
        let limits = joint.limits.unwrap();
        assert_close([limits.lower, limits.upper], expected_bounds);
        assert_eq!(
            body.metadata["mjcf.joint.ref"],
            MetadataValue::Float(reference)
        );
        let item = joint_item(&scene, name);
        assert_eq!(item["ref"], MetadataValue::Float(reference));
        assert_eq!(item["range"], MetadataValue::Vec2(raw_bounds));
    }
    let worlds = scene.compute_world_transforms();
    assert_position(
        worlds[node(&scene, "sliding")].transform_point3(Vec3::ZERO),
        [3.0, 1.0, 0.0],
    );
    assert_position(
        worlds[node(&scene, "slider_geom")].transform_point3(Vec3::ZERO),
        [2.0, 3.0, 0.0],
    );
}

#[test]
fn recovers_joint_output_gains_limits_and_absolute_mimic_offset() {
    let xml = br#"
      <mujoco><compiler angle="radian"/><worldbody>
        <body name="follower"><joint name="coupled" ref="-0.25"/></body>
        <body name="leader"><joint name="drive" range="0.25 1.75" ref="0.75"/></body>
        <body name="position"><joint name="servo" range="0.25 1.75" ref="0.75"/></body>
        <body name="motor"><joint name="spin"/></body>
      </worldbody><equality>
        <joint joint1="coupled" joint2="drive" polycoef="-0.0625 -0.5 0 0 0"/>
      </equality><actuator>
        <velocity joint="drive" gear="-2" kv="1.25" forcerange="-4 4" ctrlrange="-6 6"/>
        <position joint="servo" gear="-2" kp="12.5" kv="1.25" forcerange="-4 4" ctrlrange="-3.5 -0.5"/>
        <motor joint="spin" gear="-4" forcerange="-3 3" ctrlrange="-2 2"/>
      </actuator></mujoco>"#;
    let scene = importer()
        .with_mode(ImportMode::Strict)
        .read_bytes("actuators.mjcf", xml)
        .unwrap()
        .scene;
    let joint = |name| scene[node(&scene, name)].joint.as_ref().unwrap();
    let leader = joint("leader");
    let follower = joint("follower");
    let velocity = leader.actuator.unwrap();
    assert_eq!(velocity.mode, JointActuatorMode::Velocity);
    assert_eq!(velocity.gear, Some(-2.0));
    assert_eq!(velocity.kd, Some(5.0));
    assert_eq!(velocity.effort, Some(8.0));
    let limits = leader.limits.unwrap();
    assert_eq!([limits.lower, limits.upper], [-0.5, 1.0]);
    assert_eq!(limits.velocity, Some(3.0));
    let position = joint("position").actuator.unwrap();
    assert_eq!(position.mode, JointActuatorMode::Position);
    assert_eq!(position.gear, Some(-2.0));
    assert_eq!(position.kp, Some(50.0));
    assert_eq!(position.kd, Some(5.0));
    assert_eq!(position.effort, Some(8.0));
    let motor = joint("motor").actuator.unwrap();
    assert_eq!(motor.mode, JointActuatorMode::Torque);
    assert_eq!(motor.effort, Some(8.0));
    let mimic = follower.mimic.as_ref().unwrap();
    assert_eq!(mimic.joint, "drive");
    assert_eq!(mimic.multiplier, -0.5);
    assert_eq!(mimic.offset, 0.0625);
    assert_eq!(mimic.displacement_offset(leader, follower), -0.0625);
}

#[test]
fn anchors_top_level_joints_and_names_unnamed_joints_deterministically() {
    let xml = br#"
      <mujoco><worldbody>
        <body name="first"><joint/></body>
        <frame><body name="second"><joint type="slide"/></body></frame>
        <body name="authored"><joint name="mjcf_joint_0"/></body>
        <body name="floating"><freejoint name="mjcf_joint_1"/></body>
        <body name="ball"><joint name="ball_joint" type="ball"/></body>
        <body name="fixed"/>
      </worldbody></mujoco>"#;
    let load = || {
        importer()
            .with_mode(ImportMode::Strict)
            .read_bytes("world.mjcf", xml)
            .unwrap()
            .scene
    };
    let scene = load();
    let again = load();
    let world = scene[node(&scene, "first")].parent.unwrap();
    let anchor = &scene[world];
    assert!(anchor.parent.is_none());
    assert_eq!(anchor.transform, AuthoredTransform::IDENTITY);
    assert_eq!(anchor.rigid_body.unwrap().kind, RigidBodyKind::Static);
    assert_eq!(anchor.children.len(), 3);
    for (body, expected) in [
        ("first", "mjcf_joint_2"),
        ("second", "mjcf_joint_3"),
        ("authored", "mjcf_joint_0"),
    ] {
        let child = &scene[node(&scene, body)];
        assert_eq!(child.parent, Some(world));
        assert_eq!(child.joint.as_ref().unwrap().name, expected);
        assert_eq!(child.joint, again[node(&again, body)].joint);
    }
    for (name, kind) in [("floating", "free"), ("ball", "ball")] {
        let body = &scene[node(&scene, name)];
        assert!(body.parent.is_none() && body.joint.is_none());
        assert_eq!(
            joint_item(&scene, name)["type"],
            MetadataValue::String(kind.into())
        );
    }
    assert!(scene[node(&scene, "fixed")].parent.is_none());
    scene.validate().unwrap();
}

#[test]
fn reports_duplicate_joint_names_and_preserves_source_items() {
    let xml = br#"
      <mujoco><worldbody>
        <body name="left"><joint name="reused" pos="1 0 0"/></body>
        <body name="right"><joint name="reused" type="slide" pos="0 2 0"/></body>
      </worldbody></mujoco>"#;
    let strict = importer()
        .with_mode(ImportMode::Strict)
        .read_bytes("duplicate.mjcf", xml)
        .unwrap_err();
    assert!(matches!(strict.kind(), ImportErrorKind::InvalidData { .. }));
    let report = importer()
        .with_mode(ImportMode::Lenient)
        .read_bytes("duplicate.mjcf", xml)
        .unwrap();
    let [diagnostic] = report.diagnostics.as_slice() else {
        panic!(
            "expected one duplicate diagnostic, got {:?}",
            report.diagnostics
        );
    };
    assert_eq!(diagnostic.code, "mjcf.duplicate_joint");
    for name in ["reused", "left", "right"] {
        assert!(strict.to_string().contains(name));
        assert!(diagnostic.message.contains(name));
    }
    for (name, position) in [("left", [1.0, 0.0, 0.0]), ("right", [0.0, 2.0, 0.0])] {
        let body = &report.scene[node(&report.scene, name)];
        assert!(body.joint.is_none());
        assert_eq!(body.transform, AuthoredTransform::IDENTITY);
        let source = joint_item(&report.scene, name);
        assert_eq!(source["name"], MetadataValue::String("reused".into()));
        assert_eq!(source["pos"], MetadataValue::Vec3(position));
    }
    report.scene.validate().unwrap();
}

#[test]
fn derives_analytic_inertia_independently_of_geometry_selection() {
    let xml = br#"
      <mujoco><compiler inertiagrouprange="0 4"/>
      <default><default class="light"><geom density="2"/></default></default>
      <worldbody>
        <body name="sphere"><freejoint/>
          <geom size="0.12500000001" pos="0.123456789012 0 0" group="3" contype="0" conaffinity="0"/>
        </body>
        <body name="base">
          <body name="box"><joint name="box_joint"/>
            <geom type="box" size="1 2 3" quat="1 0 0 0.5" mass="12" density="0"/>
          </body>
          <body name="cylinder" childclass="light"><joint type="slide"/>
            <geom type="cylinder" size="0.5" fromto="-1 2 0 3 2 0"/>
          </body>
          <body name="capsule"><joint/>
            <geom type="capsule" size="1 2" euler="90 0 0" mass="16"/>
          </body>
          <body name="combined"><joint pos="1 -1 0"/>
            <geom size="1" mass="2"/>
            <frame pos="2 2 0"><geom size="1" mass="6" group="4"/></frame>
            <geom size="1" density="0" pos="99 0 0"/>
            <geom size="1" mass="100" group="5"/>
            <body pos="100 0 0"><geom size="1" mass="500"/></body>
          </body>
        </body>
      </worldbody></mujoco>"#;
    let sphere_r = 0.12500000001_f64;
    let sphere_m = 1000.0 * 4.0 * PI / 3.0 * sphere_r.powi(3);
    let sphere_i = 0.4 * sphere_m * sphere_r.powi(2);
    let cyl_m = 2.0 * PI;
    let cyl_i = cyl_m * 67.0 / 48.0;
    for mode in [
        MjcfGeometryMode::VisualOnly,
        MjcfGeometryMode::AllGeoms,
        MjcfGeometryMode::GroupFilter(vec![3]),
    ] {
        let report = importer()
            .with_mode(ImportMode::Strict)
            .with_option(MjcfOptions::default().with_geometry_mode(mode))
            .read_bytes("mass.mjcf", xml)
            .unwrap();
        assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
        for (name, mass, center, inertia) in [
            ("box", 12.0, [0.0; 3], [44.32, 47.68, 20.0, 5.76, 0.0, 0.0]),
            (
                "sphere",
                sphere_m,
                [0.123456789012, 0.0, 0.0],
                [sphere_i, sphere_i, sphere_i, 0.0, 0.0, 0.0],
            ),
            (
                "cylinder",
                cyl_m,
                [1.0, 2.0, 0.0],
                [cyl_m / 8.0, cyl_i, cyl_i, 0.0, 0.0, 0.0],
            ),
            ("capsule", 16.0, [0.0; 3], [42.6, 7.6, 42.6, 0.0, 0.0, 0.0]),
            (
                "combined",
                8.0,
                [0.5, 2.5, 0.0],
                [9.2, 9.2, 15.2, -6.0, 0.0, 0.0],
            ),
        ] {
            let body = report.scene[node(&report.scene, name)].rigid_body.unwrap();
            assert_eq!(body.kind, RigidBodyKind::Dynamic);
            assert_close([body.mass_kg], [mass]);
            assert_close(body.center_of_mass, center);
            assert_close(body.inertia_tensor, inertia);
        }
        report.scene.validate().unwrap();
    }
}

#[test]
fn diagnoses_unavailable_inertia_and_honors_explicit_or_massless_geometry() {
    let xml = |mesh_properties| {
        format!(
            r#"<mujoco><worldbody><body name="tool"><joint/>
          <geom size="1" mass="2"/>
          <geom name="hull" type="mesh" mesh="part" group="3" {mesh_properties}/>
        </body></worldbody></mujoco>"#
        )
    };
    let unsupported = xml("");
    let report = importer()
        .read_bytes("inertia.mjcf", unsupported.as_bytes())
        .unwrap();
    assert!(
        report.scene[node(&report.scene, "tool")]
            .rigid_body
            .is_none()
    );
    assert_eq!(report.diagnostics[0].code, "mjcf.derived_inertia");
    assert!(report.diagnostics[0].message.contains("mesh"));
    let strict = importer().with_mode(ImportMode::Strict);
    let error = strict
        .read_bytes("inertia.mjcf", unsupported.as_bytes())
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    assert!(error.to_string().contains("inertia"));
    assert!(error.to_string().contains("mesh"));

    let roundtrip = br#"<mujoco>
      <asset><mesh name="part" file="part.stl"/></asset>
      <worldbody><body name="tool"><joint/>
        <inertial pos="0 0 0" mass="3" diaginertia="1 2 3"/>
        <geom type="mesh" mesh="part" group="3"/>
      </body></worldbody></mujoco>"#;
    let mut io = MemoryAssetIo::new();
    let primary = AssetPath::new("inertia.mjcf").unwrap();
    io.insert(primary.clone(), roundtrip.as_slice());
    io.insert(
        AssetPath::new("part.stl").unwrap(),
        b"triangle data".as_slice(),
    );
    let report = importer()
        .with_format(triangle::TriangleImporter { path: "part.stl" })
        .with_mode(ImportMode::Strict)
        .with_option(MjcfOptions::default().with_geometry_mode(MjcfGeometryMode::AllGeoms))
        .read_asset(&io, &primary)
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(
        report.scene[node(&report.scene, "tool")]
            .rigid_body
            .unwrap()
            .mass_kg,
        3.0
    );
    assert_eq!(report.scene.mesh_instances.len(), 1);
    report.scene.validate().unwrap();

    let massless = xml(r#"mass="0""#);
    let report = strict
        .read_bytes("inertia.mjcf", massless.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    assert_eq!(
        report.scene[node(&report.scene, "tool")]
            .rigid_body
            .unwrap()
            .mass_kg,
        2.0
    );
}

#[test]
fn projects_geom_friction_and_deduplicates_identical_tuples() {
    let xml = br#"
      <mujoco>
        <default><geom size="1" friction="0.7 0.01 0.02" material="coat"/></default>
        <asset><material name="coat"/></asset>
        <worldbody>
          <geom name="inherited"/>
          <geom name="same_tuple" friction="0.7 0.01 0.02"/>
          <geom name="different_torsion" friction="0.7 0.2 0.3"/>
          <geom name="different_slide" friction="0.9"/>
          <geom name="hidden_visual" group="3" contype="0" conaffinity="0"/>
        </worldbody>
      </mujoco>"#;
    let scene = importer().read_bytes("friction.mjcf", xml).unwrap().scene;
    let material = |name| {
        let geom = &scene[node(&scene, name)];
        let mesh = scene[geom.mesh_instances[0]].mesh;
        scene[mesh].primitives[0].material.unwrap()
    };
    assert_eq!(material("inherited"), material("same_tuple"));
    assert_ne!(material("inherited"), material("different_torsion"));
    assert_ne!(material("inherited"), material("different_slide"));
    for (name, sliding, raw) in [
        ("inherited", 0.7, [0.7, 0.01, 0.02]),
        ("different_torsion", 0.7, [0.7, 0.2, 0.3]),
        ("different_slide", 0.9, [0.9, 0.01, 0.02]),
    ] {
        let physics = scene[material(name)].physics.unwrap();
        assert_eq!(physics.static_friction, Some(sliding));
        assert_eq!(physics.dynamic_friction, Some(sliding));
        assert_eq!(physics.torsional_friction, Some(raw[1]));
        assert_eq!(physics.rolling_friction, Some(raw[2]));
        let geom = &scene[node(&scene, name)];
        assert_eq!(
            geom.metadata["mjcf.geom.friction"],
            MetadataValue::Vec3(raw.map(|value| value as f32))
        );
        assert_eq!(geom.metadata["mjcf.geom.contype"], MetadataValue::Int(1));
    }
    assert!(
        !scene
            .metadata
            .contains_key("baozi.robotics.collision_omitted")
    );
    scene.validate().unwrap();
}
