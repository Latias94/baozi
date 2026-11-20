#![forbid(unsafe_code)]

//! Controlled operations that atomically commit changed validated Scene domains.

#[cfg(test)]
extern crate self as baozi_postprocess;

mod error;
mod normals;
mod operation;
use baozi_core::__scene_integration::geometry_precision as precision;
mod prepare;
pub use prepare::{
    GeometryFieldEffects, GeometryPreparationReport, NormalOrientation, PostProcessBudgets,
    TangentPolicy, TriangleLowering, TrianglePreparationOptions, prepare_scene_triangles,
    prepare_triangles,
};
mod remap;
mod report;
mod scene_edit;
mod space;
mod tangents;
mod triangulate;
mod triangulation;
mod vertices;

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod test_fixtures;

pub use baozi_core::{SceneEditLimitUnit, SceneGenerationId};
pub use baozi_operation::{
    CancellationOrigin, ControlCause, CounterClass, LedgerCause, StorePreparationFailureClass,
    StoreRuntimeError,
};
pub use precision::GeometryNumericIssue;

pub use error::{PostProcessCause, PostProcessRunError, SceneEditCompileError};
pub use operation::{
    PostProcessCancellationToken, PostProcessControl, PostProcessDimension,
    PostProcessInvocationCause, PostProcessInvocationFailure, PostProcessResourceEvidence,
};
pub use remap::{
    PrimitiveCorner, PrimitiveFace, PrimitiveVertex, TriangulationRemap, TriangulationRemapError,
};
pub use report::{
    PostProcessOperation, PostProcessOutcome, PostProcessReport, PostProcessRunDisposition,
};
pub use triangulate::triangulate_primitive;
pub use triangulation::PolygonError as TriangulationIssue;

pub use baozi_core::LengthRounding;
pub use normals::{ExistingNormals, NormalIssue, NormalMode, NormalOptions, generate_normals};
pub use space::{
    SpaceConversionIssue, SpaceConversionOptions, SpaceConversionReport, convert_scene_space,
};
pub use tangents::{
    ExistingTangents, TangentIssue, TangentNormalSelection, TangentOptions, generate_tangents,
};
pub use vertices::{
    ListAttribute, ListVertex, ListVertices, VertexAttribute, VertexLayoutError, list_vertices,
    triangle_vertices,
};
