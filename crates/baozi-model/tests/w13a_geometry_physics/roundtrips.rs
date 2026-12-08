use baozi::eval::audit::{
    AuditConfig, ContactAuditConfig, KinematicSweepConfig, analyze_kinematic_sweep,
    analyze_scene_contacts, audit_scene,
};
use baozi::eval::quality::analyze_scene_quality;
use baozi::formats::mjcf::{MjcfGeometryMode, MjcfOptions};
use baozi::scene::{
    GeometryRoleFlags as Roles, JointActuatorMode, KinematicJointKind, NodeId, Primitive,
};
use baozi::{
    AssetPath, ExportMode, ExportedAssets, Exporter, ImportMode, Importer, MemoryAssetIo, Scene,
};
use serde_json::{Value, json};

use super::fixtures::{
    close, compile, labeled_cube, machined_half_volume, pendulum, shaft_bore, two_material_bore,
};

fn named(scene: &Scene, name: &str) -> NodeId {
    scene
        .nodes_iter()
        .find_map(|(id, node)| (node.name.as_deref() == Some(name)).then_some(id))
        .unwrap()
}

fn reimport(assets: &ExportedAssets) -> Scene {
    let path = AssetPath::new(&assets.primary_name).unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), assets.primary.clone());
    for (name, bytes) in &assets.sidecars {
        io.insert(AssetPath::new(name).unwrap(), bytes.clone());
    }
    let mut mjcf_options = MjcfOptions::default();
    mjcf_options.geometry_mode = MjcfGeometryMode::AllGeoms;
    let result = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(mjcf_options)
        .read_asset(&io, &path)
        .unwrap();
    result.scene.validate().unwrap();
    result.scene
}

#[test]
fn seated_decal_cube_is_watertight_through_3mf_and_lint_flags_a_removed_triangle() {
    let mut scene = compile(&labeled_cube()).unwrap().scene;
    let (package, _) = Exporter::default()
        .export_to_memory("seated.3mf", &scene)
        .unwrap();
    let manufactured = analyze_scene_quality(&reimport(&package)).unwrap();
    assert!(manufactured.is_watertight);
    assert_eq!(manufactured.boundary_edges, 0);
    assert_eq!(manufactured.triangle_count, 24);

    let pristine = audit_scene(&scene, &AuditConfig::default(), None, None).unwrap();
    assert!(pristine.metrics.is_watertight);
    let stock = named(&scene, "stock");
    let solid = scene[stock]
        .mesh_instances
        .iter()
        .copied()
        .find(|id| scene[*id].collision_role == Roles::STRUCTURAL_VISUAL)
        .unwrap();
    let mesh = scene[solid].mesh;
    let primitive = &mut scene[mesh].primitives[0];
    let mut opened = Primitive::new(primitive.topology, primitive.positions.clone());
    opened.material = primitive.material;
    opened.indices = Some(primitive.indices.as_ref().unwrap()[3..].to_vec());
    *primitive = opened;

    let audit = audit_scene(&scene, &AuditConfig::default(), None, None).unwrap();
    assert!(!audit.metrics.is_watertight);
    assert_eq!(audit.metrics.boundary_edges, 3);
    assert!(
        audit
            .findings
            .iter()
            .any(|finding| finding.code == "quality.open_surface")
    );
}

#[test]
fn machined_group_has_exact_material_mass_without_overlapping_mass_solids() {
    let mut document = two_material_bore();
    document["roots"][0]["rigid_body"] = json!({"kind": "dynamic"});
    let scene = compile(&document).unwrap().scene;
    let body = scene[scene.roots[0]].rigid_body.unwrap();
    close(
        body.mass_kg,
        machined_half_volume() * (2700.0 + 8960.0),
        1e-12,
    );

    let mut config = AuditConfig::default();
    config.contacts.enabled = true;
    let audit = audit_scene(&scene, &config, None, None).unwrap();
    assert!(
        audit
            .findings
            .iter()
            .all(|finding| finding.code != "physics.overlapping_mass_solids"),
        "{:?}",
        audit.findings
    );
}

#[test]
fn thirty_micron_bore_clearance_passes_256_sampled_poses() {
    let config = KinematicSweepConfig {
        samples_per_joint: 255,
        ..KinematicSweepConfig::default()
    };
    for circumscribed in [false, true] {
        let scene = compile(&shaft_bore(circumscribed)).unwrap().scene;
        let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
        assert!(!report.incomplete, "{:?}", report.incomplete_reason);
        assert_eq!(report.pose_evaluations, 256);
        assert_eq!(
            report.passed, circumscribed,
            "{:?}",
            report.intersection_message
        );
        assert_eq!(report.collisions.is_empty(), circumscribed);
    }
}

