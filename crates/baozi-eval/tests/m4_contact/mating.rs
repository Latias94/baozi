use baozi_core::{
    AuthoredTransform, MeshInstanceId, MetadataMap, MetadataValue, Node, NodeId, Quat, Scene,
};
use baozi_eval::{
    ContactClassification, ContactMatingExemption,
    audit::{AuditConfig, AuditSeverity, audit_scene},
};

use crate::{
    assert_close, assert_finding, attach, box_corners, box_primitive, contact_audit_config, cuboid,
    has_finding, only_pair,
};

const METADATA_KEY: &str = "baozi_mating_relations_v1";
const GAP: f64 = 0.002;

pub(super) fn horizontal_pair(gap: f64) -> (Scene, [MeshInstanceId; 2]) {
    let mut scene = Scene::new();
    let target_node = scene.add_root_node(Node::new());
    let child_node = scene.add_root_node(Node::new());
    let target = attach(
        &mut scene,
        target_node,
        vec![cuboid([0.0, 0.0, -1.0], [1.0, 1.0, 0.0])],
    );
    let child = attach(
        &mut scene,
        child_node,
        vec![cuboid([0.25, 0.25, gap], [0.75, 0.75, gap + 0.5])],
    );
    (scene, [target, child])
}

pub(super) fn mating_patch(target: NodeId, child: NodeId, gap: f64) -> ContactMatingExemption {
    ContactMatingExemption {
        target_leaf_nodes: vec![target],
        child_leaf_nodes: vec![child],
        reference_node: target,
        plane_point_local: [0.0; 3],
        plane_normal_local: [0.0, 0.0, 1.0],
        u_axis_local: [1.0, 0.0, 0.0],
        v_axis_local: [0.0, 1.0, 0.0],
        footprint_min_uv: [0.0; 2],
        footprint_max_uv: [1.0; 2],
        expected_gap_meters: gap,
        band_tolerance_meters: 0.0002,
        label: Some("mount".into()),
    }
}

pub(super) fn mating_config(exemption: ContactMatingExemption) -> AuditConfig {
    let mut config = contact_audit_config();
    config.contacts.mating_exemptions.push(exemption);
    config
}

#[test]
fn mating_preserves_physical_classification_and_only_exempts_eligible_gaps() {
    use ContactClassification::{Contact, Intersecting, NearGap};

    for (actual, expected, classification, exempted) in [
        (0.0, 0.0, Contact, true),
        (GAP, GAP, NearGap, true),
        (GAP, 0.0, NearGap, false),
        (GAP, 0.0023, NearGap, false),
        (-0.001, -0.001, Intersecting, false),
        (0.0, -0.00005, Contact, false),
    ] {
        let (scene, [target, child]) = horizontal_pair(actual);
        let mut config = mating_config(mating_patch(
            scene[target].node,
            scene[child].node,
            expected,
        ));
        config.contacts.warn_on_near_gap = true;
        let audit = audit_scene(&scene, &config, None, None).unwrap();
        let pair = only_pair(audit.contacts.as_ref().unwrap());
        assert_eq!(pair.classification, classification, "gap {actual}");
        assert_eq!(pair.exempted_mating, exempted, "gaps {actual}, {expected}");
        if classification == NearGap {
            assert_close(pair.min_surface_distance_m.unwrap(), actual, 1e-12);
            if exempted {
                assert!(!has_finding(&audit, "contact.near_gap"));
            } else {
                assert_finding(&audit, "contact.near_gap", AuditSeverity::Warning);
            }
        }
        if classification == Intersecting {
            assert_finding(&audit, "contact.intersecting", AuditSeverity::Error);
        }
    }
}

