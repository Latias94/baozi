//! Finalizes one actual typed edit after all preparation buffers have been released.

use super::super::SceneEditCandidate;
use super::{SceneEditEvidence, SceneEditGenerationRejection, handoff_evidence};
use crate::canonical_scene::store::construction::node_scene::SceneStorage;
use crate::identity::{ReservedSceneGeneration, SceneGenerationError, SceneGenerationId};
use baozi_operation::__retained_store_integration::authority::{
    FiniteStoreExitError, FiniteStoreOutputAssembly, PreparedFiniteStoreFallback,
};
use baozi_operation::{
    FinalProgress, FiniteStoreFacts, OperationOwner, ProgressPhase, ProgressUnit,
};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

#[must_use = "the finite edit publication owns its terminal storage and facts"]
#[allow(
    clippy::large_enum_variant,
    reason = "the original committed Scene and finite fallback remain inline without terminal allocation"
)]
pub enum FiniteSceneEditPublication {
    Success(FiniteSceneEditPublishedSuccess),
    MinimalFallback { store: PreparedFiniteStoreFallback },
}

#[must_use = "published edit success must be transferred to its caller"]
pub struct FiniteSceneEditPublishedSuccess {
    scene: SceneStorage,
    evidence: SceneEditEvidence,
    facts: FiniteStoreFacts,
}

impl FiniteSceneEditPublishedSuccess {
    pub fn into_parts(self) -> (crate::ValidatedScene, SceneEditEvidence, FiniteStoreFacts) {
        (
            crate::ValidatedScene::from_node_scene(self.scene),
            self.evidence,
            self.facts,
        )
    }
}

/// Qualifies the actual destination and final control before reserving a generation.
/// Only successful commit binds the proof and moves the owners into a public Scene.
#[allow(
    clippy::result_large_err,
    reason = "finite failures retain their original domain and residue"
)]
pub fn publish_finite_scene_edit<'inv, O, PP, U>(
    candidate: SceneEditCandidate,
    assembly: FiniteStoreOutputAssembly<'inv, O, PP, U>,
    progress: FinalProgress<PP, U>,
) -> Result<FiniteSceneEditPublication, FiniteStoreExitError<O, PP, U>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    publish_with_generation_source(candidate, assembly, progress, SceneGenerationId::reserve)
}

