#![allow(
    clippy::result_large_err,
    reason = "publication errors retain the original bounded fallback owner without allocating"
)]

//! Final handoff of a concrete centrally validated Scene.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use baozi_operation::__retained_store_integration::authority::{
    PreparedStoreFallback, StoreOutputAssembly, StoreOutputOrigin,
};
use baozi_operation::{
    FinalProgress, OperationOwner, ProgressPhase, ProgressUnit, StoreLedgerEvidence,
    StorePrepareError, StoreRuntimeError,
};

use crate::canonical_scene::store::api::scene::ValidatedScene;
use crate::identity::{ReservedSceneGeneration, SceneGenerationError, SceneGenerationId};

use super::{NODE_SCENE_BUILD_INVARIANT_CODE, NodeSceneCandidate, SceneStorage};

use super::super::GENERATION_EXHAUSTED_CODE;

/// The actual immutable table owners paired with their central validation result.
/// This value has no public constructor, proof replacement, or independent table extraction.
#[must_use = "the validated candidate must be accepted by its import session or dropped"]
pub struct SceneCandidate {
    pub(in crate::canonical_scene::store) candidate: NodeSceneCandidate,
    pub(in crate::canonical_scene::store) origin: StoreOutputOrigin,
}

impl SceneCandidate {
    /// Observes final control before reserving a generation and committing the actual output.
    pub fn publish<O, PP, U>(
        self,
        assembly: StoreOutputAssembly<'_, O, PP, U>,
        progress: FinalProgress<PP, U>,
    ) -> Result<ScenePublishedSuccess, ScenePublicationError>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
    {
        self.publish_with_generation_source(assembly, progress, SceneGenerationId::reserve)
    }

    pub(super) fn publish_with_generation_source<O, PP, U>(
        self,
        assembly: StoreOutputAssembly<'_, O, PP, U>,
        progress: FinalProgress<PP, U>,
        reserve: impl FnOnce() -> Result<ReservedSceneGeneration, SceneGenerationError>,
    ) -> Result<ScenePublishedSuccess, ScenePublicationError>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
    {
        let Self { candidate, origin } = self;
        let permit = match assembly.issue_finalization(origin, None, progress) {
            Ok(permit) => permit,
            Err(rejection) => {
                let cause = rejection.cause().clone();
                drop(candidate);
                let fallback = rejection.reject(NODE_SCENE_BUILD_INVARIANT_CODE)?;
                return Err(ScenePublicationError::Rejected {
                    cause,
                    code: NODE_SCENE_BUILD_INVARIANT_CODE,
                    fallback,
                });
            }
        };
        let generation = match catch_unwind(AssertUnwindSafe(reserve)) {
            Ok(Ok(generation)) => generation,
            Ok(Err(SceneGenerationError::Exhausted)) => {
                drop(candidate);
                let fallback = permit.reject(GENERATION_EXHAUSTED_CODE)?;
                return Err(ScenePublicationError::Rejected {
                    cause: StoreRuntimeError::SuccessOutcomeRejected,
                    code: GENERATION_EXHAUSTED_CODE,
                    fallback,
                });
            }
            Err(payload) => {
                drop(candidate);
                let _ = permit.contain();
                resume_unwind(payload);
            }
        };
        let publication = match permit.commit() {
            Ok(publication) => publication,
            Err(cause) => {
                drop(candidate);
                return Err(ScenePublicationError::Prepare(cause));
            }
        };
        let scene = candidate.into_scene(generation.into_id(), publication.lineage);
        Ok(ScenePublishedSuccess {
            scene,
            ledger_evidence: publication.ledger_evidence,
        })
    }
}

/// An accepted Scene and the terminal ledger from its sole numerical operation.
#[must_use = "the published Scene and its terminal evidence must be transferred together"]
pub struct ScenePublishedSuccess {
    scene: SceneStorage,
    ledger_evidence: StoreLedgerEvidence,
}

impl ScenePublishedSuccess {
    pub fn into_parts(self) -> (ValidatedScene, StoreLedgerEvidence) {
        (
            ValidatedScene::from_node_scene(self.scene),
            self.ledger_evidence,
        )
    }

    #[cfg(test)]
    pub(super) fn into_node_scene_parts(self) -> (SceneStorage, StoreLedgerEvidence) {
        (self.scene, self.ledger_evidence)
    }
}

/// Publication failure retains the original bounded failure authority.
#[allow(
    clippy::large_enum_variant,
    reason = "the original linear fallback remains inline through the terminal handoff"
)]
pub enum ScenePublicationError {
    Rejected {
        cause: StoreRuntimeError,
        code: u32,
        fallback: PreparedStoreFallback,
    },
    Prepare(StorePrepareError),
}

impl From<StorePrepareError> for ScenePublicationError {
    fn from(cause: StorePrepareError) -> Self {
        Self::Prepare(cause)
    }
}

impl fmt::Debug for ScenePublicationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected { cause, code, .. } => f
                .debug_struct("Rejected")
                .field("cause", cause)
                .field("code", code)
                .finish_non_exhaustive(),
            Self::Prepare(cause) => f.debug_tuple("Prepare").field(cause).finish(),
        }
    }
}

impl fmt::Display for ScenePublicationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected { cause, .. } => cause.fmt(f),
            Self::Prepare(cause) => cause.fmt(f),
        }
    }
}

impl std::error::Error for ScenePublicationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Rejected { cause, .. } => Some(cause),
            Self::Prepare(cause) => Some(cause),
        }
    }
}
