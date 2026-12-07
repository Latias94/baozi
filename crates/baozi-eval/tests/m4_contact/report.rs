use baozi_core::{LogicalMesh, Node, Scene};
use baozi_eval::{
    ContactAuditConfig, ContactClassification, ContactUnknownReason, ScenePose,
    analyze_pose_contacts, analyze_scene_contacts,
    audit::{self, AuditConfig, AuditSeverity, audit_scene, audit_scene_at_pose},
    preview::{PreviewConfig, render_pose_contact_preview},
};

use super::mating::horizontal_pair;
use crate::{
    analyze, assert_close, assert_finding, attach, contact_audit_config, cuboid, has_finding,
    instanced_pair, only_pair, translation, triangle,
};

#[test]
fn contact_audit_is_opt_in_but_direct_analysis_is_not() {
    let (scene, _) = horizontal_pair(0.002);
    let config = AuditConfig::default();
    let contacts: &audit::ContactAuditConfig = &config.contacts;
    assert!(!contacts.enabled);
    assert!(contacts.fail_on_unknown);
    assert!(!contacts.warn_on_near_gap);
    assert!(contacts.read_scene_metadata_exemptions);
    let pose = ScenePose::from_rest(&scene).unwrap();
    for audit in [
        audit_scene(&scene, &config, None, None).unwrap(),
        audit_scene_at_pose(&scene, &pose, &config, None, None).unwrap(),
    ] {
        assert!(audit.contacts.is_none());
        assert!(
            !audit
                .findings
                .iter()
                .any(|finding| finding.code.starts_with("contact."))
        );
    }
    let report = analyze(&scene);
    assert_eq!(
        only_pair(&report).classification,
        ContactClassification::NearGap
    );
    assert_eq!(report.floating_body_indices, [0, 1]);
    let audit = audit_scene(&scene, &contact_audit_config(), None, None).unwrap();
    assert_finding(&audit, "contact.near_gap", AuditSeverity::Info);
}

#[test]
fn intersection_finding_names_both_bodies() {
    let (mut scene, _) = horizontal_pair(-0.001);
    scene.nodes[0].name = Some("base".into());
    scene.nodes[1].name = Some("flange neck".into());
    let report = audit_scene(&scene, &contact_audit_config(), None, None).unwrap();
    let finding = report
        .findings
        .iter()
        .find(|finding| finding.code == "contact.intersecting")
        .unwrap();
    assert!(
        finding
            .message
            .contains("base <-> flange neck (dist 0.000 mm)")
    );
    let contact = report.contacts.unwrap();
    let pair = only_pair(&contact);
    assert_eq!([pair.body_a, pair.body_b], [0, 1]);
    assert_eq!(pair.label_a.as_deref(), Some("base"));
    assert_eq!(pair.label_b.as_deref(), Some("flange neck"));
}

#[test]
fn distance_thresholds_are_inclusive_and_invalid_configurations_are_rejected() {
    let mut config = ContactAuditConfig::default();
    config.contact_tolerance_meters = 1.0 / 8192.0;
    config.near_gap_threshold_meters = 1.0 / 512.0;
    for (distance, expected) in [
        (
            config.contact_tolerance_meters,
            ContactClassification::Contact,
        ),
        (
            config.near_gap_threshold_meters,
            ContactClassification::NearGap,
        ),
    ] {
        let (scene, _) = horizontal_pair(distance);
        let report = analyze_scene_contacts(&scene, &config, None)
            .unwrap()
            .report;
        let pair = only_pair(&report);
        assert_eq!(pair.classification, expected);
        assert_close(pair.min_surface_distance_m.unwrap(), distance, 1e-12);
    }

    let (scene, _) = horizontal_pair(0.002);
    for (contact, near) in [
        (-0.001, 0.005),
        (0.003, 0.002),
        (f64::NAN, 0.005),
        (0.0, f64::INFINITY),
        (0.0, f64::NAN),
    ] {
        config.contact_tolerance_meters = contact;
        config.near_gap_threshold_meters = near;
        assert!(
            analyze_scene_contacts(&scene, &config, None).is_err(),
            "accepted thresholds ({contact}, {near})"
        );
    }
}