#[allow(
    clippy::result_large_err,
    reason = "finite failures retain their original domain and residue"
)]
fn publish_with_generation_source<'inv, O, PP, U>(
    candidate: SceneEditCandidate,
    assembly: FiniteStoreOutputAssembly<'inv, O, PP, U>,
    progress: FinalProgress<PP, U>,
    reserve: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
) -> Result<FiniteSceneEditPublication, FiniteStoreExitError<O, PP, U>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    let SceneEditCandidate {
        scene,
        origin,
        evidence,
        handoff,
    } = candidate;
    let permit = match assembly.issue_finalization_with_evidence(origin, evidence, progress) {
        Ok(permit) => permit,
        Err(cause) => {
            drop(scene);
            return Err(cause);
        }
    };
    let generation = match catch_unwind(AssertUnwindSafe(reserve)) {
        Ok(Ok(generation)) => generation,
        Ok(Err(SceneGenerationError::Exhausted)) => {
            drop(scene);
            return permit
                .reject(SceneEditGenerationRejection.stable_code())
                .map(|store| FiniteSceneEditPublication::MinimalFallback { store });
        }
        Err(payload) => {
            drop(scene);
            drop(permit.contain());
            resume_unwind(payload);
        }
    };
    let (lineage, store, facts) = match permit.commit() {
        Ok(published) => published,
        Err(cause) => {
            drop(scene);
            return Err(cause);
        }
    };
    let evidence = handoff_evidence(handoff, generation.id(), store);
    let scene = scene.into_scene(generation.into_id(), lineage);
    Ok(FiniteSceneEditPublication::Success(
        FiniteSceneEditPublishedSuccess {
            scene,
            evidence,
            facts,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SceneValidationLimits;
    use crate::canonical_scene::store::construction::node_scene::edit::tests::{
        finite_output_policy, finite_scene_edit_plans, try_build_single_trs_scene,
    };
    use crate::canonical_scene::store::construction::node_scene::edit::transaction::{
        SceneEditTransaction, build_finite_scene_edit, resolve_scene_space_conversion,
    };
    use crate::canonical_scene::store::construction::node_scene::tests::{
        test_account, test_factory,
    };
    use crate::canonical_scene::store::construction::{
        SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit, final_progress,
    };
    use crate::space_conversion::TargetSpace;
    use baozi_operation::__retained_store_integration::authority::{
        FiniteStoreEntry, FiniteStoreExitCause, FiniteStoreFinalizeCause,
        FiniteStoreInvocationRoot, RetainedStoreWriterPlan, StoreOutputPolicy,
    };
    use baozi_operation::{
        OperationControl, RetainedStoreBatchLimits, RetainedStoreBlockTablePlan, StoreRuntimeError,
    };

    pub(super) fn open<'inv, 'account>(
        root: &'inv mut FiniteStoreInvocationRoot<
            SceneConstructionOwner,
            SceneConstructionPhase,
            SceneConstructionUnit,
        >,
        entry: &'inv mut FiniteStoreEntry<'account>,
    ) -> (
        FiniteStoreOutputAssembly<
            'inv,
            SceneConstructionOwner,
            SceneConstructionPhase,
            SceneConstructionUnit,
        >,
        StoreOutputPolicy,
    ) {
        open_with_control(root, entry, OperationControl::default())
    }

    pub(super) fn open_with_control<'inv, 'account>(
        root: &'inv mut FiniteStoreInvocationRoot<
            SceneConstructionOwner,
            SceneConstructionPhase,
            SceneConstructionUnit,
        >,
        entry: &'inv mut FiniteStoreEntry<'account>,
        control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
    ) -> (
        FiniteStoreOutputAssembly<
            'inv,
            SceneConstructionOwner,
            SceneConstructionPhase,
            SceneConstructionUnit,
        >,
        StoreOutputPolicy,
    ) {
        let (ledger, start, dimensions, phases) = finite_scene_edit_plans(false);
        let policy = finite_output_policy(dimensions, phases);
        let operation = root
            .bind_output(entry, control, ledger, start)
            .unwrap()
            .attach()
            .unwrap();
        let writer = RetainedStoreWriterPlan::new(
            policy.phase,
            policy.scratch_dimension,
            policy.retained_dimension,
            RetainedStoreBatchLimits::new(4, 4).unwrap(),
        );
        let evidence = RetainedStoreBlockTablePlan::new(writer, 3, 3).unwrap();
        (
            operation
                .try_output_assembly(policy, Some(evidence))
                .unwrap(),
            policy,
        )
    }

    #[test]
    fn actual_space_evidence_survives_source_and_scene_drop() {
        let factory = test_factory();
        let account = test_account(&factory, 1024);
        let source = try_build_single_trs_scene(&account, SceneGenerationId::reserve).unwrap();
        let input = crate::ValidatedScene::from_node_scene(source.scene);
        let input_generation = input.generation();
        let mut root = FiniteStoreInvocationRoot::new();
        let mut entry = FiniteStoreEntry::new(&account);
        let (mut assembly, policy) = open(&mut root, &mut entry);
        let resolved = resolve_scene_space_conversion(
            &input,
            TargetSpace::STANDARD,
            Some(TargetSpace::STANDARD),
        )
        .unwrap();
        let candidate = build_finite_scene_edit(
            SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
            &mut assembly,
            policy,
        )
        .unwrap();
        let FiniteSceneEditPublication::Success(prepared) =
            publish_finite_scene_edit(candidate, assembly, final_progress()).unwrap()
        else {
            panic!("space edit must publish")
        };
        let (scene, evidence, _facts) = prepared.into_parts();
        assert_ne!(scene.generation(), input_generation);
        let output_generation = scene.generation();
        drop(input);
        drop(source.report);
        drop(scene);
        let SceneEditEvidence::SpaceConversion(evidence) = evidence else {
            panic!("real spatial evidence")
        };
        assert_eq!(evidence.input_generation(), input_generation);
        assert_eq!(evidence.output_generation(), output_generation);
        assert_eq!(evidence.source(), TargetSpace::STANDARD);
        assert_eq!(evidence.target(), TargetSpace::STANDARD);
        let view = evidence._store.root();
        assert_eq!((view.rows(), view.fields()), (1, 24));
        assert_eq!(view.scalar::<u32>(0, 0), Some(2));
        assert!(account.snapshot().live_retained_bytes() > 0);
        drop(evidence);
        drop(root);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        assert!(!account.snapshot().poisoned());
    }

    #[test]
    fn candidate_cannot_publish_through_a_foreign_finite_assembly() {
        let factory = test_factory();
        let account = test_account(&factory, 1024);
        let source = try_build_single_trs_scene(&account, SceneGenerationId::reserve).unwrap();
        let input = crate::ValidatedScene::from_node_scene(source.scene);
        let retained = account.snapshot();
        let mut first_root = FiniteStoreInvocationRoot::new();
        let mut first_entry = FiniteStoreEntry::new(&account);
        let (mut first, policy) = open(&mut first_root, &mut first_entry);
        let resolved = resolve_scene_space_conversion(
            &input,
            TargetSpace::STANDARD,
            Some(TargetSpace::STANDARD),
        )
        .unwrap();
        let candidate = build_finite_scene_edit(
            SceneEditTransaction::space(resolved, SceneValidationLimits::default()),
            &mut first,
            policy,
        )
        .unwrap();
        let mut second_root = FiniteStoreInvocationRoot::new();
        let mut second_entry = FiniteStoreEntry::new(&account);
        let (second, _) = open(&mut second_root, &mut second_entry);
        let error =
            match publish_with_generation_source(candidate, second, final_progress(), || {
                panic!("foreign-origin rejection must precede generation reservation")
            }) {
                Ok(_) => panic!("a foreign assembly cannot publish the candidate"),
                Err(error) => error,
            };
        assert!(matches!(
            error.cause(),
            FiniteStoreExitCause::Finalize(FiniteStoreFinalizeCause::PublicationOpen(
                StoreRuntimeError::InvalidSourceSlot
            ))
        ));
        drop(error);
        drop(first.reject(0x5343_1201).unwrap().handoff());
        drop(first_root);
        drop(second_root);
        assert_eq!(
            account.snapshot().live_retained_bytes(),
            retained.live_retained_bytes()
        );
        assert_eq!(
            account.snapshot().live_retained_allocations(),
            retained.live_retained_allocations()
        );
        assert!(!account.snapshot().poisoned());
        drop(input);
        drop(source.report);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
    }
}

#[cfg(test)]
#[path = "finite/lifecycle_tests.rs"]
mod lifecycle_tests;