#[test]
fn tilted_mating_normal_uses_the_inverse_transpose_under_nonuniform_scale() {
    let tilted = |min, max| {
        box_primitive(
            box_corners(min, max)
                .map(|[along_u, along_v, normal]| [along_u - normal, along_v, along_u + normal]),
            false,
        )
    };
    let mut scene = Scene::new();
    let mut wrapper = Node::new();
    wrapper.transform = AuthoredTransform::Trs {
        translation: [5.0, 3.0, -2.0].into(),
        rotation: Quat::IDENTITY,
        scale: [2.0, 1.0, 1.0].into(),
    };
    let reference = scene.add_root_node(wrapper);
    let target = scene.add_child_node(reference, Node::new()).unwrap();
    let child = scene.add_child_node(reference, Node::new()).unwrap();
    attach(
        &mut scene,
        target,
        vec![tilted([0.0, 0.0, -1.0], [1.0, 1.0, 0.0])],
    );
    attach(
        &mut scene,
        child,
        vec![tilted([0.25, 0.25, 0.0], [0.75, 0.75, 0.5])],
    );

    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    let mut patch = mating_patch(target, child, 0.0);
    patch.reference_node = reference;
    patch.plane_point_local = [0.125, 0.0, 0.125];
    patch.plane_normal_local = [-diagonal, 0.0, diagonal];
    patch.u_axis_local = [diagonal, 0.0, diagonal];
    patch.v_axis_local = [0.0, 1.0, 0.0];
    patch.footprint_max_uv = [1.5, 1.0];
    let audit = audit_scene(&scene, &mating_config(patch), None, None).unwrap();
    let pair = only_pair(audit.contacts.as_ref().unwrap());
    assert_eq!(pair.classification, ContactClassification::Contact);
    assert!(pair.exempted_mating);
}

#[test]
fn every_contact_zone_must_fit_both_the_footprint_and_the_normal_band() {
    for (zone, offset) in [
        ("same-plane flange outside the footprint", [2.0, 0.0, 0.0]),
        (
            "same-footprint flange outside the plane band",
            [0.0, 0.0, 2.0],
        ),
    ] {
        for (gap, classification) in [
            (0.0, ContactClassification::Contact),
            (GAP, ContactClassification::NearGap),
        ] {
            let (mut scene, [target, child]) = horizontal_pair(gap);
            let shift = |point: [f64; 3]| std::array::from_fn(|axis| point[axis] + offset[axis]);
            let target_mesh = scene[target].mesh;
            let child_mesh = scene[child].mesh;
            scene[target_mesh]
                .primitives
                .push(cuboid(shift([0.0, 0.0, -0.5]), shift([1.0, 1.0, 0.0])));
            scene[child_mesh].primitives.push(cuboid(
                shift([0.25, 0.25, gap]),
                shift([0.75, 0.75, gap + 0.5]),
            ));
            let config = mating_config(mating_patch(scene[target].node, scene[child].node, gap));
            let audit = audit_scene(&scene, &config, None, None).unwrap();
            let pair = only_pair(audit.contacts.as_ref().unwrap());
            assert_eq!(pair.classification, classification, "{zone}");
            assert!(!pair.exempted_mating, "{zone} at gap {gap}");
        }
    }
}

#[test]
fn pin_penetration_inside_the_mating_band_still_fails_the_audit() {
    let (mut scene, [target, child]) = horizontal_pair(0.0);
    let child_mesh = scene[child].mesh;
    scene[child_mesh]
        .primitives
        .push(cuboid([0.8125, 0.375, -0.00015], [0.875, 0.5, 0.125]));
    let config = mating_config(mating_patch(scene[target].node, scene[child].node, 0.0));
    let audit = audit_scene(&scene, &config, None, None).unwrap();
    let pair = only_pair(audit.contacts.as_ref().unwrap());
    assert_eq!(pair.classification, ContactClassification::Intersecting);
    assert!(!pair.exempted_mating);
    assert_finding(&audit, "contact.intersecting", AuditSeverity::Error);
}

#[test]
fn a_vertex_touch_outside_the_footprint_is_not_penetration() {
    let (mut scene, [target, child]) = horizontal_pair(0.0);
    let child_mesh = scene[child].mesh;
    scene[child_mesh].primitives[0] = cuboid([1.0, 1.0, 0.0], [2.0, 2.0, 0.5]);
    let mut patch = mating_patch(scene[target].node, scene[child].node, 0.0);
    patch.footprint_max_uv = [0.75; 2];
    let audit = audit_scene(&scene, &mating_config(patch), None, None).unwrap();
    let pair = only_pair(audit.contacts.as_ref().unwrap());
    assert_eq!(pair.classification, ContactClassification::Contact);
    assert!(!pair.exempted_mating);
    assert!(!has_finding(&audit, "contact.intersecting"));
}

