use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, AuthoredTransform,
    CancellationToken, InfluenceRows, LogicalMesh, Mat4, MorphDelta, MorphMode, MorphTargetDeltas,
    MorphTargetInfo, Node, Scene, Skin,
};
use baozi_eval::{
    ContactAuditConfig, ContactClassification, ContactUnknownReason, EvalError, ScenePose,
    analyze_pose_contacts, analyze_scene_contacts,
    audit::{AuditSeverity, audit_scene, audit_scene_at_pose},
};

use super::mating::{horizontal_pair, mating_config, mating_patch};
use super::preview::{AMBER, assert_color, render_contact};
use crate::{
    analyze, assert_close, assert_finding, assert_only_disjoint, attach, contact_audit_config,
    cuboid, has_finding, instanced_pair, only_pair, sample_end, sample_translation, tetrahedron,
    translated_node, translation,
};

#[test]
fn sampled_child_retains_a_two_millimeter_gap_at_two_to_the_24_meters() {
    let mut scene = Scene::new();
    let wide_offset = 16_777_216.0;
    let parent = scene.add_root_node(translated_node([wide_offset, 0.0, 0.0]));
    let child = scene.add_child_node(parent, Node::new()).unwrap();
    attach(&mut scene, parent, vec![cuboid([0.0; 3], [1.0; 3])]);
    attach(
        &mut scene,
        child,
        vec![cuboid([1.0, 0.25, 0.25], [2.0, 0.75, 0.75])],
    );
    let pose = sample_translation(&mut scene, child, [0.0; 3], [0.002, 0.0, 0.0]);
    assert_eq!(
        only_pair(&analyze(&scene)).classification,
        ContactClassification::Contact
    );

    let report = analyze_pose_contacts(&scene, &pose, &ContactAuditConfig::default(), None)
        .unwrap()
        .report;
    let pair = only_pair(&report);
    assert_eq!(pair.classification, ContactClassification::NearGap);
    assert_close(pair.min_surface_distance_m.unwrap(), 0.002, 1e-8);
    let target_witness = pair.witness_a.unwrap();
    let child_witness = pair.witness_b.unwrap();
    assert_close(target_witness[0], f64::from(wide_offset) + 1.0, 1e-8);
    assert_close(child_witness[0] - target_witness[0], 0.002, 1e-8);
    for (target_axis, child_axis) in target_witness.into_iter().zip(child_witness).skip(1) {
        assert!((0.25..=0.75).contains(&target_axis));
        assert_close(child_axis, target_axis, 1e-8);
    }
    let audit = audit_scene_at_pose(&scene, &pose, &contact_audit_config(), None, None).unwrap();
    let pair = only_pair(audit.contacts.as_ref().unwrap());
    assert_eq!(pair.classification, ContactClassification::NearGap);
    assert_close(pair.min_surface_distance_m.unwrap(), 0.002, 1e-8);
    assert_finding(&audit, "contact.near_gap", AuditSeverity::Info);
    let preview = render_contact(&scene, &pose, &ContactAuditConfig::default());
    assert_color(&preview, AMBER);
}

#[test]
fn relative_position_morph_preserves_millimeter_contact_changes_at_large_coordinates() {
    assert_large_coordinate_box_morph(MorphMode::Relative);
}

#[test]
fn absolute_position_morph_preserves_millimeter_contact_changes_at_large_coordinates() {
    assert_large_coordinate_box_morph(MorphMode::Absolute);
}

fn assert_large_coordinate_box_morph(mode: MorphMode) {
    const X: f64 = 16_777_216.0;
    const SHIFT: f32 = 1.0 / 512.0;
    let classify = |sign: f32| {
        let left = cuboid([X - 4.0, 0.0, 0.0], [X, 1.0, 1.0]);
        let mut right = cuboid([X, 0.25, 0.25], [X + 4.0, 0.75, 0.75]);
        let base: Vec<[f32; 3]> = right
            .positions
            .as_f64()
            .unwrap()
            .iter()
            .map(|point| point.map(|axis| axis as f32))
            .collect();
        let (weight, values) = if mode == MorphMode::Absolute {
            // An exactly representable replacement 4 m away yields a 2^-9 m shift.
            let values = base.iter().map(|&[x, y, z]| [x + sign * 4.0, y, z]);
            (SHIFT / 4.0, values.collect())
        } else {
            (1.0, vec![[sign * SHIFT, 0.0, 0.0]; base.len()])
        };
        right.positions = base.into();
        right
            .morph_deltas
            .push(MorphTargetDeltas::default().with_positions(Some(MorphDelta::Dense(values))));
        let mut scene = instanced_pair(vec![left], vec![right]);
        scene.meshes[1]
            .morph_targets
            .push(MorphTargetInfo::default().with_mode(mode));
        scene.meshes[1].default_morph_weights.push(weight);
        let report = analyze(&scene);
        let pair = only_pair(&report);
        (pair.classification, pair.min_surface_distance_m)
    };
    let (overlap, _) = classify(-1.0);
    let (gap, clearance) = classify(1.0);
    assert_eq!(
        [overlap, gap],
        [
            ContactClassification::Intersecting,
            ContactClassification::NearGap
        ]
    );
    assert_eq!(clearance, Some(f64::from(SHIFT)));
}

