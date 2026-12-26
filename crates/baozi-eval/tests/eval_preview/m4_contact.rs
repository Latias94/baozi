use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AuthoredTransform, LogicalMesh, Material, MeshInstanceId, Node, NodeId, Primitive, Quat, Scene,
    TopologyKind, Vec3,
};
use baozi_eval::{
    ContactAuditConfig, ContactAuditReport, ContactClassification, ContactPairReport,
    ContactUnknownReason, SceneEvaluator, ScenePose, analyze_scene_contacts,
    audit::{AuditConfig, AuditReport, AuditSeverity, audit_scene},
};

#[path = "../m4_contact/counterbore.rs"]
mod counterbore;
#[path = "../m4_contact/mating.rs"]
mod mating;
#[path = "../m4_contact/mating_regions.rs"]
mod mating_regions;
#[path = "../m4_contact/occupancy.rs"]
mod occupancy;
#[path = "../m4_contact/planar_patch.rs"]
mod planar_patch;
#[path = "../m4_contact/pose.rs"]
mod pose;
#[path = "../m4_contact/preview.rs"]
mod preview;
#[path = "../m4_contact/report.rs"]
mod report;

const BOX_SIDES: [[u32; 4]; 6] = [
    [0, 3, 2, 1],
    [4, 5, 6, 7],
    [0, 1, 5, 4],
    [2, 3, 7, 6],
    [0, 4, 7, 3],
    [1, 2, 6, 5],
];

fn box_corners([x0, y0, z0]: [f64; 3], [x1, y1, z1]: [f64; 3]) -> [[f64; 3]; 8] {
    [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ]
}

fn box_primitive(corners: [[f64; 3]; 8], flip_diagonals: bool) -> Primitive {
    let mut primitive = Primitive::new(TopologyKind::Triangles, corners.to_vec().into());
    primitive.indices = Some(
        BOX_SIDES
            .into_iter()
            .flat_map(|[first, second, third, fourth]| {
                if flip_diagonals {
                    [first, second, fourth, second, third, fourth]
                } else {
                    [first, second, third, first, third, fourth]
                }
            })
            .collect(),
    );
    primitive
}

fn cuboid(min: [f64; 3], max: [f64; 3]) -> Primitive {
    box_primitive(box_corners(min, max), false)
}

fn triangle(positions: [[f64; 3]; 3]) -> Primitive {
    Primitive::new(TopologyKind::Triangles, positions.to_vec().into())
}

fn tetrahedron(positions: [[f64; 3]; 4]) -> Primitive {
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.to_vec().into());
    primitive.indices = Some(vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3]);
    primitive
}

fn attach(scene: &mut Scene, node: NodeId, primitives: Vec<Primitive>) -> MeshInstanceId {
    let mesh = scene.add_mesh(LogicalMesh::new(primitives));
    scene.add_mesh_instance(node, mesh).unwrap()
}

fn instanced_pair(first: Vec<Primitive>, second: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    let node_a = scene.add_root_node(Node::new());
    let node_b = scene.add_root_node(Node::new());
    attach(&mut scene, node_a, first);
    attach(&mut scene, node_b, second);
    scene
}

fn translation(offset: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: offset.into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn translated_node(offset: [f32; 3]) -> Node {
    let mut node = Node::new();
    node.transform = translation(offset);
    node
}

fn sample_end(scene: &mut Scene, channel: AnimationChannel) -> ScenePose {
    let clip = scene.add_animation(AnimationClip::new(1.0, vec![channel]));
    let mut pose = ScenePose::from_rest(scene).unwrap();
    SceneEvaluator::new()
        .evaluate_clip(scene, clip, 1.0, &mut pose)
        .unwrap();
    pose
}

fn sample_translation(scene: &mut Scene, node: NodeId, from: [f32; 3], to: [f32; 3]) -> ScenePose {
    sample_end(
        scene,
        AnimationChannel::new(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![from, to]),
        ),
    )
}

fn analyze(scene: &Scene) -> ContactAuditReport {
    analyze_scene_contacts(scene, &ContactAuditConfig::default(), None)
        .unwrap()
        .report
}