#[test]
fn floating_bodies_are_independent_of_pair_example_limits() {
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(vec![cuboid([0.0; 3], [1.0; 3])]));
    assert!(analyze(&scene).floating_body_indices.is_empty());
    for x in [1.0, 4.0] {
        scene.add_mesh(LogicalMesh::new(vec![cuboid(
            [x, 0.0, 0.0],
            [x + 1.0, 1.0, 1.0],
        )]));
    }
    let mut config = ContactAuditConfig::default();
    for limit in [0, 1, 3] {
        config.max_reported_pairs = limit;
        let report = analyze_scene_contacts(&scene, &config, None)
            .unwrap()
            .report;
        assert_eq!(report.pairs.len(), limit);
        assert_eq!(report.status_counts.contact, 1);
        assert_eq!(report.floating_body_indices, [2]);
        assert_eq!(
            report.body_label(report.floating_body_indices[0]),
            Some("mesh_2")
        );
        assert_eq!(report.floating_bodies_total, 1);
        assert!(!report.floating_incomplete);
    }
    config.max_reported_pairs = 0;
    config.max_candidate_pairs = 0;
    let report = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    assert!(report.budget_incomplete && report.floating_incomplete);
    assert_eq!(report.floating_body_indices, [2]);

    config.max_bodies = 2;
    let report = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    assert!(report.budget_incomplete && report.floating_incomplete);
    assert!(report.floating_body_indices.is_empty());
}

#[test]
fn unaffordable_body_labels_do_not_discard_affordable_labels() {
    for (joined, path_len, short_label) in [
        (false, 128 * 1024, "shoe".into()),
        (true, 128 * 1024, "shoe".into()),
        (true, 48 * 1024, "shoe".repeat(8 * 1024)),
    ] {
        let mut scene = Scene::new();
        let mut named = Node::new();
        named.name = Some("a".repeat(path_len));
        let root = scene.add_root_node(named);
        let large = if joined {
            let mut child = Node::new();
            child.name = Some("heel".into());
            scene.add_child_node(root, child).unwrap()
        } else {
            root
        };
        let mesh = scene.add_mesh(LogicalMesh::new(vec![cuboid([0.0; 3], [1.0; 3])]));
        scene.add_mesh_instance(large, mesh).unwrap();

        let mut shoe = Node::new();
        shoe.name = Some(short_label.clone());
        shoe.transform = translation([3.0, 0.0, 0.0]);
        let shoe = scene.add_root_node(shoe);
        scene.add_mesh_instance(shoe, mesh).unwrap();

        let mut config = ContactAuditConfig::default();
        config.max_memory_bytes = 64 * 1024;
        let report = analyze_scene_contacts(&scene, &config, None)
            .unwrap()
            .report;
        assert!(!report.incomplete);
        assert_eq!(report.floating_body_indices, [0, 1]);
        assert_eq!(report.body_label(0), None);
        assert_eq!(
            report.body_label(1).map(str::len),
            Some(short_label.len()),
            "joined={joined}, path bytes={path_len}"
        );
        assert!(
            report
                .body_label(1)
                .is_some_and(|label| label == short_label)
        );
    }
}

#[test]
fn physical_unknown_excludes_both_involved_bodies_from_the_floating_list() {
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(vec![cuboid([0.0; 3], [1.0; 3])]));
    scene.add_mesh(LogicalMesh::new(vec![triangle([
        [0.25, 0.25, 1.0],
        [0.25, 0.25, 1.0],
        [0.5, 0.5, 1.0],
    ])]));
    scene.add_mesh(LogicalMesh::new(vec![cuboid(
        [3.0, 0.0, 0.0],
        [4.0, 1.0, 1.0],
    )]));
    let mut config = ContactAuditConfig::default();
    config.max_reported_pairs = 0;
    let report = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    assert_eq!(report.status_counts.unknown, 1);
    assert!(!report.budget_incomplete);
    assert!(report.floating_incomplete);
    assert_eq!(report.floating_body_indices, [2]);
    assert_eq!(report.floating_bodies_total, 1);
}

