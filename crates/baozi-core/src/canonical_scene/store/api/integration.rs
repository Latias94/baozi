//! Hidden cross-crate boundary for concrete Scene construction and edits.
//!
//! A candidate owns its validated tables. The public format API cannot obtain it, detach its
//! proof, or replace any of those tables. Import retains it until the parser and its storage
//! have completed, then core observes final control, reserves a generation, and commits once.
//!
//! ```compile_fail,E0599
//! use baozi_core::__scene_integration::integration::SceneCandidate;
//! fn duplicate(candidate: SceneCandidate) { let _ = candidate.clone(); }
//! ```
//!
//! ```compile_fail,E0616
//! use baozi_core::__scene_integration::integration::SceneCandidate;
//! fn substitute_proof(candidate: SceneCandidate) { let _ = candidate.candidate; }
//! ```

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputExecution, StoreOutputLineage,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit};

pub use super::super::construction::node_scene::edit::SceneEditCompileError;
pub use super::super::construction::node_scene::edit::transaction::{
    ResolvedSceneSpaceConversion, SceneEditCandidate, SceneEditDirectCompletion, SceneEditEvidence,
    SceneEditGenerationRejection, SceneEditLimitUnit, SceneEditRejection, SceneEditTarget,
    SceneEditTransaction, SceneGeometryPlanScratch, SceneGeometryPlanStorage,
    SceneGeometryReplacement, SceneGeometrySelectionEvidence, SceneGeometryTargetEvidence,
    SceneSpaceConversionEvidence, SceneSpaceConversionIssue, SceneTriangleOrigins,
    build_direct_scene_edit, resolve_scene_space_conversion,
};
pub use super::super::construction::node_scene::{
    SceneCandidate, SceneCommonFunctions, SceneCommonInput, SceneConstructionRejection,
    SceneDirectCompletion, SceneGeometryOutput, SceneHead, SceneHeadFunction, SceneTailFunction,
    SceneTailRejection, finish_scene_tail,
};
pub use super::super::typed_storage::edit::VectorValues as SceneVectorValues;
pub use super::construction::{SceneConstruction, SceneConstructionStartError};

/// Borrows the account and exact publication receipt for the Scene's derived operation.
pub fn scene_output_lineage(scene: &super::scene::ValidatedScene) -> &StoreOutputLineage {
    scene.as_node_scene().lineage()
}

impl<E: Copy> SceneConstruction<'_, E> {
    /// Builds and centrally validates the actual tables through the original operation controls.
    #[allow(
        clippy::result_large_err,
        reason = "the concrete semantic and runtime rejection remains inline without allocating"
    )]
    pub fn materialize<O, PP, U, D>(
        self,
        execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
        common_functions: SceneCommonFunctions<O, PP, U, D>,
        validation_phase: PP,
        validation_unit: U,
    ) -> Result<SceneCandidate, SceneConstructionRejection<D, E>>
    where
        O: OperationOwner,
        PP: ProgressPhase,
        U: ProgressUnit,
        D: Copy + Debug + Send + Sync + 'static,
    {
        self.into_node_scene_construction().materialize(
            execution,
            common_functions,
            validation_phase,
            validation_unit,
        )
    }
}
