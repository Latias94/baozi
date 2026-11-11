//! Production Space transactions retain branch identity and release independent output owners.

use super::super::super::super::tests::{
    PublishedEdit, build_populated_spatial_scene, finite_scene_edit_plans, publish_space_edit,
    try_build_single_trs_scene,
};
use super::super::super::{
    SceneEditRejection, SceneEditTransaction, build_finite_scene_edit,
    resolve_scene_space_conversion,
};
use super::tests::{open, open_with_control};
use super::*;
use crate::SceneValidationLimits;
use crate::canonical_scene::store::construction::node_scene::tests::{test_account, test_factory};
use crate::canonical_scene::store::construction::{
    SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit, final_progress,
};
use crate::canonical_scene::store::production::CanonicalProfileOwner;
use crate::canonical_scene::store::profile_provenance::{
    ProfileProvenanceRef, corrupt_profile_reference_for_test,
    issued_profile_segment_nonce_count_for_test,
};
use crate::canonical_scene::store::typed_storage::profile::StoredOperationKind;
use crate::space_conversion::TargetSpace;
use crate::{Axis, FrontFaceWinding, Handedness, ValidatedScene};
use baozi_operation::__retained_store_integration::authority::{
    FiniteStoreEntry, FiniteStoreExitCause, FiniteStoreInvocationRoot, RetainedStoreStartError,
    StoreOutputPolicy,
};
use baozi_operation::{
    CancellationSignal, OperationControl, PhysicalStorageAccount, StoreRuntimeError,
    StoreTerminalCause,
};
use std::cell::Cell;
use std::sync::{
    Arc,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};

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
    assert_eq!(
        after.as_node_scene().proof.generation(),
        Some(after.generation())
    );
}

fn assert_empty(account: &PhysicalStorageAccount) {
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    assert!(!account.snapshot().poisoned());
}

fn build(
    input: &ValidatedScene,
    assembly: &mut FiniteStoreOutputAssembly<
        '_,
        crate::canonical_scene::store::construction::SceneConstructionOwner,
        crate::canonical_scene::store::construction::SceneConstructionPhase,
        crate::canonical_scene::store::construction::SceneConstructionUnit,
    >,
    policy: StoreOutputPolicy,
) -> SceneEditCandidate {
    let resolved =
        resolve_scene_space_conversion(input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD))
            .unwrap();
    build_finite_scene_edit(
        SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
        assembly,
        policy,
    )
    .unwrap()
}

#[test]
fn chained_space_edits_parent_each_new_segment_to_the_previous_attachment() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let original = try_build_single_trs_scene(&account, SceneGenerationId::reserve).unwrap();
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
    assert_empty(&account);
}

#[test]
fn sibling_space_edits_keep_ancestor_nonce_and_reject_the_other_branch_address() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let original = try_build_single_trs_scene(&account, SceneGenerationId::reserve).unwrap();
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
    assert_empty(&account);
}

#[test]
fn actual_space_validation_rejects_corrupted_parent_segment_nonce_and_local() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let original = try_build_single_trs_scene(&account, SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let sibling = publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
    let sibling_nonce = sibling.output().profile.state.as_ref().segments[1]
        .lineage
        .as_ref()
        .nonce
        .get();
    let baseline = account.snapshot();
    for (component, replacement) in [
        (0, u64::MAX),
        (1, u64::MAX),
        (2, u64::MAX),
        (1, sibling_nonce),
    ] {
        let mut root = FiniteStoreInvocationRoot::new();
        let mut entry = FiniteStoreEntry::new(&account);
        let (mut assembly, policy) = open(&mut root, &mut entry);
        let resolved = resolve_scene_space_conversion(
            &input,
            TargetSpace::STANDARD,
            Some(TargetSpace::STANDARD),
        )
        .unwrap();
        corrupt_profile_reference_for_test(0, component, replacement);
        let error = match build_finite_scene_edit(
            SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
            &mut assembly,
            policy,
        ) {
            Ok(_) => panic!(
                "central validation accepted parent component {component} with {replacement}"
            ),
            Err(error) => error,
        };
        assert!(matches!(
            error,
            SceneEditRejection::Runtime(StoreRuntimeError::ConstructionInvariantUnverified)
        ));
        drop(assembly.reject(error.stable_code()).unwrap().handoff());
        drop(root);
        assert_eq!(
            account.snapshot().live_retained_bytes(),
            baseline.live_retained_bytes()
        );
        assert_eq!(
            account.snapshot().live_retained_allocations(),
            baseline.live_retained_allocations()
        );
    }
    drop(sibling);
    drop(input);
    drop(original.report);
    assert_empty(&account);
}

