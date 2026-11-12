#![allow(
    clippy::result_large_err,
    reason = "direct construction errors preserve their original bounded causes without allocating"
)]

use thiserror::Error;

use super::production::SceneInputEnvelopeError;

pub(super) mod node_scene;

pub(super) const GENERATION_EXHAUSTED_CODE: u32 = 0x5343_0003;

#[cfg(test)]
use baozi_operation::{FinalProgress, OperationOwner, ProgressPhase, ProgressUnit};

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::canonical_scene::store) enum SceneConstructionPhase {
    Validation,
    Publication,
}

#[cfg(test)]
impl ProgressPhase for SceneConstructionPhase {
    fn order(self) -> u32 {
        self as u32
    }

    fn stable_id(self) -> &'static str {
        match self {
            Self::Validation => "canonical-scene-validation",
            Self::Publication => "canonical-scene-publication",
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::canonical_scene::store) enum SceneConstructionUnit {
    WorkUnits,
    Scene,
}

#[cfg(test)]
impl ProgressUnit for SceneConstructionUnit {
    fn stable_id(self) -> &'static str {
        match self {
            Self::WorkUnits => "work_units",
            Self::Scene => "scene",
        }
    }
}

#[cfg(test)]
pub(in crate::canonical_scene::store) struct SceneConstructionOwner;

#[cfg(test)]
impl OperationOwner for SceneConstructionOwner {}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::canonical_scene::store) enum TestPhase {
    Validation,
    Publication,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::canonical_scene::store) enum TestDimension {
    ScratchBytes,
    SceneOutput,
    Work,
    OutcomeEvidence,
    SharedHandles,
}

#[cfg(test)]
pub(in crate::canonical_scene::store) type SceneDirectOperation =
    baozi_operation::__retained_store_integration::authority::DirectStoreOperation<
        SceneConstructionOwner,
        SceneConstructionPhase,
        SceneConstructionUnit,
        TestPhase,
        TestDimension,
    >;

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SceneConstructionLimits {
    pub(crate) operation_live_bytes: u64,
    pub(crate) dimension_live_bytes: u64,
    pub(crate) attempted_work: u64,
    pub(crate) consumed_work: u64,
}

#[derive(Debug, Error)]
pub(crate) enum SceneConstructionStartError {
    #[error("canonical Scene input envelope could not be admitted before operation start")]
    InputEnvelope(#[from] SceneInputEnvelopeError),
    #[cfg(test)]
    #[error("canonical Scene ledger limits are invalid")]
    LedgerLimits(#[from] baozi_operation::LedgerLimitsError<TestDimension>),
    #[cfg(test)]
    #[error("the canonical Scene direct operation could not start")]
    Runtime(#[from] baozi_operation::StoreRuntimeError<TestDimension>),
}

#[cfg(test)]
#[derive(Debug, Error)]
pub(crate) enum SceneConstructionError {
    #[error("canonical Scene operation startup failed")]
    Start(#[from] SceneConstructionStartError),
    #[error("canonical Scene direct construction failed")]
    Store(#[from] baozi_operation::StoreRuntimeError<TestDimension>),
    #[error("canonical Scene terminal completion failed closed")]
    Prepare(#[from] baozi_operation::StorePrepareError),
}

#[cfg(test)]
const fn final_progress() -> FinalProgress<SceneConstructionPhase, SceneConstructionUnit> {
    FinalProgress::new(
        SceneConstructionPhase::Publication,
        SceneConstructionUnit::Scene,
        1,
    )
}
