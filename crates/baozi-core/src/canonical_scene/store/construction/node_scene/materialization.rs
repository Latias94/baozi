use std::convert::Infallible;
use std::fmt;

use baozi_operation::__retained_store_integration::authority::{
    StoreOutputExecution, StoreOutputStorageBuildError,
};
use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError};

use crate::SceneValidationLimits;
use crate::canonical_scene::store::production::{
    GeometryAuthoringFailure, SceneAuthoringBatch, ScopedAuthoringControl, geometry_metrics,
    remaining_limits_after, validate_scene_input_envelope,
};
use crate::canonical_scene::store::typed_storage::geometry::build::{
    GeometryConstruction, GeometryConstructionRejection,
};
use crate::canonical_scene::store::validation::{SceneRelationFailure, validate_scene_relations};

use super::super::SceneConstructionStartError;
#[cfg(test)]
use super::NodeSceneBuildFaults;
use super::geometry::retain_geometry;
use super::{NodeSceneConstructionRejection, SceneCandidate};
mod common;
pub use common::{
    SceneCommonFunctions, SceneCommonInput, SceneGeometryOutput, SceneHead, SceneHeadFunction,
    SceneTailFunction, finish_scene_tail,
};
mod validation;
#[cfg(test)]
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, DeformationAuthoringBatch,
    GeometryAuthoringBatch, NodeAuthoringBatch, ProfileAuthoringBatch, SpatialAuthoringBatch,
};
#[cfg(test)]
use crate::scene_space::SceneSpace;

#[cfg(test)]
fn test_node_profile(_node_count: usize) -> ProfileAuthoringBatch<'static> {
    ProfileAuthoringBatch::empty()
}

#[cfg(test)]
pub(super) fn test_scene_authoring_batch<'input>(
    input: NodeAuthoringBatch<'input>,
) -> SceneAuthoringBatch<'input, 'input, 'input> {
    let profile = test_node_profile(input.nodes().len());
    SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        input,
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::empty(),
        DeformationAuthoringBatch::empty(),
        AnimationAuthoringBatch::empty(),
        profile,
    )
}

const GEOMETRY_SOURCE_REJECTION_CODE: u32 = 0x5343_1110;

#[derive(Debug)]
enum SceneConstructionFailure<D, E>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    Core(NodeSceneConstructionRejection<StoreRuntimeError<D>>),
    Source(E),
}

/// Semantic, source or resource rejection of the concrete Scene construction.
#[derive(Debug)]
pub struct SceneConstructionRejection<D, E = Infallible>(SceneConstructionFailure<D, E>)
where
    D: fmt::Debug + Send + Sync + 'static;

impl<D, E> SceneConstructionRejection<D, E>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    /// Rejects actual tables that do not satisfy mandatory destination relations.
    pub fn construction_invariant() -> Self {
        NodeSceneConstructionRejection::CentralValidation.into()
    }

    pub const fn stable_code(&self) -> u32 {
        match &self.0 {
            SceneConstructionFailure::Core(cause) => cause.stable_code(),
            SceneConstructionFailure::Source(_) => GEOMETRY_SOURCE_REJECTION_CODE,
        }
    }

    pub const fn is_authoring_rejection(&self) -> bool {
        !matches!(
            self.0,
            SceneConstructionFailure::Core(
                NodeSceneConstructionRejection::Materialization(_)
                    | NodeSceneConstructionRejection::CentralValidation
                    | NodeSceneConstructionRejection::CentralValidationInterrupted(_)
            )
        )
    }

    /// Whether the actual table owners were built before this rejection was observed.
    pub const fn is_draft_built(&self) -> bool {
        matches!(
            self.0,
            SceneConstructionFailure::Core(
                NodeSceneConstructionRejection::CentralValidation
                    | NodeSceneConstructionRejection::CentralValidationInterrupted(_)
                    | NodeSceneConstructionRejection::AppearanceRelations(_)
                    | NodeSceneConstructionRejection::GeometryRelations(_)
                    | NodeSceneConstructionRejection::AnimationRelations(_)
                    | NodeSceneConstructionRejection::DeformationRelations(_)
                    | NodeSceneConstructionRejection::SpatialRelations(_)
                    | NodeSceneConstructionRejection::SceneRelations(_)
            )
        )
    }

    fn central_interrupted(cause: StoreRuntimeError<D>) -> Self {
        NodeSceneConstructionRejection::CentralValidationInterrupted(cause).into()
    }

    /// Returns producer-local semantic detail without allocating on the rejection path.
    pub fn scene_validation_error(&self) -> Option<crate::SceneValidationError> {
        match &self.0 {
            SceneConstructionFailure::Core(cause) => validation::scene_validation_error(cause),
            SceneConstructionFailure::Source(_) => None,
        }
    }

    /// Separates authoring-lane interruption from a producer semantic rejection.
    pub fn control_cause(&self) -> Option<&baozi_operation::ControlCause> {
        match self.runtime_error()? {
            StoreRuntimeError::Control(cause) => Some(cause),
            _ => None,
        }
    }

    /// Returns the original runtime failure from authoring, materialization or central validation.
    pub fn runtime_error(&self) -> Option<&StoreRuntimeError<D>> {
        use crate::canonical_scene::store::production::{
            AnimationAuthoringFailure, AppearanceAuthoringFailure, DeformationAuthoringFailure,
            GeometryAuthoringFailure, NodeAuthoringFailure, ProfileAuthoringFailure,
            SpatialAuthoringFailure,
        };

        let SceneConstructionFailure::Core(cause) = &self.0 else {
            return None;
        };
        match cause {
            NodeSceneConstructionRejection::SpatialAuthoring(SpatialAuthoringFailure::Control(
                cause,
            ))
            | NodeSceneConstructionRejection::NodeAuthoring(NodeAuthoringFailure::Control(cause))
            | NodeSceneConstructionRejection::AppearanceAuthoring(
                AppearanceAuthoringFailure::Control(cause),
            )
            | NodeSceneConstructionRejection::GeometryAuthoring(
                GeometryAuthoringFailure::Control(cause),
            )
            | NodeSceneConstructionRejection::DeformationAuthoring(
                DeformationAuthoringFailure::Control(cause),
            )
            | NodeSceneConstructionRejection::AnimationAuthoring(
                AnimationAuthoringFailure::Control(cause),
            )
            | NodeSceneConstructionRejection::ProfileAuthoring(ProfileAuthoringFailure::Control(
                cause,
            ))
            | NodeSceneConstructionRejection::Materialization(cause)
            | NodeSceneConstructionRejection::CentralValidationInterrupted(cause) => Some(cause),
            _ => None,
        }
    }

    /// Preserves the source's original rejection value without requiring error formatting.
    pub fn source_error(&self) -> Option<E>
    where
        E: Copy,
    {
        match &self.0 {
            SceneConstructionFailure::Source(cause) => Some(*cause),
            SceneConstructionFailure::Core(_) => None,
        }
    }
}