#[test]
fn startup_rejection_preserves_owned_domain_without_issuing_nonce_or_generation() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let generations = AtomicU64::new(0);
    let original =
        try_build_single_trs_scene(&account, || SceneGenerationId::reserve_from(&generations))
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let nonce_before = issued_profile_segment_nonce_count_for_test();
    let (ledger, _, dimensions, phases) = finite_scene_edit_plans(false);
    let (_, foreign_start, foreign_dimensions, foreign_phases) = finite_scene_edit_plans(false);
    let body_called = Cell::new(false);
    let error = match FiniteStoreInvocationRoot::<
        SceneConstructionOwner,
        SceneConstructionPhase,
        SceneConstructionUnit,
    >::run_output_operation(
        OperationControl::default(),
        ledger,
        &account,
        foreign_start,
        |_| body_called.set(true),
    ) {
        Ok(()) => panic!("foreign startup authority must be rejected"),
        Err(error) => error,
    };
    assert!(!body_called.get());
    assert_eq!(generations.load(Ordering::Relaxed), 1);
    assert_eq!(issued_profile_segment_nonce_count_for_test(), nonce_before);
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    assert_eq!(
        input.as_node_scene().proof.generation(),
        Some(input.generation())
    );
    drop(input);
    drop(original.report);
    assert!(matches!(
        error.cause(),
        FiniteStoreExitCause::Start(RetainedStoreStartError::Runtime(
            StoreRuntimeError::ForeignPhaseDomain { phase }
        )) if *phase == foreign_phases[2]
    ));
    let domain = error.domain().expect("startup retains the original domain");
    let dimension_semantic = domain
        .resolve_dimension(dimensions[2])
        .expect("startup retains the original dimension identity");
    assert_eq!(
        domain.try_admit_dimension(dimension_semantic),
        Some(dimensions[2])
    );
    assert_eq!(domain.resolve_dimension(foreign_dimensions[2]), None);
    let phase_semantic = domain
        .resolve_phase(phases[2])
        .expect("startup retains the original phase identity");
    assert_eq!(domain.try_admit_phase(phase_semantic), Some(phases[2]));
    assert_eq!(domain.resolve_phase(foreign_phases[2]), None);
    assert!(error.has_residue());
    drop(error);
    assert_empty(&account);
}

