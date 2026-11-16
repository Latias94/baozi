#![allow(
    clippy::result_large_err,
    reason = "direct completion returns its original bounded terminal error without allocating"
)]

//! Final handoff of a concrete Scene closed by its construction and actual relations.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, StoreBuiltOutput, StoreOutputOrigin,
};
use baozi_operation::{
    ControlCause, FinalProgress, OperationOwner, ProgressPhase, ProgressUnit, StoreCompletionError,
    StoreResourceUsage, StoreTerminalCause,
};

use crate::canonical_scene::store::api::scene::ValidatedScene;
use crate::identity::{ReservedSceneGeneration, SceneGenerationError, SceneGenerationId};

use super::SceneBuiltTables;

use super::super::GENERATION_EXHAUSTED_CODE;

/// The actual immutable table owners accepted by their closed construction and relations.
/// This value has no public constructor, proof replacement, or independent table extraction.
#[must_use = "the validated candidate must be accepted by its import session or dropped"]
pub struct SceneCandidate {
    pub(in crate::canonical_scene::store) candidate: StoreBuiltOutput<SceneBuiltTables>,
    pub(in crate::canonical_scene::store) origin: StoreOutputOrigin,
}

impl SceneCandidate {
    /// Consumes the original direct operation and completes its one Scene or terminal rejection.
    pub fn complete_direct<O, PP, U, D>(
        self,
        operation: DirectStoreOperation<O, PP, U, D>,
        progress: FinalProgress<PP, U>,
    ) -> Result<SceneDirectCompletion, StoreCompletionError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        self.complete_direct_with_generation_source(operation, progress, SceneGenerationId::reserve)
    }

    pub(super) fn complete_direct_with_generation_source<O, PP, U, D>(
        self,
        operation: DirectStoreOperation<O, PP, U, D>,
        progress: FinalProgress<PP, U>,
        reserve: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    ) -> Result<SceneDirectCompletion, StoreCompletionError<D>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        let Self { candidate, origin } = self;
        let finished =
            operation.finish_output(Some((origin, candidate)), None, progress, || {
                reserve().map_err(|_| GENERATION_EXHAUSTED_CODE)
            })?;
        let scene = finished.output.map(|(candidate, generation)| {
            ValidatedScene::from_node_scene(candidate.into_inner().into_scene(generation.into_id()))
        });
        Ok(SceneDirectCompletion {
            scene,
            resources: finished.resources,
            terminal_cause: finished.terminal_cause,
            control_cause: finished.control_cause,
        })
    }
}

/// The direct session's optional Scene and its original terminal facts, without a fallback owner.
#[must_use = "the completed Scene and its terminal evidence must be transferred together"]
pub struct SceneDirectCompletion {
    pub scene: Option<ValidatedScene>,
    pub resources: StoreResourceUsage,
    pub terminal_cause: StoreTerminalCause,
    pub control_cause: Option<ControlCause>,
}