impl<D> SceneConstructionRejection<D>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    fn with_source_error_type<E>(self) -> SceneConstructionRejection<D, E> {
        match self.0 {
            SceneConstructionFailure::Core(cause) => cause.into(),
            SceneConstructionFailure::Source(cause) => match cause {},
        }
    }

    #[cfg(test)]
    pub(super) fn into_inner(self) -> NodeSceneConstructionRejection<StoreRuntimeError<D>> {
        match self.0 {
            SceneConstructionFailure::Core(cause) => cause,
            SceneConstructionFailure::Source(cause) => match cause {},
        }
    }
}

impl<D, E> fmt::Display for SceneConstructionRejection<D, E>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            SceneConstructionFailure::Core(cause) => cause.fmt(formatter),
            SceneConstructionFailure::Source(_) => {
                formatter.write_str("geometry source rejected the Scene batch")
            }
        }
    }
}

impl<D, E: fmt::Debug> std::error::Error for SceneConstructionRejection<D, E>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.0 {
            SceneConstructionFailure::Core(cause) => Some(cause),
            SceneConstructionFailure::Source(_) => None,
        }
    }
}

impl<D, E> From<NodeSceneConstructionRejection<StoreRuntimeError<D>>>
    for SceneConstructionRejection<D, E>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    fn from(rejection: NodeSceneConstructionRejection<StoreRuntimeError<D>>) -> Self {
        Self(SceneConstructionFailure::Core(rejection))
    }
}

impl<D, E> From<StoreRuntimeError<D>> for SceneConstructionRejection<D, E>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    fn from(cause: StoreRuntimeError<D>) -> Self {
        NodeSceneConstructionRejection::Materialization(cause).into()
    }
}
/// A single-use, authority-free description for a fresh Scene.
pub(in crate::canonical_scene::store) struct NodeSceneConstruction<
    'common,
    'geometry,
    'source,
    E = Infallible,
> {
    input: SceneAuthoringBatch<'common, 'geometry, 'source, E>,
    limits: SceneValidationLimits,
    #[cfg(test)]
    faults: NodeSceneBuildFaults,
}

impl<'common, 'geometry, 'source, E: Copy> NodeSceneConstruction<'common, 'geometry, 'source, E> {
    pub(in crate::canonical_scene::store) fn try_new(
        input: SceneAuthoringBatch<'common, 'geometry, 'source, E>,
        limits: SceneValidationLimits,
    ) -> Result<Self, SceneConstructionStartError> {
        validate_scene_input_envelope(&input, limits)?;
        Ok(Self {
            input,
            limits,
            #[cfg(test)]
            faults: NodeSceneBuildFaults::none(),
        })
    }

    #[cfg(test)]
    pub(super) fn with_faults(mut self, faults: NodeSceneBuildFaults) -> Self {
        self.faults = faults;
        self
    }