#[test]
fn post_nonce_allocation_rejection_keeps_source_prefix_and_owned_fallback() {
    let factory = test_factory();
    let probe = test_account(&factory, 1024);
    let original = try_build_single_trs_scene(&probe, SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let mut root = FiniteStoreInvocationRoot::new();
    let mut entry = FiniteStoreEntry::new(&probe);
    let (mut assembly, policy) = open(&mut root, &mut entry);
    let candidate = build(&input, &mut assembly, policy);
    let limit = probe.snapshot().peak_retained_allocations() - 1;
    drop(candidate);
    drop(assembly.reject(0x5343_1201).unwrap().handoff());
    drop(root);
    drop(input);
    drop(original.report);
    assert_empty(&probe);
    drop(probe);

    let account = test_account(&factory, limit);
    let generations = AtomicU64::new(0);
    let original =
        try_build_single_trs_scene(&account, || SceneGenerationId::reserve_from(&generations))
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let generation = input.generation();
    let baseline = account.snapshot();
    let nonce_before = issued_profile_segment_nonce_count_for_test();
    let mut root = FiniteStoreInvocationRoot::new();
    let mut entry = FiniteStoreEntry::new(&account);
    let (mut assembly, policy) = open(&mut root, &mut entry);
    let resolved =
        resolve_scene_space_conversion(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD))
            .unwrap();
    let cause = match build_finite_scene_edit(
        SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
        &mut assembly,
        policy,
    ) {
        Ok(_) => panic!("the bounded post-nonce allocation must be rejected"),
        Err(cause) => cause,
    };
    assert!(matches!(
        cause,
        SceneEditRejection::Runtime(StoreRuntimeError::PhysicalAllocationLimit {
            requested,
            limit: actual_limit,
        }) if requested > limit && actual_limit == limit
    ));
    assert_eq!(
        issued_profile_segment_nonce_count_for_test(),
        nonce_before + 1
    );
    assert_eq!(generations.load(Ordering::Relaxed), 1);
    assert_eq!(input.generation(), generation);
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    assert_eq!(
        input.as_node_scene().tables.spatial.as_ref().space,
        crate::SceneSpace::UNKNOWN
    );
    assert_eq!(input.as_node_scene().proof.generation(), Some(generation));
    let failure = assembly.reject(cause.stable_code()).unwrap().handoff();
    drop(root);
    let owned_failure_bytes =
        account.snapshot().live_retained_bytes() - baseline.live_retained_bytes();
    let owned_failure_allocations =
        account.snapshot().live_retained_allocations() - baseline.live_retained_allocations();
    assert!(owned_failure_bytes > 0);
    assert!(owned_failure_allocations > 0);
    drop(input);
    drop(original.report);
    assert_eq!(
        account.snapshot().live_retained_bytes(),
        owned_failure_bytes
    );
    assert_eq!(
        account.snapshot().live_retained_allocations(),
        owned_failure_allocations
    );
    assert!(failure.terminal_account.is_same_account(&account));
    assert_eq!(failure.fallback.value().code(), 23);
    let work = failure.facts.dimension(policy.work_dimension).unwrap();
    assert!(work.consumed() > 0);
    assert!(work.attempted() >= work.consumed());
    assert_eq!(
        failure
            .facts
            .dimension(policy.output_dimension)
            .unwrap()
            .committed_canonical_output(),
        0
    );
    assert_ne!(
        failure.facts.header().terminal_cause(),
        StoreTerminalCause::Success
    );
    drop(failure);
    assert_empty(&account);
}

