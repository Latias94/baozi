//! Retention of the three actual profile owners through the original operation execution.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreReservation, StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use crate::canonical_scene::store::profile_provenance::issue_profile_segment_nonce;
use crate::canonical_scene::store::typed_storage::build::allocate;
use crate::canonical_scene::store::typed_storage::profile::build::ProfileStorageBuildError;
use crate::canonical_scene::store::typed_storage::profile::construction::{
    MetadataOwnerBucket, ProfileConstruction,
};
use crate::canonical_scene::store::typed_storage::profile::{
    LineageCounts, ProfileAuthoringFailure, ProfileAuthoringSemanticError, ProfileStorage,
    StoredProfileSegment,
};

use super::geometry::map_build;
use super::{NodeSceneConstructionRejection, SceneConstructionRejection};

pub(in crate::canonical_scene::store) fn retain_profile<O, PP, U, P, D>(
    execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
    construction: ProfileConstruction<'_, '_>,
) -> Result<ProfileStorage, SceneConstructionRejection<P, D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    let nonce = issue_profile_segment_nonce()
        .map_err(|_| StoreRuntimeError::<P, D>::MembershipExhausted)?;
    let lineage_plan = construction.lineage_plan();
    let metadata_plan = construction.metadata_plan();
    let state_plan = construction.state_plan();
    let plan_error = StoreRuntimeError::<P, D>::Plan;
    let mut maximum_depth = 0;
    let lineage = execution
        .try_retain_storage(
            lineage_plan.capacities(),
            lineage_plan.work().map_err(plan_error)?,
            lineage_plan.text_bytes() as u64,
            |control| {
                let (lineage, depth, bytes, allocations) = lineage_plan
                    .build(&construction, nonce, control)
                    .map_err(map_profile_build)?;
                maximum_depth = depth;
                Ok((lineage, bytes, allocations))
            },
        )
        .map_err(map_rejection)?;

    // The actual arrays precede their accounting owner in this scope and in the aggregate.
    let mut scratch = NormalizationScratch::allocate(execution, &construction)
        .map_err(NodeSceneConstructionRejection::Materialization)?;
    let metadata = execution
        .try_retain_storage(
            metadata_plan.capacities(),
            metadata_plan.work().map_err(plan_error)?,
            metadata_plan.text_bytes() as u64,
            |control| {
                metadata_plan
                    .build(&construction, &mut scratch.buckets, control)
                    .map_err(map_profile_build)
            },
        )
        .map_err(map_rejection)?;
    let state = execution
        .try_retain_storage_prepared(
            state_plan.capacities(),
            construction.state_work().map_err(plan_error)?,
            0,
            |_| {
                let mut segments = state_plan.allocate_segments().map_err(map_build)?;
                segments.push(StoredProfileSegment {
                    lineage,
                    prefixes: LineageCounts::default(),
                });
                Ok(segments)
            },
            |segments, control| {
                state_plan
                    .build_fresh(
                        segments,
                        &construction,
                        metadata.as_ref(),
                        &mut scratch.buckets,
                        maximum_depth,
                        control,
                    )
                    .map_err(map_profile_build)
            },
        )
        .map_err(map_rejection)?;
    drop(scratch);
    Ok(ProfileStorage { state, metadata })
}

struct NormalizationScratch<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord,
    D: Copy + Ord,
{
    buckets: Vec<MetadataOwnerBucket>,
    reservation: Option<RetainedStoreReservation<O, P, D>>,
}

impl<O, P, D> NormalizationScratch<O, P, D>
where
    O: OperationOwner,
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    fn allocate<PP: ProgressPhase, U: ProgressUnit>(
        execution: &mut StoreOutputExecution<'_, O, PP, U, P, D>,
        construction: &ProfileConstruction<'_, '_>,
    ) -> Result<Self, StoreRuntimeError<P, D>> {
        let plan = construction.bucket_plan();
        if plan.desired_capacity() == 0 {
            return Ok(Self {
                buckets: Vec::new(),
                reservation: None,
            });
        }
        let envelope = plan
            .envelope_delta_bytes()
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let reservation = execution.reserve(envelope, 1)?;
        let mut scratch = Self {
            buckets: Vec::new(),
            reservation: Some(reservation),
        };
        let reservation = scratch
            .reservation
            .as_mut()
            .ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
        execution.validate_live_owner(reservation)?;
        scratch.buckets = allocate(plan).map_err(map_build)?;
        let actual = plan
            .finish(0, scratch.buckets.capacity())
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        execution.resize(reservation, actual)?;
        while scratch.buckets.len() < plan.desired_capacity() {
            execution.run_unit(|| scratch.buckets.push(MetadataOwnerBucket::default()))?;
        }
        Ok(scratch)
    }
}

impl<O: OperationOwner, P: Copy + Ord, D: Copy + Ord> Drop for NormalizationScratch<O, P, D> {
    fn drop(&mut self) {
        if let Some(reservation) = self.reservation.take() {
            reservation.release_storage(std::mem::take(&mut self.buckets));
        }
    }
}

fn map_profile_build<P, D>(
    error: ProfileStorageBuildError<StoreRuntimeError<P, D>>,
) -> StoreOutputStorageBuildError<ProfileAuthoringSemanticError, P, D> {
    match error {
        ProfileStorageBuildError::Storage(error) => {
            StoreOutputStorageBuildError::Runtime(map_build(error))
        }
        ProfileStorageBuildError::Semantic(error) => StoreOutputStorageBuildError::Rejected(error),
    }
}

fn map_rejection<P, D>(
    error: StoreOutputStorageBuildError<ProfileAuthoringSemanticError, P, D>,
) -> NodeSceneConstructionRejection<StoreRuntimeError<P, D>>
where
    P: Copy + Ord + Debug + Send + Sync + 'static,
    D: Copy + Ord + Debug + Send + Sync + 'static,
{
    match error {
        StoreOutputStorageBuildError::Runtime(error) => {
            NodeSceneConstructionRejection::Materialization(error)
        }
        StoreOutputStorageBuildError::Rejected(error) => {
            NodeSceneConstructionRejection::ProfileAuthoring(ProfileAuthoringFailure::Semantic(
                error,
            ))
        }
    }
}
