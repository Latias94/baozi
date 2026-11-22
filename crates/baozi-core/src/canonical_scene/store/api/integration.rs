//! Hidden cross-crate boundary for concrete Scene construction and edits.
//!
//! An import candidate owns its checked tables. The public format API cannot obtain it or
//! replace those tables. Import retains it until the parser and its storage
//! have completed, then core observes final control, reserves a generation, and commits once.
//! An edit transaction exclusively borrows the actual Scene, stages its changed domains and
//! commits those owners only after the original operation completes successfully.
//!
//! ```compile_fail,E0599
//! use baozi_core::__scene_integration::integration::SceneCandidate;
//! fn duplicate(candidate: SceneCandidate) { let _ = candidate.clone(); }
//! ```
//!
//! ```compile_fail,E0616
//! use baozi_core::__scene_integration::integration::SceneCandidate;
//! fn replace_tables(candidate: SceneCandidate) { let _ = candidate.candidate; }
//! ```

pub use super::super::construction::node_scene::edit::SceneEditCompileError;
pub use super::super::construction::node_scene::edit::transaction::{
    GeometryFieldEffects, SceneEditDirectCompletion, SceneEditGenerationRejection,
    SceneEditLimitUnit, SceneEditRejection, SceneEditTarget, SceneEditTransaction,
    SceneGeometryPlanStorage, SceneGeometryReplacement, SceneGeometrySelectionEvidence,
    SceneGeometryTopologyEvidence, SceneSpaceConversionEvidence, SceneSpaceConversionIssue,
    SceneSpaceEditCandidate, SceneTriangleOriginBuffers, SceneTriangleOrigins,
};
pub use super::super::construction::node_scene::{
    SceneBuiltTables, SceneCandidate, SceneCommonFunctions, SceneCommonInput, SceneConstruction,
    SceneConstructionRejection, SceneDirectCompletion, SceneGeometryOutput, SceneHead,
    SceneHeadFunction, SceneTailFunction, finish_scene_tail,
};
pub use super::super::typed_storage::edit::{
    SceneGeneratedVectorBuffer, VectorValues as SceneVectorValues,
};