fn only_pair(report: &ContactAuditReport) -> &ContactPairReport {
    let [pair] = report.pairs.as_slice() else {
        panic!("expected one pair in {:?}", report.pairs);
    };
    assert_eq!(report.bodies.len(), 2);
    assert_eq!((pair.body_a, pair.body_b), (0, 1));
    pair
}

fn contact_audit_config() -> AuditConfig {
    let mut config = AuditConfig::default();
    config.contacts.enabled = true;
    config
}

fn has_finding(report: &AuditReport, code: &str) -> bool {
    report.findings.iter().any(|finding| finding.code == code)
}

fn assert_finding(report: &AuditReport, code: &str, severity: AuditSeverity) {
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.code == code && finding.severity == severity),
        "expected {code} at {severity:?} in {:?}",
        report.findings
    );
}

#[track_caller]
fn assert_close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "expected {expected} within {tolerance}, got {actual}"
    );
}

#[track_caller]
fn assert_point(actual: [f64; 3], expected: [f64; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert_close(actual, expected, 1e-12);
    }
}

fn check_box_classification(
    name: &str,
    left: [[f64; 3]; 8],
    right: [[f64; 3]; 8],
    expected: ContactClassification,
) {
    for (swapped, [first, second]) in [[left, right], [right, left]].into_iter().enumerate() {
        for flip_first in [false, true] {
            for flip_second in [false, true] {
                let scene = instanced_pair(
                    vec![box_primitive(first, flip_first)],
                    vec![box_primitive(second, flip_second)],
                );
                let report = analyze(&scene);
                let pair = only_pair(&report);
                assert_eq!(
                    pair.classification, expected,
                    "{name}, order {swapped}, diagonal flips ({flip_first}, {flip_second})"
                );
                assert_eq!(pair.unknown_reason, None);
                assert!(!report.incomplete);
            }
        }
    }
}

#[test]
fn coplanar_material_overlap_and_coincident_boxes_intersect_in_either_order() {
    let first = box_corners([0.0; 3], [2.0, 1.0, 1.0]);
    check_box_classification(
        "coplanar overlap with one cubic meter of shared material",
        first,
        box_corners([1.0, 0.0, 0.0], [3.0, 1.0, 1.0]),
        ContactClassification::Intersecting,
    );
    check_box_classification(
        "coincident",
        first,
        first,
        ContactClassification::Intersecting,
    );
}

#[test]
fn face_edge_and_vertex_touches_are_contact_in_either_order() {
    let first = box_corners([0.0; 3], [1.0; 3]);
    for (name, min) in [
        ("face touch", [1.0, 0.0, 0.0]),
        ("edge touch", [1.0, 1.0, 0.0]),
        ("vertex touch", [1.0; 3]),
    ] {
        check_box_classification(
            name,
            first,
            box_corners(min, min.map(|axis| axis + 1.0)),
            ContactClassification::Contact,
        );
    }
}

#[test]
fn a_shared_vertex_does_not_hide_material_inside_the_other_body() {
    let outer = vec![cuboid([0.0; 3], [1.0; 3])];
    let embedded = vec![tetrahedron([
        [0.0; 3],
        [0.75, 0.25, 0.25],
        [0.25, 0.75, 0.25],
        [0.25, 0.25, 0.75],
    ])];
    for [first, second] in [[outer.clone(), embedded.clone()], [embedded, outer]] {
        let report = analyze(&instanced_pair(first, second));
        let pair = only_pair(&report);
        assert_eq!(pair.classification, ContactClassification::Intersecting);
        assert_eq!(report.status_counts.intersecting, 1);
        assert!(!report.incomplete);
    }
}

