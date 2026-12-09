use std::collections::BTreeMap;

use baozi_core::{
    AuthoredTransform, GeometryRoleFilter, GeometryRoleFlags, JointLimits, KinematicJoint,
    KinematicJointKind, LogicalMesh, MeshInstanceId, Node, NodeId, Primitive, Quat, RigidBodyKind,
    RigidBodyPhysics, Scene, TopologyKind, Vec3,
};
use baozi_eval::{
    ColliderProxySealsCavity, ContactAuditConfig, KinematicSweepConfig, analyze_kinematic_sweep,
    analyze_scene_contacts,
    audit::{AuditConfig, AuditReport, audit_scene, audit_scene_at_pose},
    evaluate_joint_pose, visible_mesh_placements,
};

const CAVITY: &str = "physics.collider_proxy_seals_cavity";

#[test]
fn explicit_contact_role_filter_overrides_proxy_preference() {
    let mut scene = Scene::new();
    let a = scene.add_root_node(Node::new());
    let b = scene.add_root_node(Node::new());
    let visual = attach(
        &mut scene,
        a,
        cube([0.0; 3], [1.0; 3]),
        GeometryRoleFlags::STRUCTURAL_VISUAL,
    );
    let proxy = attach(
        &mut scene,
        a,
        cube([4.0; 3], [5.0; 3]),
        GeometryRoleFlags::COLLIDER_ONLY,
    );
    let obstacle = attach(
        &mut scene,
        b,
        cube([0.5; 3], [1.5; 3]),
        GeometryRoleFlags::STRUCTURAL_VISUAL,
    );
    let mut config = ContactAuditConfig::default();
    for (role, instances, intersections) in [
        (None, vec![proxy, obstacle], 0),
        (
            Some(GeometryRoleFilter::VisualOnly),
            vec![visual, obstacle],
            1,
        ),
        (Some(GeometryRoleFilter::CollisionOnly), vec![proxy], 0),
    ] {
        config.role_filter = role;
        let report = analyze_scene_contacts(&scene, &config, None)
            .unwrap()
            .report;
        assert_eq!(
            report
                .bodies
                .iter()
                .map(|body| body.instance.unwrap())
                .collect::<Vec<_>>(),
            instances
        );
        assert_eq!(report.status_counts.intersecting, intersections);
    }
}

fn attach(
    scene: &mut Scene,
    node: NodeId,
    primitive: Primitive,
    role: GeometryRoleFlags,
) -> MeshInstanceId {
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].collision_role = role;
    instance
}

fn cube([x0, y0, z0]: [f64; 3], [x1, y1, z1]: [f64; 3]) -> Primitive {
    let points = vec![
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    let mut primitive = Primitive::new(TopologyKind::Triangles, points.into());
    primitive.indices = Some(vec![
        0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ]);
    primitive
}

fn rigid_node(name: &str) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        1.0,
        [0.0; 3],
        [1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
    ));
    node
}