#[test]
fn the_257th_candidate_remains_an_error_when_only_256_rows_are_retained() {
    let placement_count = 257;
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![cuboid([0.0; 3], [1.0; 3])]));
    let target_node = scene.add_root_node(Node::new());
    let child_node = scene.add_root_node(Node::new());
    let target = scene.add_mesh_instance(target_node, mesh).unwrap();
    let child = scene.add_mesh_instance(child_node, mesh).unwrap();
    scene[target].instance_transforms = Some(
        (0..placement_count)
            .map(|index| translation([4.0 * index as f32, 0.0, 0.0]))
            .collect(),
    );
    scene[child].instance_transforms = Some(
        (0..placement_count)
            .map(|index| {
                let offset = if index + 1 == placement_count {
                    0.5
                } else {
                    1.0
                };
                translation([4.0 * index as f32 + offset, 0.0, 0.0])
            })
            .collect(),
    );
    let mut config = contact_audit_config();
    assert_eq!(config.contacts.max_reported_pairs, 256);
    let audit = audit_scene(&scene, &config, None, None).unwrap();
    assert_finding(&audit, "contact.intersecting", AuditSeverity::Error);
    let report = audit.contacts.as_ref().unwrap();
    assert_eq!(report.bodies.len(), 514);
    assert_eq!(report.candidate_pairs, 257);
    assert_eq!(report.status_counts.intersecting, 1);
    assert_eq!(report.status_counts.contact, 256);
    assert_eq!(report.status_counts.unknown, 0);
    assert_eq!(report.status_counts.disjoint, 514 * 513 / 2 - 257);
    assert!(!report.incomplete);
    assert_eq!(report.pairs.len(), 256);
    let intersection = &report.pairs[0];
    assert_eq!(
        intersection.classification,
        ContactClassification::Intersecting
    );
    for (body_index, instance) in [(intersection.body_a, target), (intersection.body_b, child)] {
        let body = &report.bodies[body_index];
        assert_eq!(body.instance, Some(instance));
        assert_eq!(body.placement_index, 256);
    }
    for (index, pair) in report.pairs[1..].iter().enumerate() {
        assert_eq!(pair.classification, ContactClassification::Contact);
        assert_eq!(pair.body_a, index);
        assert_eq!(pair.body_b, placement_count + index);
    }

    config.contacts.max_reported_pairs = 0;
    let audit = audit_scene(&scene, &config, None, None).unwrap();
    assert_finding(&audit, "contact.intersecting", AuditSeverity::Error);
    let report = audit.contacts.as_ref().unwrap();
    assert!(report.pairs.is_empty());
    assert_eq!(report.status_counts.intersecting, 1);
    assert_eq!(report.status_counts.contact, 256);
    assert_eq!(report.status_counts.disjoint, 514 * 513 / 2 - 257);
    assert!(!report.incomplete);
}

#[test]
fn exhausted_contact_budgets_fail_closed_even_without_retained_pairs() {
    let scene = instanced_pair(
        vec![cuboid([0.0; 3], [1.0; 3])],
        vec![cuboid([0.5, 0.25, 0.125], [1.5, 1.25, 1.125])],
    );
    assert_eq!(
        only_pair(&analyze(&scene)).classification,
        ContactClassification::Intersecting
    );
    type Limit = fn(&mut ContactAuditConfig);
    let budgets: [(&str, Limit); 4] = [
        ("bodies", |config| config.max_bodies = 1),
        ("candidate pairs", |config| config.max_candidate_pairs = 0),
        ("triangle checks", |config| config.max_triangle_checks = 0),
        ("memory", |config| config.max_memory_bytes = 1),
    ];
    for (name, limit) in budgets {
        let mut config = contact_audit_config();
        limit(&mut config.contacts);
        for fail_on_unknown in [true, false] {
            config.contacts.fail_on_unknown = fail_on_unknown;
            config.contacts.max_reported_pairs = if fail_on_unknown { 256 } else { 0 };
            let audit = audit_scene(&scene, &config, None, None).unwrap();
            assert_finding(&audit, "contact.unknown", AuditSeverity::Error);
            assert!(!has_finding(&audit, "contact.intersecting"), "{name}");
            let report = audit.contacts.as_ref().unwrap();
            assert!(report.incomplete, "{name}");
            assert!(report.budget_incomplete, "{name}");
            assert!(report.floating_incomplete, "{name}");
            assert!(report.floating_body_indices.is_empty(), "{name}");
            assert_eq!(report.unexamined_pairs, 1, "{name}");
            assert!(report.status_counts.unknown > 0, "{name}");
            assert_eq!(report.status_counts.intersecting, 0, "{name}");
            assert!(audit.has_errors(), "{name}");
            if !fail_on_unknown {
                assert!(report.pairs.is_empty(), "{name}");
            } else if name == "triangle checks" {
                let pair = only_pair(report);
                assert_eq!(pair.classification, ContactClassification::Unknown);
                assert_eq!(
                    pair.unknown_reason,
                    Some(ContactUnknownReason::BudgetExceeded)
                );
                assert_eq!(report.triangle_checks, 0);
            }
        }
    }
}

