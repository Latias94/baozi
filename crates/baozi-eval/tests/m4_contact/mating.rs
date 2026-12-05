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

            config.contacts.read_scene_metadata_exemptions = false;
            let audit = audit_scene(&scene, &config, None, None).unwrap();
            assert!(!only_pair(audit.contacts.as_ref().unwrap()).exempted_mating);
            assert_finding(&audit, "contact.near_gap", AuditSeverity::Info);
        }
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
