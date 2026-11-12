//! Actual direct Space edits preserve branch provenance and independent physical owners.

use super::super::super::tests::{
    PublishedEdit, build_populated_spatial_scene, direct_scene_edit_operation, publish_space_edit,
    try_build_single_trs_scene,
};
use super::super::{
    SceneEditRejection, SceneEditTransaction, build_direct_scene_edit,
    resolve_scene_space_conversion,
};
use super::*;
use crate::SceneValidationLimits;
use crate::canonical_scene::store::construction::node_scene::tests::{test_account, test_factory};
use crate::canonical_scene::store::construction::{TestDimension, final_progress};
use crate::canonical_scene::store::production::CanonicalProfileOwner;
use crate::canonical_scene::store::profile_provenance::{
    ProfileProvenanceRef, corrupt_profile_reference_for_test,
};
use crate::canonical_scene::store::typed_storage::profile::StoredOperationKind;
use crate::{Axis, FrontFaceWinding, Handedness};
use baozi_operation::{OperationControl, StoreRuntimeError};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::AtomicU64;

fn target(units: f64, winding: FrontFaceWinding) -> TargetSpace {
    TargetSpace::try_new(
        Handedness::Right,
        Axis::PositiveY,
        Axis::NegativeZ,
        units,
        winding,
    )
    .unwrap()
}

fn scene_refs(scene: &ValidatedScene) -> &[ProfileProvenanceRef] {
    let state = scene.as_node_scene().tables.profile.state.as_ref();
    state
        .owners
        .iter()
        .find(|row| row.owner == CanonicalProfileOwner::Scene)
        .unwrap()
        .attachments
        .get(&state.attachments)
        .unwrap()
}

fn assert_step(before: &ValidatedScene, after: &ValidatedScene, target: TargetSpace) {
    let source = before.as_node_scene().tables.profile.state.as_ref();
    let output = &after.as_node_scene().tables.profile;
    let state = output.state.as_ref();
    assert_eq!(state.segments.len(), source.segments.len() + 1);
    let refs = scene_refs(after);
    assert_eq!(refs.len(), 1);
    assert_eq!(refs[0].segment() as usize, source.segments.len());
    let (_, node) = output.resolve(refs[0]).unwrap();
    let segment = state.segments.last().unwrap().lineage.as_ref();
    assert_eq!(node.parents.get(&segment.parents), Some(scene_refs(before)));
    assert!(matches!(
        segment.operations[0].kind,
        StoredOperationKind::Transform
    ));
    assert_eq!(
        segment.operations[0].options,
        resolve_scene_space_conversion(before, target, Some(TargetSpace::STANDARD))
            .unwrap()
            .options_digest()
    );
    for (before, after) in source.segments.iter().zip(&state.segments) {
        assert!(std::ptr::eq(
            before.lineage.as_ref(),
            after.lineage.as_ref()
        ));
    }
    assert_ne!(before.generation(), after.generation());
}