#[test]
fn source_first_and_derived_first_release_keep_spatial_values_and_evidence_readable() {
    for source_first in [true, false] {
        let factory = test_factory();
        let account = test_account(&factory, 1024);
        let original = build_populated_spatial_scene(&account, &AtomicU64::new(1000));
        let input = ValidatedScene::from_node_scene(original.scene);
        let target = target(1.0, FrontFaceWinding::Clockwise);
        let PublishedEdit {
            scene,
            evidence,
            facts,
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
            assert_eq!(
                scene.as_node_scene().proof.generation(),
                Some(scene.generation())
            );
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
        assert!(matches!(
            facts.header().terminal_cause(),
            StoreTerminalCause::Success
        ));
        let SceneEditEvidence::SpaceConversion(evidence) = evidence else {
            panic!("actual spatial evidence")
        };
        assert_eq!(evidence.target(), target);
        assert_eq!(evidence.triangle_corner_order(), [0, 2, 1]);
        assert_ne!(evidence.input_generation(), evidence.output_generation());
        assert_eq!(evidence._store.root().scalar::<u32>(0, 0), Some(2));
        drop(evidence);
        assert_empty(&account);
    }
}

#[test]
fn dropping_candidate_and_committed_success_release_only_the_derived_branch() {
    for publish in [false, true] {
        let factory = test_factory();
        let account = test_account(&factory, 1024);
        let generations = AtomicU64::new(0);
        let original =
            try_build_single_trs_scene(&account, || SceneGenerationId::reserve_from(&generations))
                .unwrap();
        let input = ValidatedScene::from_node_scene(original.scene);
        let baseline = account.snapshot();
        let nonce_before = issued_profile_segment_nonce_count_for_test();
        let mut root = FiniteStoreInvocationRoot::new();
        let mut entry = FiniteStoreEntry::new(&account);
        let (mut assembly, policy) = open(&mut root, &mut entry);
        let candidate = build(&input, &mut assembly, policy);
        assert_eq!(
            issued_profile_segment_nonce_count_for_test(),
            nonce_before + 1
        );
        assert_eq!(generations.load(Ordering::Relaxed), 1);
        if publish {
            let prepared =
                publish_with_generation_source(candidate, assembly, final_progress(), || {
                    SceneGenerationId::reserve_from(&generations)
                })
                .unwrap();
            assert!(matches!(prepared, FiniteSceneEditPublication::Success(_)));
            assert_eq!(generations.load(Ordering::Relaxed), 2);
            drop(prepared);
        } else {
            drop(candidate);
            drop(assembly.reject(0x5343_1201).unwrap().handoff());
        }
        drop(root);
        assert_eq!(
            account.snapshot().live_retained_bytes(),
            baseline.live_retained_bytes()
        );
        assert_eq!(
            account.snapshot().live_retained_allocations(),
            baseline.live_retained_allocations()
        );
        assert_eq!(
            input
                .as_node_scene()
                .tables
                .profile
                .state
                .as_ref()
                .segments
                .len(),
            1
        );
        let next = SceneGenerationId::reserve_from(&generations)
            .unwrap()
            .into_id();
        assert_ne!(next, input.generation());
        assert_eq!(
            generations.load(Ordering::Relaxed),
            if publish { 3 } else { 2 }
        );
        drop(input);
        drop(original.report);
        assert_empty(&account);
    }
}

#[test]
fn generation_exhaustion_after_final_control_leaves_only_an_invisible_segment_nonce_gap() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let generations = AtomicU64::new(0);
    let original =
        try_build_single_trs_scene(&account, || SceneGenerationId::reserve_from(&generations))
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let baseline = account.snapshot();
    let nonce_before = issued_profile_segment_nonce_count_for_test();
    let mut root = FiniteStoreInvocationRoot::new();
    let mut entry = FiniteStoreEntry::new(&account);
    let (mut assembly, policy) = open(&mut root, &mut entry);
    let candidate = build(&input, &mut assembly, policy);
    let prepared = publish_with_generation_source(candidate, assembly, final_progress(), || {
        Err(SceneGenerationError::Exhausted)
    })
    .unwrap();
    let FiniteSceneEditPublication::MinimalFallback { store } = prepared else {
        panic!("exhaustion must publish the finite fallback")
    };
    assert_eq!(generations.load(Ordering::Relaxed), 1);
    assert_eq!(
        issued_profile_segment_nonce_count_for_test(),
        nonce_before + 1
    );
    assert_eq!(
        input
            .as_node_scene()
            .tables
            .profile
            .state
            .as_ref()
            .segments
            .len(),
        1
    );
    drop(store.handoff());
    drop(root);
    assert_eq!(
        account.snapshot().live_retained_bytes(),
        baseline.live_retained_bytes()
    );
    assert_eq!(
        account.snapshot().live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    drop(input);
    drop(original.report);
    assert_empty(&account);
}

#[test]
fn generation_source_panic_after_reservation_drops_candidate_before_containing_the_root() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let generations = AtomicU64::new(0);
    let original =
        try_build_single_trs_scene(&account, || SceneGenerationId::reserve_from(&generations))
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let mut root = FiniteStoreInvocationRoot::new();
    let mut entry = FiniteStoreEntry::new(&account);
    let (mut assembly, policy) = open(&mut root, &mut entry);
    let candidate = build(&input, &mut assembly, policy);
    let before = account.snapshot();
    drop(candidate);
    let after = account.snapshot();
    let typed_bytes = before.live_retained_bytes() - after.live_retained_bytes();
    let typed_allocations = before.live_retained_allocations() - after.live_retained_allocations();
    assert!(typed_bytes > 0);
    assert!(typed_allocations > 0);
    drop(assembly.reject(0x5343_1201).unwrap().handoff());
    drop(root);
    let mut root = FiniteStoreInvocationRoot::new();
    let mut entry = FiniteStoreEntry::new(&account);
    let (mut assembly, policy) = open(&mut root, &mut entry);
    let candidate = build(&input, &mut assembly, policy);
    let before = account.snapshot();
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _ = publish_with_generation_source(candidate, assembly, final_progress(), || {
            let _reserved = SceneGenerationId::reserve_from(&generations).unwrap();
            panic!("edit generation source after reservation")
        });
    }));
    let payload = match panic {
        Err(payload) => payload,
        Ok(()) => panic!("the generation source panic must resume"),
    };
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"edit generation source after reservation")
    );
    assert_eq!(generations.load(Ordering::Relaxed), 2);
    let after = account.snapshot();
    assert!(after.poisoned());
    assert_eq!(
        after.live_retained_bytes(),
        before.live_retained_bytes() - typed_bytes
    );
    assert_eq!(
        after.live_retained_allocations(),
        before.live_retained_allocations() - typed_allocations
    );
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    assert_eq!(
        input.as_node_scene().proof.generation(),
        Some(input.generation())
    );
    drop(payload);
    drop(input);
    drop(original.report);
    drop(root);
}