#[test]
fn a_thin_tetrahedron_touching_the_inner_wall_still_intersects() {
    let h = 1.0 / 32768.0;
    let outer = vec![cuboid([0.0; 3], [1.0; 3])];
    let embedded = vec![tetrahedron([
        [0.25, 0.25, 0.0],
        [0.2, 0.2, h],
        [0.4, 0.2, h],
        [0.2, 0.4, h],
    ])];
    for [first, second] in [[outer.clone(), embedded.clone()], [embedded, outer]] {
        let scene = instanced_pair(first, second);
        let audit = audit_scene(&scene, &contact_audit_config(), None, None).unwrap();
        let pair = only_pair(audit.contacts.as_ref().unwrap());
        assert_eq!(pair.classification, ContactClassification::Intersecting);
        assert_eq!(pair.min_surface_distance_m, Some(0.0));
        assert_eq!(pair.containment_clearance_m, Some(h));
        assert_finding(&audit, "contact.intersecting", AuditSeverity::Error);
    }
}

#[track_caller]
fn contained_pair(report: &ContactAuditReport) -> &ContactPairReport {
    let pair = only_pair(report);
    assert_eq!(pair.classification, ContactClassification::Intersecting);
    assert_eq!(pair.unknown_reason, None);
    assert_ne!(pair.min_surface_distance_m, Some(0.0));
    assert_eq!(report.status_counts.intersecting, 1);
    assert!(!report.incomplete);
    let clearance = pair.containment_clearance_m.unwrap();
    let distance = pair
        .witness_a
        .unwrap()
        .into_iter()
        .zip(pair.witness_b.unwrap())
        .map(|(first, second)| (first - second).powi(2))
        .sum::<f64>()
        .sqrt();
    assert!(clearance > 0.0);
    assert_close(clearance, distance, 1e-12);
    pair
}

#[test]
fn one_placement_welds_the_closed_shell_across_material_primitives() {
    let corners = box_corners([-1.0; 3], [1.0; 3]);
    let indices = box_primitive(corners, false).indices.unwrap();
    let parts = indices
        .as_chunks::<18>()
        .0
        .iter()
        .map(|indices| {
            let positions: Vec<_> = indices
                .iter()
                .map(|&index| corners[index as usize])
                .collect();
            Primitive::new(TopologyKind::Triangles, positions.into())
        })
        .collect();
    let mut scene = instanced_pair(parts, vec![cuboid([-0.25; 3], [0.25; 3])]);
    let first = scene.add_material(Material::default());
    let second = scene.add_material(Material::default());
    scene.meshes[0].primitives[0].material = Some(first);
    scene.meshes[0].primitives[1].material = Some(second);

    let report = analyze(&scene);
    assert_close(
        contained_pair(&report).containment_clearance_m.unwrap(),
        0.75,
        1e-12,
    );
    assert_eq!(report.bodies[0].mesh.index(), 0);
    assert_eq!(report.bodies[0].instance.unwrap().index(), 0);
    assert_eq!(report.bodies[0].placement_index, 0);
}

#[test]
fn embedded_component_is_detected_when_the_whole_body_extends_outside() {
    let embedded = box_corners([-0.25; 3], [0.25; 3]);
    let outside = box_corners([3.0, -0.25, -0.25], [3.5, 0.25, 0.25]);
    let mut components = Primitive::new(
        TopologyKind::Triangles,
        outside
            .into_iter()
            .chain(embedded)
            .collect::<Vec<_>>()
            .into(),
    );
    let box_indices = cuboid([0.0; 3], [1.0; 3]).indices.unwrap();
    components.indices = Some(
        box_indices
            .iter()
            .copied()
            .chain(box_indices.iter().map(|index| index + 8))
            .collect(),
    );
    let container = vec![cuboid([-1.0; 3], [1.0; 3])];
    for [first, second] in [
        [container.clone(), vec![components.clone()]],
        [vec![components], container],
    ] {
        let report = analyze(&instanced_pair(first, second));
        assert_close(
            contained_pair(&report).containment_clearance_m.unwrap(),
            0.75,
            1e-12,
        );
    }
}

#[track_caller]
fn assert_only_disjoint(report: &ContactAuditReport) {
    assert_eq!(report.bodies.len(), 2);
    assert_eq!(report.status_counts.disjoint, 1);
    assert_eq!(report.status_counts.intersecting, 0);
    assert_eq!(report.status_counts.unknown, 0);
    assert_eq!(report.status_counts.near_gap, 0);
    assert_eq!(report.status_counts.contact, 0);
    assert!(!report.incomplete);
    let pair = only_pair(report);
    assert_eq!(pair.classification, ContactClassification::Disjoint);
    assert_eq!(pair.min_surface_distance_m, None);
    assert_eq!(pair.witness_a, None);
    assert_eq!(pair.witness_b, None);
}