#[test]
fn only_declared_leaf_nodes_mate_even_when_the_target_is_the_second_body() {
    let mut scene = Scene::new();
    let child = scene.add_root_node(Node::new());
    let target = scene.add_root_node(Node::new());
    let other_child = scene.add_child_node(child, Node::new()).unwrap();
    attach(
        &mut scene,
        child,
        vec![cuboid([0.125, 0.25, GAP], [0.375, 0.75, 0.5])],
    );
    attach(
        &mut scene,
        target,
        vec![cuboid([0.0, 0.0, -1.0], [1.0, 1.0, 0.0])],
    );
    attach(
        &mut scene,
        other_child,
        vec![cuboid([0.625, 0.25, GAP], [0.875, 0.75, 0.5])],
    );
    let config = mating_config(mating_patch(target, child, GAP));
    let audit = audit_scene(&scene, &config, None, None).unwrap();
    let report = audit.contacts.as_ref().unwrap();
    assert_eq!(report.status_counts.near_gap, 2);
    let gaps: Vec<_> = report
        .pairs
        .iter()
        .filter(|pair| pair.classification == ContactClassification::NearGap)
        .map(|pair| {
            (
                report.bodies[pair.body_a].node,
                report.bodies[pair.body_b].node,
                pair.exempted_mating,
            )
        })
        .collect();
    assert_eq!(
        gaps,
        [
            (Some(child), Some(target), true),
            (Some(target), Some(other_child), false),
        ]
    );
}

fn float_array<const N: usize>(values: [f64; N]) -> MetadataValue {
    MetadataValue::Array(values.into_iter().map(MetadataValue::Float).collect())
}

fn metadata_record(target: NodeId, child: NodeId) -> MetadataMap {
    use MetadataValue::{Array, Float, Int, String, Uint};

    [
        ("target_leaf_nodes", Array(vec![Int(target.index() as i64)])),
        ("child_leaf_nodes", Array(vec![Uint(child.index() as u64)])),
        ("reference_node", Uint(target.index() as u64)),
        ("plane_point_local", float_array([0.0; 3])),
        ("plane_normal_local", float_array([0.0, 0.0, 1.0])),
        ("u_axis_local", float_array([1.0, 0.0, 0.0])),
        ("v_axis_local", float_array([0.0, 1.0, 0.0])),
        ("footprint_min_uv", float_array([0.0; 2])),
        ("footprint_max_uv", float_array([1.0; 2])),
        ("expected_gap_meters", Float(GAP)),
        ("label", String("metadata mount".into())),
    ]
    .into_iter()
    .map(|(key, value)| (key.into(), value))
    .collect()
}

fn set_metadata(scene: &mut Scene, extras: bool, record: MetadataMap) {
    let value = MetadataValue::Array(vec![MetadataValue::Map(record)]);
    if extras {
        scene.metadata.insert(
            "extras".into(),
            MetadataValue::Map(MetadataMap::from([(METADATA_KEY.into(), value)])),
        );
    } else {
        scene.metadata.insert(METADATA_KEY.into(), value);
    }
}

#[test]
fn quarter_millimeter_mating_gap_suppresses_the_near_gap_warning() {
    let gap = 0.00025;
    // The outer walls of these thin plates are beyond the plane band. Only
    // the opposing surfaces participate in the authored mating interface.
    let scene = &mut crate::instanced_pair(
        vec![cuboid([0.0, 0.0, -gap], [1.0, 1.0, 0.0])],
        vec![cuboid([0.25, 0.25, gap], [0.75, 0.75, 2.0 * gap])],
    );
    let mut record = metadata_record(scene.mesh_instances[0].node, scene.mesh_instances[1].node);
    record.insert("expected_gap_meters".into(), MetadataValue::Float(gap));
    record.insert("footprint_min_uv".into(), float_array([0.25; 2]));
    record.insert("footprint_max_uv".into(), float_array([0.75; 2]));
    set_metadata(scene, false, record);
    let mut config = contact_audit_config();
    config.contacts.warn_on_near_gap = true;
    let audit = audit_scene(scene, &config, None, None).unwrap();
    let pair = only_pair(audit.contacts.as_ref().unwrap());
    assert_eq!(pair.classification, ContactClassification::NearGap);
    assert_close(pair.min_surface_distance_m.unwrap(), gap, 1e-12);
    assert!(pair.exempted_mating, "{pair:?}");
    assert!(!has_finding(&audit, "contact.near_gap"));
}