#[test]
fn generation_capture_drop_panic_burns_once_and_contains_without_more_control_polls() {
    struct PollCounter(Arc<AtomicUsize>);
    impl CancellationSignal for PollCounter {
        fn is_cancelled(&self) -> bool {
            self.0.fetch_add(1, Ordering::Relaxed);
            false
        }
    }
    struct GenerationCapture<'a> {
        drops: &'a Cell<usize>,
        polls_at_drop: &'a Cell<usize>,
        polls: &'a AtomicUsize,
        account: &'a PhysicalStorageAccount,
        before_candidate: u64,
    }
    impl Drop for GenerationCapture<'_> {
        fn drop(&mut self) {
            self.drops.set(self.drops.get() + 1);
            self.polls_at_drop.set(self.polls.load(Ordering::Relaxed));
            assert!(self.account.snapshot().live_retained_bytes() > self.before_candidate);
            std::panic::panic_any("edit generation capture drop");
        }
    }

    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let generations = AtomicU64::new(0);
    let original =
        try_build_single_trs_scene(&account, || SceneGenerationId::reserve_from(&generations))
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let polls = Arc::new(AtomicUsize::new(0));
    let mut root = FiniteStoreInvocationRoot::new();
    let mut entry = FiniteStoreEntry::new(&account);
    let (mut assembly, policy) = open_with_control(
        &mut root,
        &mut entry,
        OperationControl::default().with_cancellation(PollCounter(Arc::clone(&polls))),
    );
    let before_candidate = account.snapshot().live_retained_bytes();
    let candidate = build(&input, &mut assembly, policy);
    let before_panic = account.snapshot();
    let calls = Cell::new(0);
    let drops = Cell::new(0);
    let polls_at_drop = Cell::new(0);
    let capture = GenerationCapture {
        drops: &drops,
        polls_at_drop: &polls_at_drop,
        polls: &polls,
        account: &account,
        before_candidate,
    };
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _ = publish_with_generation_source(candidate, assembly, final_progress(), || {
            let _capture = capture;
            calls.set(calls.get() + 1);
            SceneGenerationId::reserve_from(&generations)
        });
    }));
    let payload = match panic {
        Err(payload) => payload,
        Ok(()) => panic!("the capture destructor panic must resume"),
    };
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"edit generation capture drop")
    );
    assert_eq!(calls.get(), 1);
    assert_eq!(drops.get(), 1);
    assert_eq!(generations.load(Ordering::Relaxed), 2);
    assert!(polls_at_drop.get() > 0);
    assert_eq!(polls.load(Ordering::Relaxed), polls_at_drop.get());
    let contained = account.snapshot();
    assert!(contained.poisoned());
    assert!(contained.live_retained_bytes() < before_panic.live_retained_bytes());
    assert!(contained.live_retained_allocations() < before_panic.live_retained_allocations());
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    assert_eq!(
        input.as_node_scene().proof.generation(),
        Some(input.generation())
    );
    drop(payload);
    drop(input);
    drop(original.report);
    drop(root);
    assert_eq!(polls.load(Ordering::Relaxed), polls_at_drop.get());
    assert_eq!(drops.get(), 1);
}

#[test]
fn host_unwind_releases_the_published_branch_and_keeps_the_source_readable() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let original = try_build_single_trs_scene(&account, SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let baseline = account.snapshot();
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _published =
            publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
        panic!("host after actual edit publication")
    }));
    assert!(panic.is_err());
    drop(panic);
    assert_eq!(
        account.snapshot().live_retained_bytes(),
        baseline.live_retained_bytes()
    );
    assert_eq!(
        account.snapshot().live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    drop(input);
    drop(original.report);
    assert_empty(&account);
}