#[test]
fn chained_space_edits_parent_each_new_segment_to_the_previous_attachment() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let original = try_build_single_trs_scene(account, SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let first = publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
    assert_step(&input, &first.scene, TargetSpace::STANDARD);
    let second_target = target(0.5, FrontFaceWinding::CounterClockwise);
    let second = publish_space_edit(&first.scene, second_target, None);
    assert_step(&first.scene, &second.scene, second_target);
    let ancestor = scene_refs(&input).to_vec();
    let previous = scene_refs(&first.scene).to_vec();
    let first_nonce = first.output().profile.state.as_ref().segments[1]
        .lineage
        .as_ref()
        .nonce;
    let last_nonce = second.output().profile.state.as_ref().segments[2]
        .lineage
        .as_ref()
        .nonce;
    assert_ne!(first_nonce, last_nonce);
    drop(input);
    drop(original.report);
    drop(first);
    let profile = &second.output().profile;
    assert!(
        ancestor
            .iter()
            .all(|&reference| profile.resolve(reference).is_some())
    );
    assert!(
        previous
            .iter()
            .all(|&reference| profile.resolve(reference).is_some())
    );
    let (_, node) = profile.resolve(scene_refs(&second.scene)[0]).unwrap();
    assert_eq!(node.depth, 3);
    drop(second);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn sibling_space_edits_keep_ancestor_nonce_and_reject_the_other_branch_address() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let original = try_build_single_trs_scene(account, SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let left = publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
    let right_target = target(0.5, FrontFaceWinding::CounterClockwise);
    let right = publish_space_edit(&input, right_target, Some(TargetSpace::STANDARD));
    assert_step(&input, &left.scene, TargetSpace::STANDARD);
    assert_step(&input, &right.scene, right_target);
    let ancestor = input.as_node_scene().tables.profile.state.as_ref().segments[0]
        .lineage
        .as_ref()
        .nonce;
    let left_state = left.output().profile.state.as_ref();
    let right_state = right.output().profile.state.as_ref();
    assert_eq!(left_state.segments[0].lineage.as_ref().nonce, ancestor);
    assert_eq!(right_state.segments[0].lineage.as_ref().nonce, ancestor);
    assert_ne!(left_state.segments[1].lineage.as_ref().nonce, ancestor);
    assert_ne!(right_state.segments[1].lineage.as_ref().nonce, ancestor);
    assert_ne!(
        left_state.segments[1].lineage.as_ref().nonce,
        right_state.segments[1].lineage.as_ref().nonce
    );
    assert!(
        left.output()
            .profile
            .resolve(scene_refs(&right.scene)[0])
            .is_none()
    );
    assert!(
        right
            .output()
            .profile
            .resolve(scene_refs(&left.scene)[0])
            .is_none()
    );
    drop(input);
    drop(original.report);
    assert!(
        left.output()
            .profile
            .resolve(scene_refs(&left.scene)[0])
            .is_some()
    );
    assert!(
        right
            .output()
            .profile
            .resolve(scene_refs(&right.scene)[0])
            .is_some()
    );
    drop(left);
    drop(right);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn source_first_and_derived_first_release_keep_spatial_values_and_evidence_readable() {
    for source_first in [true, false] {
        let factory = test_factory();
        let account = test_account(&factory, 1024);
        let original = build_populated_spatial_scene(account, &AtomicU64::new(1000));
        let input = ValidatedScene::from_node_scene(original.scene);
        let target = target(1.0, FrontFaceWinding::Clockwise);
        let PublishedEdit {
            scene,
            evidence,
            snapshot,
        } = publish_space_edit(&input, target, None);
        assert!(std::ptr::eq(
            input.as_node_scene().read_nodes(),
            scene.as_node_scene().read_nodes()
        ));
        let assert_spatial = |scene: &ValidatedScene| {
            let spatial = scene.as_node_scene().tables.spatial.as_ref();
            assert_eq!(spatial.cameras.len(), 1);
            assert_eq!(spatial.lights.len(), 1);
            assert_eq!(spatial.lights[0].kind().range(), Some(50.0));
            assert_eq!(spatial.lights[0].intensity().to_bits(), 10.0_f32.to_bits());
            assert_eq!(scene.as_node_scene().read_nodes().nodes.len(), 2);
        };
        if source_first {
            drop(input);
            drop(original.report);
            assert_spatial(&scene);
            drop(scene);
        } else {
            drop(scene);
            assert_spatial(&input);
            drop(input);
            drop(original.report);
        }
        assert!(
            snapshot
                .as_ref()
                .dimension(TestDimension::Work as usize)
                .is_some_and(|dimension| dimension.consumed() > 0)
        );
        drop(snapshot);
        let SceneEditEvidence::SpaceConversion(evidence) = evidence else {
            panic!("actual spatial evidence")
        };
        assert_eq!(evidence.target(), target);
        assert_eq!(evidence.triangle_corner_order(), [0, 2, 1]);
        assert_ne!(evidence.input_generation(), evidence.output_generation());
        assert_eq!(
            factory.snapshot().live_accounts(),
            0,
            "space facts retain no allocation"
        );
    }
}

#[test]
fn host_unwind_releases_the_published_branch_and_keeps_the_source_readable() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let original = try_build_single_trs_scene(account, SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let baseline = input.as_node_scene().lineage().account().snapshot();
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _published =
            publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
        panic!("host after actual edit publication")
    }));
    assert!(panic.is_err());
    drop(panic);
    assert_eq!(
        input
            .as_node_scene()
            .lineage()
            .account()
            .snapshot()
            .live_retained_bytes(),
        baseline.live_retained_bytes()
    );
    assert_eq!(
        input
            .as_node_scene()
            .lineage()
            .account()
            .snapshot()
            .live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn direct_space_relations_reject_corrupted_parent_segment_nonce_and_local() {
    let factory = test_factory();
    let original =
        try_build_single_trs_scene(test_account(&factory, 1024), SceneGenerationId::reserve)
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let sibling = publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
    let sibling_nonce = sibling.output().profile.state.as_ref().segments[1]
        .lineage
        .as_ref()
        .nonce
        .get();
    let baseline = input.as_node_scene().lineage().account().snapshot();
    for (component, replacement) in [
        (0, u64::MAX),
        (1, u64::MAX),
        (2, u64::MAX),
        (1, sibling_nonce),
    ] {
        let (mut operation, _, evidence_dimension) =
            direct_scene_edit_operation(&input, OperationControl::default());
        let resolved = resolve_scene_space_conversion(
            &input,
            TargetSpace::STANDARD,
            Some(TargetSpace::STANDARD),
        )
        .unwrap();
        corrupt_profile_reference_for_test(0, component, replacement);
        let cause = match build_direct_scene_edit(
            SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
            &mut operation,
            evidence_dimension,
        ) {
            Ok(_) => panic!(
                "central validation accepted parent component {component} with {replacement}"
            ),
            Err(cause) => cause,
        };
        assert!(matches!(
            cause,
            SceneEditRejection::Runtime(StoreRuntimeError::ConstructionInvariantUnverified)
        ));
        let finished = operation
            .finish_without_output(Some(cause.stable_code()), final_progress())
            .unwrap();
        assert!(finished.output.is_none());
        drop(finished);
        let after = input.as_node_scene().lineage().account().snapshot();
        assert_eq!(after.live_retained_bytes(), baseline.live_retained_bytes());
        assert_eq!(
            after.live_retained_allocations(),
            baseline.live_retained_allocations()
        );
        assert!(!after.poisoned());
    }
    drop(sibling);
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