#[test]
fn top_level_and_gltf_extras_metadata_have_the_same_default_mating_band() {
    for extras in [false, true] {
        for (difference, within_band) in [(0.00015, true), (0.00025, false)] {
            let (mut scene, [target, child]) = horizontal_pair(GAP + difference);
            let record = metadata_record(scene[target].node, scene[child].node);
            set_metadata(&mut scene, extras, record);
            let mut config = contact_audit_config();
            let audit = audit_scene(&scene, &config, None, None).unwrap();
            let pair = only_pair(audit.contacts.as_ref().unwrap());
            assert_eq!(pair.classification, ContactClassification::NearGap);
            assert_eq!(pair.exempted_mating, within_band, "extras: {extras}");
            assert!(!has_finding(&audit, "contact.mating_invalid"));
            assert_eq!(
                has_finding(&audit, "contacts.stale_mating_relation"),
                !within_band,
                "extras: {extras}"
            );

            config.contacts.read_scene_metadata_exemptions = false;
            let audit = audit_scene(&scene, &config, None, None).unwrap();
            assert!(!only_pair(audit.contacts.as_ref().unwrap()).exempted_mating);
            assert_finding(&audit, "contact.near_gap", AuditSeverity::Info);
        }
    }
}

#[test]
fn stale_metadata_tracks_declarations_independently_of_pair_retention() {
    use MetadataValue::{Array, Float, Map};

    for (gap, state, expected_stale) in [
        (0.0, ContactClassification::Contact, 2),
        (GAP, ContactClassification::NearGap, 1),
        (-0.001, ContactClassification::Intersecting, 2),
        (0.1, ContactClassification::Disjoint, 2),
    ] {
        let (mut scene, [target, child]) = horizontal_pair(gap);
        let mut stale = metadata_record(scene[target].node, scene[child].node);
        stale.insert("expected_gap_meters".into(), Float(GAP * 2.0));
        let valid_at_gap = metadata_record(scene[target].node, scene[child].node);
        scene.metadata.insert(
            METADATA_KEY.into(),
            Array(vec![Map(stale), Map(valid_at_gap)]),
        );
        let mut config = contact_audit_config();
        config.contacts.max_reported_pairs = 0;
        let audit = audit_scene(&scene, &config, None, None).unwrap();
        let contacts = audit.contacts.as_ref().unwrap();
        assert!(contacts.pairs.is_empty());
        let counts = contacts.status_counts;
        let count = match state {
            ContactClassification::Contact => counts.contact,
            ContactClassification::NearGap => counts.near_gap,
            ContactClassification::Intersecting => counts.intersecting,
            _ => counts.disjoint,
        };
        assert_eq!(count, 1, "gap {gap}");
        assert_eq!(
            contacts.diagnostics.stale_mating_relations, expected_stale,
            "gap {gap}"
        );
        assert_finding(
            &audit,
            "contacts.stale_mating_relation",
            AuditSeverity::Warning,
        );

        let child_node = scene[child].node;
        scene[child_node].visible = false;
        let audit = audit_scene(&scene, &config, None, None).unwrap();
        assert!(!has_finding(&audit, "contacts.stale_mating_relation"));
    }
}

#[test]
fn metadata_polygon_footprints_reject_concave_notches_and_accept_band_margin() {
    let (mut scene, [target, child]) = horizontal_pair(GAP);
    let record = metadata_record(scene[target].node, scene[child].node);
    let polygon = |points: &[[f64; 2]]| {
        MetadataValue::Array(points.iter().copied().map(float_array).collect())
    };
    let notch = polygon(&[
        [0.0, 0.0],
        [1.0, 0.0],
        [1.0, 0.2],
        [0.2, 0.2],
        [0.2, 1.0],
        [0.0, 1.0],
    ]);
    let near_edge = |x| polygon(&[[x, 0.2], [0.8, 0.2], [0.8, 0.8], [x, 0.8]]);
    for (polygons, exempted, invalid) in [
        (vec![notch.clone()], false, false),
        (vec![notch.clone(), near_edge(0.2501)], true, false),
        (vec![notch, near_edge(0.2503)], false, false),
        (vec![polygon(&[[0.0, 0.0], [1.0, 0.0]])], false, true),
    ] {
        let mut record = record.clone();
        record.insert(
            "footprint_polygons_uv".into(),
            MetadataValue::Array(polygons),
        );
        set_metadata(&mut scene, false, record);
        let audit = audit_scene(&scene, &contact_audit_config(), None, None).unwrap();
        let pair = only_pair(audit.contacts.as_ref().unwrap());
        assert_eq!(pair.classification, ContactClassification::NearGap);
        assert_eq!(pair.exempted_mating, exempted);
        assert_eq!(has_finding(&audit, "contact.mating_invalid"), invalid);
        assert_eq!(
            has_finding(&audit, "contacts.stale_mating_relation"),
            !exempted && !invalid
        );
    }
}