#[test]
fn clearance_and_witness_coordinates_are_in_scene_meters() {
    let mut scene = instanced_pair(
        vec![cuboid([0.0; 3], [1000.0; 3])],
        vec![cuboid([1002.0, 250.0, 250.0], [1500.0, 750.0, 750.0])],
    );
    scene.space.unit_scale_to_meters = Some(0.001);
    let report = analyze(&scene);
    let pair = only_pair(&report);
    assert_eq!(pair.classification, ContactClassification::NearGap);
    assert_close(pair.min_surface_distance_m.unwrap(), 0.002, 1e-12);
    assert_close(pair.witness_a.unwrap()[0], 1.0, 1e-12);
    assert_close(pair.witness_b.unwrap()[0], 1.002, 1e-12);
}

#[test]
fn sampled_skin_moves_the_interface_but_disables_the_mating_exemption() {
    let (mut scene, [target, child]) = horizontal_pair(0.0);
    let joint = scene.add_root_node(translated_node([0.0, 0.0, 0.02]));
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    scene[child].skin = Some(skin);
    let child_mesh = scene[child].mesh;
    scene[child_mesh].primitives[0].influences = Some(InfluenceRows::new(
        (0..=8).collect(),
        vec![0; 8],
        vec![1.0; 8],
    ));
    let pose = sample_translation(&mut scene, joint, [0.0, 0.0, 0.02], [0.0, 0.0, 0.002]);
    assert_only_disjoint(&analyze(&scene));

    let config = mating_config(mating_patch(scene[target].node, scene[child].node, 0.002));
    let audit = audit_scene_at_pose(&scene, &pose, &config, None, None).unwrap();
    let report = audit.contacts.as_ref().unwrap();
    let pair = only_pair(report);
    assert_eq!(pair.classification, ContactClassification::NearGap);
    assert_close(pair.min_surface_distance_m.unwrap(), 0.002, 1e-9);
    assert!(!report.bodies[pair.body_a].deformed);
    assert!(report.bodies[pair.body_b].deformed);
    assert!(!pair.exempted_mating);
    assert!(has_finding(&audit, "contact.mating_deformed"));
}

#[test]
fn only_an_active_morph_disables_an_otherwise_valid_mating_exemption() {
    let (mut scene, [target, child]) = horizontal_pair(0.002);
    let mesh = scene[child].mesh;
    scene[mesh].morph_targets.push(MorphTargetInfo::default());
    scene[mesh].default_morph_weights.push(0.0);
    let offsets = MorphDelta::Dense(vec![[0.0, 0.0, 0.000125]; 8]);
    scene[mesh].primitives[0]
        .morph_deltas
        .push(MorphTargetDeltas::default().with_positions(Some(offsets)));
    let pose = sample_end(
        &mut scene,
        AnimationChannel::new(
            AnimationTarget::SparseMorphWeight {
                instance: child,
                target_index: 0,
            },
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.0, 1.0]),
        ),
    );
    let config = mating_config(mating_patch(scene[target].node, scene[child].node, 0.002));
    let rest = audit_scene(&scene, &config, None, None).unwrap();
    let rest_report = rest.contacts.as_ref().unwrap();
    let rest_pair = only_pair(rest_report);
    assert!(rest_pair.exempted_mating);
    assert!(!rest_report.bodies[rest_pair.body_b].deformed);
    assert!(!has_finding(&rest, "contact.mating_deformed"));

    let audit = audit_scene_at_pose(&scene, &pose, &config, None, None).unwrap();
    let report = audit.contacts.as_ref().unwrap();
    let pair = only_pair(report);
    assert_eq!(pair.classification, ContactClassification::NearGap);
    assert_close(pair.min_surface_distance_m.unwrap(), 0.002125, 1e-9);
    assert!(report.bodies[pair.body_b].deformed);
    assert!(!pair.exempted_mating);
    assert!(has_finding(&audit, "contact.mating_deformed"));
}