#[test]
fn cavity_has_no_material_but_the_surrounding_wall_does() {
    let mut cavity = cuboid([-1.0; 3], [1.0; 3]);
    for face in cavity.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
        face.swap(1, 2);
    }
    let hollow = vec![cuboid([-2.0; 3], [2.0; 3]), cavity];
    let in_cavity = cuboid([-0.25; 3], [0.25; 3]);
    let in_wall = cuboid([1.25, -0.25, -0.25], [1.75, 0.25, 0.25]);
    let report = analyze(&instanced_pair(hollow.clone(), vec![in_cavity.clone()]));
    assert_only_disjoint(&report);
    let touches_cavity_wall = cuboid([0.75, -0.25, -0.25], [1.0, 0.25, 0.25]);
    let report = analyze(&instanced_pair(hollow.clone(), vec![touches_cavity_wall]));
    assert_eq!(
        only_pair(&report).classification,
        ContactClassification::Contact
    );

    for components in [vec![in_wall.clone()], vec![in_cavity, in_wall]] {
        let report = analyze(&instanced_pair(hollow.clone(), components));
        let pair = contained_pair(&report);
        let wall_x = pair.witness_b.unwrap()[0];
        assert!((1.25..=1.75).contains(&wall_x));
        assert_close(
            pair.containment_clearance_m.unwrap(),
            (wall_x - 1.0).min(2.0 - wall_x),
            1e-12,
        );
    }
}

#[test]
fn containment_in_an_open_shell_respects_the_unknown_policy() {
    let mut open = cuboid([-1.0; 3], [1.0; 3]);
    open.indices.as_mut().unwrap().drain(6..12);
    let scene = instanced_pair(vec![open], vec![cuboid([-0.25; 3], [0.25; 3])]);
    let mut config = contact_audit_config();
    for (fail_on_unknown, severity) in [
        (true, AuditSeverity::Error),
        (false, AuditSeverity::Warning),
    ] {
        config.contacts.fail_on_unknown = fail_on_unknown;
        let audit = audit_scene(&scene, &config, None, None).unwrap();
        let report = audit.contacts.as_ref().unwrap();
        let pair = only_pair(report);
        assert_eq!(pair.classification, ContactClassification::Unknown);
        assert_eq!(
            pair.unknown_reason,
            Some(ContactUnknownReason::DegenerateGeometry)
        );
        assert_eq!(report.status_counts.unknown, 1);
        assert_eq!(report.unexamined_pairs, 0);
        assert!(report.incomplete);
        assert!(!report.budget_incomplete);
        assert!(!report.diagnostics.mating_budget_exceeded);
        assert_finding(&audit, "contact.unknown", severity);
        assert_eq!(audit.has_errors(), fail_on_unknown);
    }
}

#[test]
fn protruding_through_the_open_top_leaves_occupancy_unknown() {
    let mut open = cuboid([-1.0; 3], [1.0; 3]);
    open.indices.as_mut().unwrap().drain(6..12);
    let protruding = vec![cuboid([-0.25, -0.25, 0.5], [0.25, 0.25, 1.5])];
    for [a, b] in [
        [vec![open.clone()], protruding.clone()],
        [protruding, vec![open]],
    ] {
        let report = analyze(&instanced_pair(a, b));
        assert_eq!(
            only_pair(&report).classification,
            ContactClassification::Unknown
        );
        assert_eq!(
            only_pair(&report).unknown_reason,
            Some(ContactUnknownReason::DegenerateGeometry)
        );
    }
}

#[test]
fn mutually_crossing_shells_cannot_certify_a_cavity() {
    let mut cavity = cuboid([1.0; 3], [3.0; 3]);
    for face in cavity.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
        face.swap(1, 2);
    }
    let crossing = vec![cuboid([0.0; 3], [2.0; 3]), cavity];
    let embedded = vec![cuboid([1.25; 3], [1.75; 3])];
    for [a, b] in [[crossing.clone(), embedded.clone()], [embedded, crossing]] {
        let report = analyze(&instanced_pair(a, b));
        assert_eq!(
            only_pair(&report).classification,
            ContactClassification::Unknown
        );
        assert_eq!(
            only_pair(&report).unknown_reason,
            Some(ContactUnknownReason::DegenerateGeometry)
        );
    }
}