#[test]
fn contact_preview_and_sampled_audit_apply_the_same_wide_pose_budget() {
    let (mut scene, _) = horizontal_pair(0.002);
    for _ in 0..512 {
        scene.add_root_node(Node::new());
    }
    let pose = ScenePose::from_rest(&scene).unwrap();
    let mut config = ContactAuditConfig::default();
    config.max_memory_bytes = 32 * 1024;
    let audit = analyze_pose_contacts(&scene, &pose, &config, None).unwrap();
    assert_eq!(audit.report.status_counts.unknown, 1);

    let preview = PreviewConfig::default().with_width(64).with_height(64);
    let output = render_pose_contact_preview(&scene, &pose, &preview, &config, None).unwrap();
    assert_eq!(output.report.contacts.as_ref(), Some(&audit.report));
}

#[test]
fn large_pair_detail_limit_cannot_spend_the_classification_budget() {
    let mut scene = Scene::new();
    for index in 0..100 {
        let x = f64::from(index) * 3.0;
        scene.add_mesh(LogicalMesh::new(vec![triangle([
            [x, 0.0, 0.0],
            [x + 1.0, 0.0, 0.0],
            [x, 1.0, 0.0],
        ])]));
    }
    for limit in [0, 256, 4950] {
        let mut config = contact_audit_config();
        config.contacts.max_memory_bytes = 256 * 1024;
        config.contacts.max_reported_pairs = limit;
        let audit = audit_scene(&scene, &config, None, None).unwrap();
        let report = audit.contacts.as_ref().unwrap();
        assert_eq!(report.status_counts.disjoint, 4950, "limit {limit}");
        assert_eq!(report.status_counts.unknown, 0);
        assert!(!report.incomplete);
        assert!(
            !audit
                .findings
                .iter()
                .any(|f| f.code.starts_with("contact."))
        );
        assert!(report.pairs.len() <= limit);
        assert_eq!(report.pairs.is_empty(), limit == 0);
    }
}

#[test]
fn omitted_body_pairs_rank_ahead_of_disjoint_and_resolve_to_body_ids() {
    let mut scene = Scene::new();
    for x in [0.0, 3.0, 6.0] {
        scene.add_mesh(LogicalMesh::new(vec![cuboid(
            [x, 0.0, 0.0],
            [x + 1.0, 1.0, 1.0],
        )]));
    }
    let mut config = ContactAuditConfig::default();
    config.max_bodies = 2;
    config.max_reported_pairs = 1;
    let report = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    assert_eq!(report.status_counts.unknown, 2);
    assert_eq!(report.status_counts.disjoint, 1);
    assert_eq!(report.unexamined_pairs, 2);
    let [example] = report.pairs.as_slice() else {
        panic!("{report:?}")
    };
    assert_eq!(example.classification, ContactClassification::Unknown);
    assert_eq!(
        example.unknown_reason,
        Some(ContactUnknownReason::BudgetExceeded)
    );
    assert_eq!([example.body_a, example.body_b], [0, 2]);
    assert_eq!(report.bodies[example.body_a].mesh.index(), 0);
    assert_eq!(report.bodies[example.body_b].mesh.index(), 2);
}

#[test]
fn missing_geometry_exhausts_the_budget_even_when_there_are_no_pairs() {
    let mut scene = Scene::new();
    let mut config = contact_audit_config();
    config.contacts.max_bodies = 0;
    for unknown_pairs in [0, 1] {
        scene.add_mesh(LogicalMesh::new(vec![cuboid([0.0; 3], [1.0; 3])]));
        let audit = audit_scene(&scene, &config, None, None).unwrap();
        let report = audit.contacts.as_ref().unwrap();
        assert!(report.incomplete);
        assert!(report.budget_incomplete);
        assert_eq!(report.status_counts.unknown, unknown_pairs);
        assert_eq!(report.unexamined_pairs, unknown_pairs);
        assert_finding(&audit, "contact.unknown", AuditSeverity::Error);
    }
}

#[test]
fn a_failed_third_body_extraction_leaves_earlier_pairs_enough_memory() {
    let mut scene = instanced_pair(
        vec![cuboid([0.0; 3], [1.0; 3])],
        vec![cuboid([0.5, 0.25, 0.125], [1.5, 1.25, 1.125])],
    );
    let mut large = triangle([[10.0, 0.0, 0.0], [11.0, 0.0, 0.0], [10.0, 1.0, 0.0]]);
    large.indices = Some([0, 1, 2].repeat(360));
    let third = scene.add_root_node(Node::new());
    attach(&mut scene, third, vec![large]);
    let mut config = ContactAuditConfig::default();
    config.max_reported_pairs = 0;
    config.max_memory_bytes = 65_200;
    let report = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    assert_eq!(report.bodies.len(), 2);
    assert_eq!(report.status_counts.intersecting, 1);
    assert_eq!(report.status_counts.unknown, 2);
    assert_eq!(report.unexamined_pairs, 2);
}