#[test]
fn pendulum_keeps_site_and_joint_contracts_across_physics_formats() {
    let mut scene = compile(&pendulum()).unwrap().scene;
    let site = named(&scene, "tcp");
    let expected_pose = scene[site].local_transform_f64().to_matrix_f64();
    let expected_drive = scene[named(&scene, "upper_arm")]
        .joint
        .as_ref()
        .unwrap()
        .actuator;
    assert_eq!(expected_drive.unwrap().mode, JointActuatorMode::Position);

    // Exercise the contact tuple independently of MJCF's single sliding coefficient.
    let housing = scene.meshes[0].primitives[0].material.unwrap();
    let physics = scene[housing].physics.get_or_insert_with(Default::default);
    physics.static_friction = Some(0.75);
    physics.dynamic_friction = Some(0.375);
    physics.torsional_friction = Some(0.125);
    physics.rolling_friction = Some(0.015625);

    for name in ["pendulum.urdf", "pendulum.mjcf", "pendulum.usdz"] {
        let (assets, _) = Exporter::default().export_to_memory(name, &scene).unwrap();
        let restored = reimport(&assets);
        let tcp = &restored[named(&restored, "tcp")];
        assert!(
            tcp.rigid_body.is_none() && tcp.mesh_instances.is_empty(),
            "{name}"
        );
        assert_eq!(tcp.parent, Some(named(&restored, "forearm")), "{name}");
        let pose = tcp.local_transform_f64().to_matrix_f64();
        for (actual, expected) in pose
            .into_iter()
            .flatten()
            .zip(expected_pose.into_iter().flatten())
        {
            close(actual, expected, 1e-13);
        }

        let leader = restored[named(&restored, "upper_arm")]
            .joint
            .as_ref()
            .unwrap();
        let follower = restored[named(&restored, "forearm")]
            .joint
            .as_ref()
            .unwrap();
        let mimic = follower.mimic.as_ref().unwrap();
        assert_eq!(mimic.joint, "shoulder");
        assert_eq!(mimic.multiplier, -1.0);
        assert!(follower.actuator.is_none(), "{name}");

        if name.ends_with(".urdf") {
            let xml = std::str::from_utf8(&assets.primary).unwrap();
            assert!(xml.contains("<link name=\"tcp\"/>"));
            assert_eq!(tcp.joint.as_ref().unwrap().kind, KinematicJointKind::Fixed);
            assert_eq!(leader.limits.unwrap().velocity, Some(2.5));
            assert_eq!(leader.limits.unwrap().effort, Some(12.0));
        } else {
            assert!(tcp.is_site && tcp.joint.is_none(), "{name}");
            assert_eq!(leader.armature, Some(0.03125), "{name}");
            assert_eq!(leader.actuator, expected_drive, "{name}");
        }
        if name.ends_with(".mjcf") {
            let xml = std::str::from_utf8(&assets.primary).unwrap();
            let actuators = xml
                .split_once("<actuator>")
                .unwrap()
                .1
                .split_once("</actuator>")
                .unwrap()
                .0;
            assert_eq!(actuators.matches("<position ").count(), 1);
            assert!(actuators.contains("joint=\"shoulder\""));
            assert!(!actuators.contains("elbow"));
            assert!(xml.contains("friction=\"0.375 0.125 0.015625\""));
            assert!(
                restored
                    .materials
                    .iter()
                    .any(|material| material.physics.is_some_and(|physics| {
                        physics.static_friction == Some(0.375)
                            && physics.torsional_friction == Some(0.125)
                            && physics.rolling_friction == Some(0.015625)
                    }))
            );
        }
        assert_eq!(leader.damping, Some(0.0625), "{name}");
    }
}

#[test]
fn physics_export_rejects_non_rigid_pivots_in_both_export_modes() {
    let source = compile(&pendulum()).unwrap().scene;
    for link in ["base", "upper_arm"] {
        let mut scene = source.clone();
        let id = named(&scene, link);
        scene[id].rigid_body = None;
        for filename in ["pivot.mjcf", "pivot.usdz"] {
            for mode in [ExportMode::Strict, ExportMode::Lenient] {
                let error = Exporter::default()
                    .with_mode(mode)
                    .export_to_memory(filename, &scene)
                    .unwrap_err();
                assert_eq!(
                    error.code(),
                    "physics.joint_on_non_rigid_pivot",
                    "{filename}, {error}"
                );
            }
        }
    }
}

fn flange() -> Value {
    json!({
        "schema_version": 1,
        "defs": {
            "stock": {"op": "box", "size": [0.04, 0.03, 0.02]},
            "tool": {"op": "box", "size": [0.016, 0.024, 0.026]},
            "gap": {"op": "transform", "source": "tool", "transform": {"translate": [0, 0.008, 0]}},
            "flange": {"op": "boolean", "operation": "difference", "left": "stock", "right": "gap"},
            "proxy": {"op": "collision_proxy", "source": "flange", "kind": {"convex_hull": {}}},
            "probe": {"op": "box", "size": [0.004, 0.004, 0.004]}
        },
        "roots": [{"source": "flange", "name": "flange", "collision": "proxy", "rigid_body": {"kind": "static"}, "children": [
            {"source": "probe", "name": "probe", "transform": {"translate": [0, 0.008, 0]},
                "rigid_body": {"kind": "dynamic", "mass_kg": 0.01},
                "joint": {"name": "slide", "kind": "prismatic", "axis": [1, 0, 0],
                    "limits": {"lower_m": -0.002, "upper_m": 0.002}}}
        ]}]
    })
}

#[test]
fn compiled_hull_sealing_a_flange_cavity_is_reported_in_contact_and_sweep() {
    let mut document = flange();
    for has_proxy in [true, false] {
        if !has_proxy {
            document["roots"][0]
                .as_object_mut()
                .unwrap()
                .remove("collision");
        }
        let scene = compile(&document).unwrap().scene;
        let contacts =
            analyze_scene_contacts(&scene, &ContactAuditConfig::default(), None).unwrap();
        let sweep =
            analyze_kinematic_sweep(&scene, &KinematicSweepConfig::default(), None).unwrap();
        assert!(!sweep.incomplete, "{:?}", sweep.incomplete_reason);
        assert_eq!(sweep.passed, !has_proxy);
        let proofs = [
            contacts.report.collider_proxy_seals_cavity,
            sweep.collider_proxy_seals_cavity,
        ];
        for proof in proofs {
            assert_eq!(proof.is_some(), has_proxy);
            if let Some(proof) = proof {
                assert!(proof.hint.contains("convex_decomposition"));
                assert!(proof.links.contains(&named(&scene, "flange")));
                assert!(proof.links.contains(&named(&scene, "probe")));
                assert!(proof.witness_m.into_iter().all(f64::is_finite));
            }
        }
    }
}