    pub(in crate::canonical_scene::store) fn materialize<O, PP, U, D>(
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
        D: Copy + fmt::Debug + Send + Sync + 'static,
    {
        execution.tighten_remaining_work(self.limits.max_work())?;
        let common_input = SceneCommonInput {
            spatial: self.input.spatial(),
            nodes: self.input.nodes(),
            appearance: self.input.appearance(),
            deformation: self.input.deformation(),
            animations: self.input.animations(),
            profile: self.input.profile(),
        };
        let primitives = self.input.geometry().primitives();
        let mesh_instances = self.input.geometry().mesh_instances();
        let animations = self.input.animations();
        let source_count = self.input.profile().source_identities().len();
        let geometry_input = self.input.into_geometry();
        let origin = execution.origin();
        let candidate = execution.with_output_storage(|storage| {
            let head = (common_functions.head)(storage, common_input, self.limits)
                .map_err(SceneConstructionRejection::with_source_error_type)?;
            let geometry = GeometryConstruction::measure_with_source_count(
                geometry_input,
                source_count,
                head.remaining,
                &mut ScopedAuthoringControl::new(storage.execution()),
            )
            .map_err(NodeSceneConstructionRejection::GeometryAuthoring)?;
            let geometry_facts = geometry_metrics(&geometry);
            let remaining = remaining_limits_after(geometry_facts, head.remaining)
                .map_err(NodeSceneConstructionRejection::Aggregate)?;
            let geometry = retain_geometry(storage, geometry, head.nodes.authored_node_count())
                .map_err(|cause| match cause {
                    StoreOutputStorageBuildError::Runtime(cause) => {
                        NodeSceneConstructionRejection::Materialization(cause).into()
                    }
                    StoreOutputStorageBuildError::Rejected(
                        GeometryConstructionRejection::Semantic(cause),
                    ) => NodeSceneConstructionRejection::GeometryAuthoring(
                        GeometryAuthoringFailure::Semantic(cause),
                    )
                    .into(),
                    StoreOutputStorageBuildError::Rejected(
                        GeometryConstructionRejection::Source(cause),
                    ) => SceneConstructionRejection(SceneConstructionFailure::Source(cause)),
                })?;
            (common_functions.tail)(
                storage,
                head,
                SceneGeometryOutput {
                    geometry,
                    remaining,
                },
            )
            .map_err(SceneConstructionRejection::with_source_error_type)
        })?;
        execution
            .report_progress(validation_phase, validation_unit, 0, None)
            .map_err(StoreRuntimeError::from)
            .map_err(SceneConstructionRejection::central_interrupted)?;
        #[cfg(test)]
        if self.faults.panic_relations {
            panic!("injected relation-validation panic");
        }
        validate_scene_relations(execution, &candidate.as_ref().tables, self.limits).map_err(
            |failure| map_relation_failure(failure, primitives, mesh_instances, animations),
        )?;
        Ok(SceneCandidate { candidate, origin })
    }
}

fn map_relation_failure<D, E>(
    failure: SceneRelationFailure<StoreRuntimeError<D>>,
    primitives: &[crate::canonical_scene::store::production::input::geometry::GeometryPrimitiveAuthoring<'_, E>],
    mesh_instances: &[crate::canonical_scene::store::production::input::geometry::GeometryMeshInstanceAuthoring],
    animations: crate::canonical_scene::store::production::AnimationAuthoringBatch<'_>,
) -> SceneConstructionRejection<D, E>
where
    D: fmt::Debug + Send + Sync + 'static,
{
    use crate::canonical_scene::store::production::{
        SceneAuthoringAggregateError, SceneAuthoringAggregateLimit,
    };
    match failure {
        SceneRelationFailure::Runtime(cause) => {
            SceneConstructionRejection::central_interrupted(cause)
        }
        SceneRelationFailure::Appearance(cause) => {
            NodeSceneConstructionRejection::AppearanceRelations(cause.into_authoring()).into()
        }
        SceneRelationFailure::Geometry(cause) => {
            match cause.into_authoring(primitives, mesh_instances) {
                Some(cause) => NodeSceneConstructionRejection::GeometryRelations(cause).into(),
                None => SceneConstructionRejection::construction_invariant(),
            }
        }
        SceneRelationFailure::Deformation(cause) => match cause.into_authoring() {
            Some(cause) => NodeSceneConstructionRejection::DeformationRelations(cause).into(),
            None => SceneConstructionRejection::construction_invariant(),
        },
        SceneRelationFailure::Animation(cause) => match cause.into_authoring(animations) {
            Some(cause) => NodeSceneConstructionRejection::AnimationRelations(cause).into(),
            None => SceneConstructionRejection::construction_invariant(),
        },
        SceneRelationFailure::Spatial(cause) => {
            NodeSceneConstructionRejection::SpatialRelations(cause.into_authoring()).into()
        }
        SceneRelationFailure::Scratch { actual, maximum } => {
            NodeSceneConstructionRejection::SceneRelations(
                SceneAuthoringAggregateError::LimitExceeded {
                    limit: SceneAuthoringAggregateLimit::ScratchBytes,
                    actual,
                    maximum,
                },
            )
            .into()
        }
        SceneRelationFailure::Invariant => SceneConstructionRejection::construction_invariant(),
    }
}