#[test]
fn long_thin_shell_volume_is_invariant_under_cyclic_face_order() {
    let length = (1_u64 << 26) as f64;
    let mut shell = tetrahedron([
        [0.0; 3],
        [length, 0.0, 0.0],
        [length, 1.0, 0.0],
        [length, 0.0, 1.0],
    ]);
    let inside = cuboid(
        [length / 2.0, 0.0625, 0.0625],
        [length / 2.0 + 1.0, 0.125, 0.125],
    );
    for permutation in 0..3 {
        let report = analyze(&instanced_pair(vec![shell.clone()], vec![inside.clone()]));
        assert_eq!(
            only_pair(&report).classification,
            ContactClassification::Intersecting,
            "permutation {permutation}"
        );
        let indices = shell.indices.as_mut().unwrap();
        if permutation == 0 {
            indices[..3].rotate_left(1);
        } else {
            indices.rotate_left(3);
        }
    }
}

#[test]
fn overlapping_aabbs_without_close_triangles_do_not_create_a_gap_witness() {
    let mut scene = Scene::new();
    let first = scene.add_mesh(LogicalMesh::new(vec![triangle([
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
    ])]));
    let second = scene.add_mesh(LogicalMesh::new(vec![triangle([
        [1.0, 1.0, 0.0],
        [0.8, 1.0, 0.0],
        [1.0, 0.8, 0.0],
    ])]));

    let report = analyze(&scene);
    assert_eq!(report.candidate_pairs, 1);
    assert_only_disjoint(&report);
    for (body, mesh) in report.bodies.iter().zip([first, second]) {
        assert_eq!(body.mesh, mesh);
        assert_eq!(body.instance, None);
        assert_eq!(body.node, None);
        assert_eq!(body.placement_index, 0);
        assert!(!body.deformed);
    }
}

#[test]
fn clearance_witnesses_are_the_closest_points_on_the_actual_triangles() {
    let gap = 0.002;
    for (left, right, point) in [
        (
            [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]],
            [[0.5, 0.5, gap], [0.6, 0.5, 0.02], [0.5, 0.6, 0.02]],
            [0.5, 0.5, 0.0],
        ),
        (
            [[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, -1.0, -1.0]],
            [[0.0, -0.5, gap], [0.0, 0.5, gap], [1.0, 0.0, 1.0]],
            [0.0; 3],
        ),
    ] {
        let above = [point[0], point[1], gap];
        for [(first, witness_a), (second, witness_b)] in [
            [(left, point), (right, above)],
            [(right, above), (left, point)],
        ] {
            let scene = instanced_pair(vec![triangle(first)], vec![triangle(second)]);
            let report = analyze(&scene);
            let pair = only_pair(&report);
            assert_eq!(pair.classification, ContactClassification::NearGap);
            assert_eq!(pair.containment_clearance_m, None);
            assert_eq!(pair.unknown_reason, None);
            assert_close(pair.min_surface_distance_m.unwrap(), gap, 1e-12);
            assert_point(pair.witness_a.unwrap(), witness_a);
            assert_point(pair.witness_b.unwrap(), witness_b);
            assert!(pair.error_bound_m.is_finite() && pair.error_bound_m >= 0.0);
        }
    }
}