#[test]
fn metadata_rejects_invalid_node_ids_without_exempting_the_gap() {
    use MetadataValue::{Array, Int, Uint};

    for extras in [false, true] {
        let (mut scene, [target, child]) = horizontal_pair(GAP);
        for (field, invalid) in [
            ("target_leaf_nodes", Array(vec![Int(-1), Uint(0)])),
            ("child_leaf_nodes", Array(vec![Uint((1_u64 << 32) + 1)])),
            ("reference_node", Uint(scene.nodes.len() as u64)),
        ] {
            let mut record = metadata_record(scene[target].node, scene[child].node);
            record.insert(field.into(), invalid);
            set_metadata(&mut scene, extras, record);
            let audit = audit_scene(&scene, &contact_audit_config(), None, None).unwrap();
            let pair = only_pair(audit.contacts.as_ref().unwrap());
            assert_eq!(pair.classification, ContactClassification::NearGap);
            assert!(!pair.exempted_mating, "{field}, extras: {extras}");
            assert!(
                has_finding(&audit, "contact.mating_invalid"),
                "{field}, extras: {extras}"
            );
        }
    }
}

#[test]
fn non_orthonormal_mating_frames_are_invalid() {
    let (mut scene, [target, child]) = horizontal_pair(GAP);
    let (target_node, child_node) = (scene[target].node, scene[child].node);
    let (target_mesh, child_mesh) = (scene[target].mesh, scene[child].mesh);
    scene[target_mesh].primitives[0] = cuboid([32.0, 0.0, -1.0], [33.0, 1.0, 0.0]);
    scene[child_mesh].primitives[0] = cuboid([32.25, 0.25, GAP], [32.75, 0.75, GAP + 0.5]);
    let diagonal = std::f64::consts::FRAC_1_SQRT_2;

    for (label, normal, u, v) in [
        (
            "scaled U",
            [0.0, 0.0, 1.0],
            [100.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        ),
        (
            "skew tangents",
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [diagonal, diagonal, 0.0],
        ),
        (
            "scaled normal",
            [0.0, 0.0, 2.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        ),
        (
            "tilted U",
            [0.0, 0.0, 1.0],
            [diagonal, 0.0, diagonal],
            [0.0, 1.0, 0.0],
        ),
    ] {
        let mut patch = mating_patch(target_node, child_node, GAP);
        patch.plane_normal_local = normal;
        patch.u_axis_local = u;
        patch.v_axis_local = v;
        let mut record = metadata_record(target_node, child_node);
        record.insert("plane_normal_local".into(), float_array(normal));
        record.insert("u_axis_local".into(), float_array(u));
        record.insert("v_axis_local".into(), float_array(v));

        let mut explicit = mating_config(patch);
        explicit.contacts.read_scene_metadata_exemptions = false;
        set_metadata(&mut scene, false, record);
        for config in [explicit, contact_audit_config()] {
            let audit = audit_scene(&scene, &config, None, None).unwrap();
            let report = audit.contacts.as_ref().unwrap();
            let pair = only_pair(report);
            assert_eq!(
                pair.classification,
                ContactClassification::NearGap,
                "{label}"
            );
            assert!(!pair.exempted_mating, "{label}");
            assert_eq!(report.diagnostics.invalid_mating_exemptions, 1, "{label}");
            assert_finding(&audit, "contact.near_gap", AuditSeverity::Info);
        }
    }
}

#[test]
fn an_invalid_frame_is_rejected_before_allocating_large_leaf_lists() {
    use MetadataValue::{Array, Uint};

    let (mut scene, [target, child]) = horizontal_pair(GAP);
    let (target_node, child_node) = (scene[target].node, scene[child].node);
    let mut config = contact_audit_config();
    config.contacts.max_memory_bytes = 64 * 1024;
    let baseline = audit_scene(&scene, &config, None, None).unwrap();
    let baseline = baseline.contacts.as_ref().unwrap();
    assert_eq!(
        only_pair(baseline).classification,
        ContactClassification::NearGap
    );
    config.contacts.max_triangle_checks = baseline.triangle_checks.max(256);

    let mut record = metadata_record(target_node, child_node);
    record.remove("plane_point_local");
    let leaf_count = config.contacts.max_memory_bytes / size_of::<NodeId>() + 1;
    record.insert(
        "target_leaf_nodes".into(),
        Array(vec![Uint(target_node.index() as u64); leaf_count]),
    );
    record.insert(
        "child_leaf_nodes".into(),
        Array(vec![Uint(child_node.index() as u64); leaf_count]),
    );
    set_metadata(&mut scene, false, record);

    let audit = audit_scene(&scene, &config, None, None).unwrap();
    let report = audit.contacts.as_ref().unwrap();
    assert_eq!(report.diagnostics.invalid_mating_exemptions, 1);
    assert_eq!(report.status_counts, baseline.status_counts);
    assert_eq!(only_pair(report), only_pair(baseline));
    assert_eq!(report.triangle_checks, baseline.triangle_checks);
    assert!(!report.incomplete);
    assert!(!report.diagnostics.mating_budget_exceeded);
    assert_finding(&audit, "contact.near_gap", AuditSeverity::Info);
}

#[test]
fn mating_work_limit_preserves_the_physical_gap() {
    use MetadataValue::{Array, Uint};

    let (mut scene, [target, child]) = horizontal_pair(GAP);
    let (target_node, child_node) = (scene[target].node, scene[child].node);
    let mut config = contact_audit_config();
    config.contacts.fail_on_unknown = false;
    let baseline = audit_scene(&scene, &config, None, None).unwrap();
    let baseline = baseline.contacts.as_ref().unwrap();
    assert_eq!(
        only_pair(baseline).classification,
        ContactClassification::NearGap
    );
    config.contacts.max_triangle_checks = baseline.triangle_checks.max(256);

    let mut record = metadata_record(target_node, child_node);
    let leaf_count = config.contacts.max_triangle_checks + 1;
    record.insert(
        "target_leaf_nodes".into(),
        Array(vec![Uint(target_node.index() as u64); leaf_count]),
    );
    set_metadata(&mut scene, false, record);
    let high_budget = audit_scene(&scene, &contact_audit_config(), None, None).unwrap();
    assert!(only_pair(high_budget.contacts.as_ref().unwrap()).exempted_mating);

    let audit = audit_scene(&scene, &config, None, None).unwrap();
    let report = audit.contacts.as_ref().unwrap();
    assert_eq!(report.diagnostics.invalid_mating_exemptions, 0);
    assert_eq!(report.status_counts, baseline.status_counts);
    assert_eq!(only_pair(report), only_pair(baseline));
    assert_eq!(report.triangle_checks, baseline.triangle_checks);
    assert!(!report.incomplete);
    assert!(!report.budget_incomplete);
    assert_eq!(report.unexamined_pairs, 0);
    assert!(report.diagnostics.mating_budget_exceeded);
    assert!(!has_finding(&audit, "contact.unknown"));
    assert!(!audit.has_errors());
    assert_finding(&audit, "contact.near_gap", AuditSeverity::Info);
}

#[test]
fn valid_mating_data_that_exceeds_memory_leaves_room_for_the_physical_pair() {
    use MetadataValue::{Array, Map, Uint};

    let (mut scene, [target, child]) = horizontal_pair(GAP);
    let (target_node, child_node) = (scene[target].node, scene[child].node);
    let mut config = contact_audit_config();
    config.contacts.max_memory_bytes = 64 * 1024;
    let baseline = audit_scene(&scene, &config, None, None).unwrap();
    let baseline = baseline.contacts.as_ref().unwrap();
    assert_eq!(
        only_pair(baseline).classification,
        ContactClassification::NearGap
    );

    let first = metadata_record(target_node, child_node);
    let mut oversized = first.clone();
    let leaf_count = config.contacts.max_memory_bytes / size_of::<NodeId>() + 1;
    oversized.insert(
        "target_leaf_nodes".into(),
        Array(vec![Uint(target_node.index() as u64); leaf_count]),
    );
    scene
        .metadata
        .insert(METADATA_KEY.into(), Array(vec![Map(first), Map(oversized)]));

    let audit = audit_scene(&scene, &config, None, None).unwrap();
    let report = audit.contacts.as_ref().unwrap();
    assert_eq!(report.diagnostics.invalid_mating_exemptions, 0);
    assert_eq!(report.status_counts, baseline.status_counts);
    assert_eq!(only_pair(report), only_pair(baseline));
    assert_eq!(report.triangle_checks, baseline.triangle_checks);
    assert!(!report.incomplete);
    assert!(!report.budget_incomplete);
    assert!(report.diagnostics.mating_budget_exceeded);
    assert!(!has_finding(&audit, "contact.unknown"));
    assert_finding(&audit, "contact.near_gap", AuditSeverity::Info);
}

#[test]
fn mating_observation_budget_only_visits_active_pair_candidates() {
    use ContactClassification::{Contact, NearGap};

    for (gap, classification) in [(0.0, Contact), (GAP, NearGap)] {
        let (mut scene, [target, child]) = horizontal_pair(gap);
        let (target_node, child_node) = (scene[target].node, scene[child].node);
        let unrelated_node = scene.add_root_node(Node::new());
        let patch = mating_patch(target_node, child_node, gap);
        let mut unrelated = patch.clone();
        unrelated.target_leaf_nodes = vec![unrelated_node];
        let mut outside = patch.clone();
        outside.footprint_min_uv = [2.0; 2];
        outside.footprint_max_uv = [3.0; 2];

        let mut config = contact_audit_config();
        config.contacts.max_triangle_checks = 8192;
        config.contacts.mating_exemptions = vec![unrelated; 128];
        config.contacts.mating_exemptions.extend(vec![outside; 127]);
        config.contacts.mating_exemptions.push(patch.clone());
        let sparse = audit_scene(&scene, &config, None, None).unwrap();
        let sparse = sparse.contacts.as_ref().unwrap();
        assert_eq!(only_pair(sparse).classification, classification);
        assert!(only_pair(sparse).exempted_mating, "gap {gap}");
        assert!(!sparse.diagnostics.mating_budget_exceeded);

        config.contacts.mating_exemptions.fill(patch);
        let dense = audit_scene(&scene, &config, None, None).unwrap();
        let report = dense.contacts.as_ref().unwrap();
        let mut expected = only_pair(sparse).clone();
        expected.exempted_mating = false;
        assert_eq!(only_pair(report), &expected);
        assert_eq!(report.status_counts, sparse.status_counts);
        assert_eq!(report.triangle_checks, sparse.triangle_checks);
        assert_eq!(report.diagnostics.invalid_mating_exemptions, 0);
        assert!(!report.incomplete);
        assert!(!report.budget_incomplete);
        assert!(report.diagnostics.mating_budget_exceeded);
        assert!(!has_finding(&dense, "contact.unknown"));
        if classification == NearGap {
            assert_finding(&dense, "contact.near_gap", AuditSeverity::Info);
        }
    }
}

#[test]
fn f32_perturbed_vertical_skirts_preserve_positive_gap_mating_exemption() {
    let gap = 0.00025;
    for (label, bottom_x_shift, expected_exempted) in [
        // ~1e-4 rad skirt tilt from CSG/f32 quantization remains a vertical skirt.
        ("f32 quantized vertical skirt", 1e-6, true),
        // A deliberate ~6 deg sloped side wall extending past the plane band is rejected.
        ("sloped non-mating wall", 0.001, false),
    ] {
        let mut target_corners = box_corners([-0.043, -0.043, -0.01], [0.043, 0.043, 0.0]);
        for corner in &mut target_corners {
            if corner[2] < 0.0 && corner[0] > 0.0 {
                corner[0] += bottom_x_shift;
            }
        }
        let child_corners = box_corners([-0.043, -0.043, gap], [0.043, 0.043, gap + 0.007]);
        let scene = crate::instanced_pair(
            vec![box_primitive(target_corners, false)],
            vec![box_primitive(child_corners, false)],
        );
        let mut patch = mating_patch(
            scene.mesh_instances[0].node,
            scene.mesh_instances[1].node,
            gap,
        );
        patch.footprint_min_uv = [-0.043, -0.043];
        patch.footprint_max_uv = [0.043, 0.043];
        let mut config = mating_config(patch);
        config.contacts.warn_on_near_gap = true;
        let audit = audit_scene(&scene, &config, None, None).unwrap();
        let pair = only_pair(audit.contacts.as_ref().unwrap());
        assert_eq!(
            pair.classification,
            ContactClassification::NearGap,
            "{label}"
        );
        assert_eq!(pair.exempted_mating, expected_exempted, "{label}");
    }
}