#[test]
fn morph_can_invalidate_an_authored_closed_shell_at_the_sampled_pose() {
    let mut outer = tetrahedron([[0.0; 3], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]]);
    let collapse = MorphDelta::Sparse {
        indices: vec![3],
        values: vec![[0.0, 0.0, -2.0]],
    };
    outer
        .morph_deltas
        .push(MorphTargetDeltas::default().with_positions(Some(collapse)));
    let mut scene = instanced_pair(
        vec![outer],
        vec![cuboid([0.25, 0.25, 0.0], [0.5, 0.5, 0.25])],
    );
    scene.meshes[0]
        .morph_targets
        .push(MorphTargetInfo::default());
    scene.meshes[0].default_morph_weights.push(0.0);
    let instance = scene.mesh_instances_iter().next().unwrap().0;
    let pose = sample_end(
        &mut scene,
        AnimationChannel::new(
            AnimationTarget::SparseMorphWeight {
                instance,
                target_index: 0,
            },
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Scalar(vec![0.0, 1.0]),
        ),
    );
    assert_eq!(
        only_pair(&analyze(&scene)).classification,
        ContactClassification::Intersecting
    );

    let audit = audit_scene_at_pose(&scene, &pose, &contact_audit_config(), None, None).unwrap();
    let report = audit.contacts.as_ref().unwrap();
    let pair = only_pair(report);
    assert!(report.bodies[pair.body_a].deformed);
    assert_eq!(pair.classification, ContactClassification::Unknown);
    assert_eq!(
        pair.unknown_reason,
        Some(ContactUnknownReason::DegenerateGeometry)
    );
    assert_finding(&audit, "contact.unknown", AuditSeverity::Error);
}

#[test]
fn placements_respect_sampled_ancestor_visibility_and_skip_empty_batches() {
    let mut scene = Scene::new();
    let primary = scene.add_root_node(Node::new());
    let ancestor = scene.add_root_node(Node::new());
    scene[ancestor].visible = false;
    let descendant = scene.add_child_node(ancestor, Node::new()).unwrap();
    let empty = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![cuboid([0.0; 3], [1.0; 3])]));
    scene.add_mesh(scene[mesh].clone());
    let repeated = scene.add_mesh_instance(primary, mesh).unwrap();
    scene[repeated].instance_transforms = Some(vec![
        AuthoredTransform::IDENTITY,
        translation([1.0, 0.0, 0.0]),
    ]);
    let hidden = scene.add_mesh_instance(descendant, mesh).unwrap();
    let empty = scene.add_mesh_instance(empty, mesh).unwrap();
    scene[empty].instance_transforms = Some(Vec::new());
    let pose = sample_end(
        &mut scene,
        AnimationChannel::new(
            AnimationTarget::Pointer(format!(
                "/nodes/{}/extensions/KHR_node_visibility/visible",
                ancestor.index()
            )),
            AnimationInterpolation::Step,
            vec![0.0, 1.0],
            AnimationValues::Bool(vec![false, true]),
        ),
    );
    let rest = analyze(&scene);
    assert_eq!(
        only_pair(&rest).classification,
        ContactClassification::Contact
    );
    let sample = analyze_pose_contacts(&scene, &pose, &ContactAuditConfig::default(), None)
        .unwrap()
        .report;
    let body_keys = |report: &baozi_eval::ContactAuditReport| {
        report
            .bodies
            .iter()
            .map(|body| (body.mesh, body.instance, body.node, body.placement_index))
            .collect::<Vec<_>>()
    };
    let repeated_keys = [
        (mesh, Some(repeated), Some(primary), 0),
        (mesh, Some(repeated), Some(primary), 1),
    ];
    assert_eq!(body_keys(&rest), repeated_keys);
    assert_eq!(
        body_keys(&sample),
        [
            repeated_keys[0],
            repeated_keys[1],
            (mesh, Some(hidden), Some(descendant), 0),
        ]
    );
    assert_eq!(sample.status_counts.intersecting, 1);
    assert_eq!(sample.status_counts.contact, 2);
    assert!(!sample.incomplete);

    scene[primary].visible = false;
    let all_hidden = analyze(&scene);
    assert!(all_hidden.bodies.is_empty());
    assert!(all_hidden.pairs.is_empty());
    assert!(!all_hidden.incomplete);
}

#[test]
fn cancelled_contact_entry_points_return_cancellation_without_reporting_cleanliness() {
    let (scene, _) = horizontal_pair(0.002);
    let pose = ScenePose::from_rest(&scene).unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let config = contact_audit_config();
    assert!(matches!(
        analyze_scene_contacts(&scene, &config.contacts, Some(&cancel)),
        Err(EvalError::Cancelled)
    ));
    assert!(matches!(
        analyze_pose_contacts(&scene, &pose, &config.contacts, Some(&cancel)),
        Err(EvalError::Cancelled)
    ));
    assert!(matches!(
        audit_scene(&scene, &config, None, Some(&cancel)),
        Err(EvalError::Cancelled)
    ));
    assert!(matches!(
        audit_scene_at_pose(&scene, &pose, &config, None, Some(&cancel)),
        Err(EvalError::Cancelled)
    ));
}