fn translation(offset: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: offset.into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn contact_audit() -> AuditConfig {
    let mut config = AuditConfig::default();
    config.contacts.enabled = true;
    config
}

fn has_finding(report: &AuditReport, code: &str) -> bool {
    report.findings.iter().any(|finding| finding.code == code)
}

fn remove_first_triangle(scene: &mut Scene, instance: MeshInstanceId) {
    let mesh = scene[instance].mesh;
    scene[mesh].primitives[0]
        .indices
        .as_mut()
        .unwrap()
        .drain(..3);
}

#[test]
fn watertightness_measures_manufacturable_surfaces_even_with_a_closed_proxy() {
    let mut scene = Scene::new();
    let link = scene.add_root_node(rigid_node("housing"));
    let solid = attach(
        &mut scene,
        link,
        cube([0.0; 3], [1.0; 3]),
        GeometryRoleFlags::STRUCTURAL_VISUAL,
    );
    attach(
        &mut scene,
        link,
        cube([0.0; 3], [1.0; 3]),
        GeometryRoleFlags::COLLIDER_ONLY,
    );
    attach(
        &mut scene,
        link,
        Primitive::new(
            TopologyKind::TriangleFan,
            vec![
                [0.0, 0.0, 1.01],
                [1.0, 0.0, 1.01],
                [1.0, 1.0, 1.01],
                [0.0, 1.0, 1.01],
            ]
            .into(),
        ),
        GeometryRoleFlags::DECAL_OVERLAY,
    );

    let config = AuditConfig::default();
    let whole = audit_scene(&scene, &config, None, None).unwrap();
    assert!(whole.metrics.is_watertight);
    assert_eq!(whole.metrics.surface_area, 6.0);
    assert!(!has_finding(&whole, "quality.open_surface"));

    remove_first_triangle(&mut scene, solid);
    let open = audit_scene(&scene, &config, None, None).unwrap();
    assert!(!open.metrics.is_watertight);
    assert_eq!(open.metrics.boundary_edges, 3);
    assert!(has_finding(&open, "quality.open_surface"));
}

#[test]
fn visual_only_geometry_is_visible_without_contributing_contact_or_mass() {
    let mut scene = Scene::new();
    let link = scene.add_root_node(rigid_node("housing"));
    let obstacle = scene.add_root_node(rigid_node("obstacle"));
    let structural = attach(
        &mut scene,
        link,
        cube([0.0; 3], [1.0; 3]),
        GeometryRoleFlags::VISUAL | GeometryRoleFlags::STRUCTURAL_MASS,
    );
    let overlay = attach(
        &mut scene,
        link,
        cube([0.75, 0.2, 0.2], [3.25, 0.8, 0.8]),
        GeometryRoleFlags::DECAL_OVERLAY,
    );
    let obstacle = attach(
        &mut scene,
        obstacle,
        cube([3.0, 0.0, 0.0], [4.0, 1.0, 1.0]),
        GeometryRoleFlags::STRUCTURAL_VISUAL,
    );
    let visible: Vec<_> = visible_mesh_placements(&scene, None, None)
        .unwrap()
        .map(|source| source.unwrap().1.unwrap())
        .collect();
    assert_eq!(visible, [structural, overlay, obstacle]);

    let config = contact_audit();
    let report = audit_scene(&scene, &config, None, None).unwrap();
    let contacts = report.contacts.as_ref().unwrap();
    assert_eq!(contacts.body_count, 2);
    assert_eq!(contacts.bodies[0].instance, Some(structural));
    assert_eq!(contacts.status_counts.disjoint, 1);
    assert!(!has_finding(&report, "physics.overlapping_mass_solids"));

    scene[overlay].collision_role = GeometryRoleFlags::STRUCTURAL_MASS;
    let mass_only = audit_scene(&scene, &config, None, None).unwrap();
    assert_eq!(mass_only.contacts.as_ref().unwrap().body_count, 2);
    assert!(has_finding(&mass_only, "physics.overlapping_mass_solids"));
}

fn square_tube() -> Primitive {
    let mut points = Vec::new();
    for (radius, z) in [(2.0, -1.0), (2.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
        points.extend([
            [-radius, -radius, z],
            [radius, -radius, z],
            [radius, radius, z],
            [-radius, radius, z],
        ]);
    }
    let mut indices = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        for [a, b, c, d] in [
            [i, j, j + 4, i + 4],
            [i + 8, i + 12, j + 12, j + 8],
            [i, i + 8, j + 8, j],
            [i + 4, j + 4, j + 12, i + 12],
        ] {
            indices.extend([a, b, c, a, c, d]);
        }
    }
    let mut primitive = Primitive::new(TopologyKind::Triangles, points.into());
    primitive.indices = Some(indices);
    primitive
}

fn flange_and_shaft() -> (Scene, NodeId, NodeId, MeshInstanceId) {
    let mut scene = Scene::new();
    let flange = scene.add_root_node(rigid_node("flange"));
    let mut shaft = rigid_node("shaft");
    shaft.transform = translation([0.0, 0.0, 2.0]);
    let mut joint = KinematicJoint::new("insert", KinematicJointKind::Prismatic, [0.0, 0.0, 1.0]);
    joint.limits = Some(JointLimits::new(-2.0, 0.0));
    shaft.joint = Some(joint);
    let shaft = scene.add_child_node(flange, shaft).unwrap();
    let flange_shell = attach(
        &mut scene,
        flange,
        square_tube(),
        GeometryRoleFlags::STRUCTURAL_VISUAL,
    );
    attach(
        &mut scene,
        flange,
        cube([-2.0, -2.0, -1.0], [2.0, 2.0, 1.0]),
        GeometryRoleFlags::COLLIDER_ONLY,
    );
    attach(
        &mut scene,
        shaft,
        cube([0.25, 0.25, -0.25], [0.5, 0.5, 0.25]),
        GeometryRoleFlags::SOLID_DEFAULT,
    );
    (scene, flange, shaft, flange_shell)
}

fn audit_inserted(scene: &Scene, config: &AuditConfig) -> AuditReport {
    let pose = evaluate_joint_pose(scene, &BTreeMap::from([("insert", -2.0)]), None).unwrap();
    audit_scene_at_pose(scene, &pose, config, None, None).unwrap()
}

#[test]
fn sealed_bore_reports_proxy_containment_even_without_retained_pair_examples() {
    let (scene, flange, shaft, _) = flange_and_shaft();
    let mut config = contact_audit();
    config.contacts.max_reported_pairs = 0;
    let rest = analyze_scene_contacts(&scene, &ContactAuditConfig::default(), None).unwrap();
    assert_eq!(rest.report.status_counts.disjoint, 1);
    let report = audit_inserted(&scene, &config);
    let contacts = report.contacts.as_ref().unwrap();
    assert!(contacts.pairs.is_empty());
    assert_eq!(contacts.status_counts.intersecting, 1);
    let cavity = contacts.collider_proxy_seals_cavity.as_ref().unwrap();
    assert_eq!(cavity.links, [flange, shaft]);
    assert_eq!(cavity.pose_index, None);
    assert!(cavity.witness_m.into_iter().all(f64::is_finite));
    assert!(has_finding(&report, "contact.intersecting"));
    let finding = report
        .findings
        .iter()
        .find(|finding| finding.code == CAVITY)
        .unwrap();
    assert!(finding.message.contains("flange") && finding.message.contains("shaft"));
    assert!(
        finding
            .hint
            .as_deref()
            .unwrap()
            .contains("convex_decomposition")
    );
}

#[test]
fn sweep_reports_the_cavity_at_the_inserted_pose_and_keeps_the_failed_collision_gate() {
    let (scene, flange, shaft, _) = flange_and_shaft();
    let mut config = KinematicSweepConfig {
        samples_per_joint: 2,
        ..KinematicSweepConfig::default()
    };
    let report = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!report.passed && !report.incomplete);
    assert_eq!(report.pose_evaluations, 3);
    assert_eq!(report.collisions.len(), 1);
    assert_eq!(report.collisions[0].joint_values["insert"], -2.0);
    let proof = report.collider_proxy_seals_cavity.unwrap();
    assert_eq!(ColliderProxySealsCavity::CODE, CAVITY);
    assert_eq!(proof.links, [flange, shaft]);
    assert_eq!(proof.pose_index, Some(1));
    assert!(proof.hint.contains("convex_decomposition"));
    let [x, y, z] = proof.witness_m;
    assert!((0.25..=0.5).contains(&x) && (0.25..=0.5).contains(&y) && z.abs() <= 1.0);

    config.contacts.max_reported_pairs = 0;
    let no_examples = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!no_examples.passed && no_examples.incomplete);
    assert!(no_examples.collisions.is_empty());
    assert_eq!(no_examples.collider_proxy_seals_cavity, Some(proof));

    config.contacts.max_reported_pairs = 1;
    config.contacts.max_candidate_pairs = 1;
    let budgeted = analyze_kinematic_sweep(&scene, &config, None).unwrap();
    assert!(!budgeted.passed && !budgeted.incomplete);
    assert_eq!(budgeted.collisions.len(), 1);
    assert!(budgeted.collider_proxy_seals_cavity.is_none());
}

#[test]
fn a_cavity_requires_complete_closed_geometry_on_both_links() {
    let (scene, flange, shaft, shell) = flange_and_shaft();
    let mut missing = scene.clone();
    missing[shell].collision_role = GeometryRoleFlags::DECAL_OVERLAY;
    let mut open = scene.clone();
    remove_first_triangle(&mut open, shell);
    let mut interference = scene.clone();
    interference[shaft].transform = translation([1.0, 0.0, 2.0]);
    let mut extra = scene;
    attach(
        &mut extra,
        flange,
        cube([0.1, 0.1, -0.5], [0.8, 0.8, 0.5]),
        GeometryRoleFlags::STRUCTURAL_VISUAL,
    );
    let config = contact_audit();
    let mut capped = config.clone();
    capped.contacts.max_bodies = 2;
    for (scene, config) in [
        (&missing, &config),
        (&open, &config),
        (&interference, &config),
        (&extra, &config),
        (&extra, &capped),
    ] {
        let report = audit_inserted(scene, config);
        assert!(has_finding(&report, "contact.intersecting"));
        assert!(!has_finding(&report, CAVITY));
    }
}