#[test]
fn skew_edge_gap_is_translation_invariant_and_has_a_threshold_error_bound() {
    let left = [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, -1.0]];
    let right = [[0.0, -2.0, -1.0], [0.0, 3.0, 2.0], [0.0, -2.0, 0.0]];
    let expected = 34.0_f64.sqrt().recip();
    for offset in [0.0, (1_u64 << 52) as f64] {
        let shifted =
            |points: [[f64; 3]; 3]| triangle(points.map(|[x, y, z]| [x, y + offset, z + offset]));
        for (a, b) in [(left, right), (right, left)] {
            let scene = instanced_pair(vec![shifted(a)], vec![shifted(b)]);
            assert_only_disjoint(&analyze(&scene));

            let mut config = ContactAuditConfig::default();
            config.near_gap_threshold_meters = 0.2;
            let report = analyze_scene_contacts(&scene, &config, None)
                .unwrap()
                .report;
            let pair = only_pair(&report);
            assert_eq!(pair.classification, ContactClassification::NearGap);
            assert_close(pair.min_surface_distance_m.unwrap(), expected, 1e-12);

            config.near_gap_threshold_meters = expected;
            let report = analyze_scene_contacts(&scene, &config, None)
                .unwrap()
                .report;
            let pair = only_pair(&report);
            // Distance calculation is translation-invariant with a narrow sub-nanometer
            // error interval, so exact-threshold cases resolve deterministically rather
            // than failing with fatal NumericIndeterminate.
            assert!(matches!(
                pair.classification,
                ContactClassification::NearGap | ContactClassification::Disjoint
            ));
            assert_eq!(pair.unknown_reason, None);
            assert!(pair.error_bound_m > 0.0);
        }
    }
}

#[test]
fn transverse_crossing_returns_a_shared_surface_witness_and_an_audit_error() {
    let flat = triangle([[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]]);
    let crossing = triangle([[0.5, 0.5, -1.0], [0.5, 0.5, 1.0], [0.5, 3.0, 0.0]]);
    let scene = instanced_pair(vec![flat], vec![crossing]);
    let audit = audit_scene(&scene, &contact_audit_config(), None, None).unwrap();
    assert_finding(&audit, "contact.intersecting", AuditSeverity::Error);
    let pair = only_pair(audit.contacts.as_ref().unwrap());
    assert_eq!(pair.classification, ContactClassification::Intersecting);
    assert_eq!(pair.min_surface_distance_m, Some(0.0));
    assert_eq!(pair.containment_clearance_m, None);
    let point = pair.witness_a.unwrap();
    assert_point(pair.witness_b.unwrap(), point);
    assert_close(point[0], 0.5, 1e-12);
    assert_close(point[2], 0.0, 1e-12);
    assert!((0.5..=1.5).contains(&point[1]), "witness {point:?}");
}

#[test]
fn transverse_crossing_survives_a_rounded_zero_orientation_determinant() {
    let magnitude = 2_f64.powi(27);
    let scale = 2_f64.powi(16);
    let first_edge = [scale * magnitude, scale * (magnitude + 1.0), 0.0];
    let second_edge = [scale * (magnitude + 1.0), scale * (magnitude + 2.0), 0.0];
    assert_eq!(
        first_edge[0] * second_edge[1] - first_edge[1] * second_edge[0],
        0.0
    );
    let [first_x, first_y, _] = first_edge.map(|coordinate| coordinate as i128);
    let [second_x, second_y, _] = second_edge.map(|coordinate| coordinate as i128);
    assert_eq!(first_x * second_y - first_y * second_x, -(1_i128 << 32));

    let crossing_x = (first_edge[0] + second_edge[0]) * 0.25;
    let crossing_y = (first_edge[1] + second_edge[1]) * 0.25;
    let endpoint = [crossing_x * 1.5, crossing_y * 1.5, 0.0];
    let scene = instanced_pair(
        vec![triangle([[0.0; 3], first_edge, second_edge])],
        vec![triangle([
            [crossing_x, crossing_y, -1.0],
            [crossing_x, crossing_y, 1.0],
            endpoint,
        ])],
    );
    let report = analyze(&scene);
    let pair = only_pair(&report);
    assert_eq!(pair.classification, ContactClassification::Intersecting);
    assert_eq!(pair.min_surface_distance_m, Some(0.0));
    let witness = pair.witness_a.unwrap();
    assert_point(pair.witness_b.unwrap(), witness);
    assert_eq!(witness[2], 0.0);
    assert!((crossing_x..=endpoint[0]).contains(&witness[0]));
    assert_close(witness[1], (witness[0] / crossing_x) * crossing_y, 0.002);
}
