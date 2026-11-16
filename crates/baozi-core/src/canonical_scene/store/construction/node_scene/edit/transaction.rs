//! Source-bound Scene edits using the original typed output execution and terminal owners.

mod evidence;
mod publication;
mod selected;
mod space;
#[cfg(test)]
mod tangents_tests;

pub use publication::*;
pub use selected::{
    SceneGeometryPlanScratch, SceneGeometryPlanStorage, SceneGeometryReplacement,
    SceneTriangleOrigins,
};
use space::ResolvedSceneSpaceConversion;
pub use space::SceneSpaceConversionIssue;

use std::fmt::Debug;

use super::SceneEditCompileError;
use super::plan::{BoundPendingNodeSceneEdit, NodeSceneEditPlanError};
use crate::SceneValidationLimits;
use crate::canonical_scene::store::api::scene::ValidatedScene;
use crate::canonical_scene::store::construction::node_scene::geometry::map_build;
use crate::canonical_scene::store::typed_storage::SceneTableChanges;
use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildControl;
use crate::canonical_scene::store::typed_storage::edit::VectorValues;
use crate::canonical_scene::store::typed_storage::edit::space::{
    SceneSpacePlan, SceneSpacePlanError,
};
use crate::canonical_scene::store::typed_storage::edit::space_animation::AnimationSpacePlanError;
use crate::canonical_scene::store::typed_storage::edit::space_appearance::AppearanceSpacePlanError;
use crate::canonical_scene::store::typed_storage::edit::space_deformation::{
    DeformationSpaceNumericLocation, DeformationSpacePlanError,
};
use crate::canonical_scene::store::typed_storage::edit::space_geometry::GeometrySpacePlanError;
use crate::canonical_scene::store::typed_storage::edit::space_nodes::NodeSpacePlanError;
use crate::canonical_scene::store::typed_storage::edit::space_spatial::SpatialSpacePlanError;
use crate::identity::{PrimitiveId, SceneGenerationId};
use crate::space_conversion::{SourceSpaceError, TargetSpace};
use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, StoreActionExecution, StoreBuiltOutput, StoreExecutionPolicy,
    StoreOutputExecution, StoreOutputOrigin, StoreOutputStorage,
};
use baozi_operation::{
    LedgerLimits, OperationControl, OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError,
    StoreWorkError,
};
use thiserror::Error;

#[derive(Clone, Copy)]
enum EditRequest<'a> {
    Selection {
        replacements: &'a [SceneGeometryReplacement<'a>],
    },
    ConvertSpace(ResolvedSceneSpaceConversion<'a>),
}

/// The real source domain addressed by a Scene edit; whole-scene edits have no primitive ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneEditTarget {
    Primitive(PrimitiveId),
    WholeScene(SceneGenerationId),
}

#[derive(Clone, Copy)]
#[allow(
    clippy::large_enum_variant,
    reason = "bounded source-bound plan headers stay inline without another allocation; one-MiB-stack tests cover direct operations"
)]
enum EditStoragePlan<'a> {
    Selection(
        crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan<'a>,
    ),
    ConvertSpace,
}

impl EditStoragePlan<'_> {
    fn facts(
        self,
        input: &super::super::SceneStorage,
        replacement: EditRequest<'_>,
        output: &SceneTableChanges,
    ) -> Option<evidence::SceneEditFacts> {
        match (self, replacement) {
            (Self::Selection(plan), EditRequest::Selection { .. }) => Some(
                evidence::SceneEditFacts::Selection(evidence::SelectionFacts {
                    reconstruction_work_items: plan.work(),
                    reconstructed_primitive_count: u32::try_from(
                        plan.reconstructed_primitive_count(),
                    )
                    .ok()?,
                    removed_metadata: u32::try_from(
                        input
                            .tables
                            .profile
                            .state
                            .metadata_entries
                            .len()
                            .checked_sub(
                                output
                                    .profile_state
                                    .as_ref()
                                    .map(|state| state.metadata_entries.len())
                                    .unwrap_or_else(|| {
                                        input.tables.profile.state.metadata_entries.len()
                                    }),
                            )?,
                    )
                    .ok()?,
                }),
            ),
            (Self::ConvertSpace, EditRequest::ConvertSpace(resolved)) => {
                Some(evidence::SceneEditFacts::space(resolved))
            }
            _ => None,
        }
    }
}

fn map_space<D>(error: SceneSpacePlanError<StoreRuntimeError<D>>) -> SceneEditRejection<D> {
    match error {
        SceneSpacePlanError::Nodes(error) => map_node_space(error),
        SceneSpacePlanError::Geometry(error) => map_geometry_space(error),
        SceneSpacePlanError::Deformation(error) => map_deformation_space(error),
        SceneSpacePlanError::Animation(error) => map_animation_space(error),
        SceneSpacePlanError::Spatial(error) => map_spatial_space(error),
        SceneSpacePlanError::Appearance(error) => map_appearance_space(error),
    }
}

fn map_appearance_space<D>(
    error: AppearanceSpacePlanError<StoreRuntimeError<D>>,
) -> SceneEditRejection<D> {
    match error {
        AppearanceSpacePlanError::Control(error) => error.into(),
        AppearanceSpacePlanError::NumericMaterial { material, source } => {
            SceneSpaceConversionIssue::NumericMaterial { material, source }.into()
        }
        AppearanceSpacePlanError::NumericDisplacement { binding, source } => {
            SceneSpaceConversionIssue::NumericDisplacement { binding, source }.into()
        }
        AppearanceSpacePlanError::Plan(error) => StoreRuntimeError::Plan(error).into(),
        AppearanceSpacePlanError::Invariant => SceneEditRejection::construction_invariant(),
    }
}

fn map_spatial_space<D>(
    error: SpatialSpacePlanError<StoreRuntimeError<D>>,
) -> SceneEditRejection<D> {
    match error {
        SpatialSpacePlanError::Control(error) => error.into(),
        SpatialSpacePlanError::NumericCamera { camera, source } => {
            SceneSpaceConversionIssue::NumericCamera { camera, source }.into()
        }
        SpatialSpacePlanError::CameraProjection { camera, source } => {
            SceneSpaceConversionIssue::CameraProjection { camera, source }.into()
        }
        SpatialSpacePlanError::NumericLight { light, source } => {
            SceneSpaceConversionIssue::NumericLight { light, source }.into()
        }
        SpatialSpacePlanError::Plan(error) => StoreRuntimeError::Plan(error).into(),
        SpatialSpacePlanError::Invariant => SceneEditRejection::construction_invariant(),
    }
}

fn map_node_space<D>(error: NodeSpacePlanError<StoreRuntimeError<D>>) -> SceneEditRejection<D> {
    match error {
        NodeSpacePlanError::Control(error) => error.into(),
        NodeSpacePlanError::Numeric { node, source } => {
            SceneSpaceConversionIssue::NumericNode { node, source }.into()
        }
        NodeSpacePlanError::Plan(error) => StoreRuntimeError::Plan(error).into(),
        NodeSpacePlanError::Invariant => SceneEditRejection::construction_invariant(),
    }
}

fn map_geometry_space<D>(
    error: GeometrySpacePlanError<StoreRuntimeError<D>>,
) -> SceneEditRejection<D> {
    match error {
        GeometrySpacePlanError::Control(error) => error.into(),
        GeometrySpacePlanError::Numeric { attribute, source } => {
            SceneSpaceConversionIssue::NumericGeometry { attribute, source }.into()
        }
        GeometrySpacePlanError::UnsupportedTopology {
            primitive,
            topology,
        } => SceneSpaceConversionIssue::UnsupportedTopology {
            primitive,
            topology,
        }
        .into(),
        GeometrySpacePlanError::CustomAttribute { attribute } => {
            SceneSpaceConversionIssue::CustomAttribute { attribute }.into()
        }
        GeometrySpacePlanError::Plan(error) => StoreRuntimeError::Plan(error).into(),
        GeometrySpacePlanError::Invariant => SceneEditRejection::construction_invariant(),
    }
}

fn map_deformation_space<D>(
    error: DeformationSpacePlanError<StoreRuntimeError<D>>,
) -> SceneEditRejection<D> {
    match error {
        DeformationSpacePlanError::Control(error) => error.into(),
        DeformationSpacePlanError::Numeric { location, source } => match location {
            DeformationSpaceNumericLocation::SkinCorrection { skin } => {
                SceneSpaceConversionIssue::NumericSkinCorrection { skin, source }
            }
            DeformationSpaceNumericLocation::InverseBind { matrix } => {
                SceneSpaceConversionIssue::NumericInverseBind { matrix, source }
            }
            DeformationSpaceNumericLocation::MorphDelta { delta, tuple } => {
                SceneSpaceConversionIssue::NumericMorphDelta {
                    delta,
                    tuple,
                    source,
                }
            }
        }
        .into(),
        DeformationSpacePlanError::Plan(error) => StoreRuntimeError::Plan(error).into(),
        DeformationSpacePlanError::Invariant => SceneEditRejection::construction_invariant(),
    }
}

fn map_animation_space<D>(
    error: AnimationSpacePlanError<StoreRuntimeError<D>>,
) -> SceneEditRejection<D> {
    match error {
        AnimationSpacePlanError::Control(error) => error.into(),
        AnimationSpacePlanError::Numeric {
            channel,
            part,
            key,
            source,
        } => SceneSpaceConversionIssue::NumericAnimation {
            channel,
            part,
            key,
            source,
        }
        .into(),
        AnimationSpacePlanError::Plan(error) => StoreRuntimeError::Plan(error).into(),
        AnimationSpacePlanError::Invariant => SceneEditRejection::construction_invariant(),
    }
}

/// Unit shared by the observed value and maximum in a Scene-edit limit rejection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneEditLimitUnit {
    /// Retained or temporary byte capacity.
    Bytes,
    /// Bounded semantic work actions.
    WorkActions,
}

impl std::fmt::Display for SceneEditLimitUnit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Bytes => "bytes",
            Self::WorkActions => "work actions",
        })
    }
}

#[derive(Debug, Error)]
pub enum SceneEditRejection<D> {
    #[error("source space facts cannot resolve the requested conversion")]
    SourceSpace(#[from] SourceSpaceError),
    #[error("normal replacement requires explicit replacement or removal of the dependent tangent")]
    TangentDependency,
    #[error("the generated field would narrow its {semantic:?} precision dependency")]
    PrecisionLoss {
        semantic: crate::attribute::AttributeSemanticKind,
    },
    #[error("the geometry edit invalidates authored {semantic:?} morph deltas")]
    MorphDependency {
        semantic: crate::deform::MorphDeltaSemantic,
    },
    #[error("space conversion is unsupported: {0}")]
    Space(#[from] SceneSpaceConversionIssue),
    #[error("the Scene-edit target or origin relation is invalid")]
    Compile(#[from] SceneEditCompileError),
    #[error("Scene-edit planning or storage admission failed")]
    Runtime(#[from] StoreRuntimeError<D>),
    #[error("Scene-edit {resource} value {actual} exceeds limit {maximum} ({unit})")]
    Limit {
        resource: &'static str,
        unit: SceneEditLimitUnit,
        actual: u64,
        maximum: u64,
    },
}

/// Owns the exact mutable Scene and its original invocation until completion.
#[must_use = "the source-owned edit must be completed or deliberately dropped"]
pub struct SceneEditTransaction<'scene, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    input: &'scene mut ValidatedScene,
    operation: DirectStoreOperation<O, PP, U, D>,
}

struct StagedSceneEdit<E> {
    changes: StoreBuiltOutput<SceneTableChanges>,
    origin: StoreOutputOrigin,
    evidence: E,
}

/// Changed geometry owners and their independent, admitted selection evidence.
#[must_use = "a validated geometry edit must be completed or dropped"]
pub struct SceneGeometryEditCandidate(StagedSceneEdit<evidence::SelectionEvidenceDraft>);

/// Changed spatial owners and the facts of their exact source-bound conversion.
#[must_use = "a validated space edit must be completed or dropped"]
pub struct SceneSpaceEditCandidate(StagedSceneEdit<evidence::SpaceConversionEvidenceDraft>);

struct BuiltSceneEdit<'a> {
    changes: StoreBuiltOutput<SceneTableChanges>,
    origin: StoreOutputOrigin,
    facts: evidence::SceneEditFacts,
    storage: EditStoragePlan<'a>,
    source_generation: SceneGenerationId,
}

impl<'scene, O, PP, U, D> SceneEditTransaction<'scene, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    /// Starts one invocation with exclusive access to this exact Scene.
    pub fn try_new(
        input: &'scene mut ValidatedScene,
        control: OperationControl<PP, U>,
        limits: LedgerLimits<D>,
        policy: StoreExecutionPolicy,
    ) -> Result<Self, StoreRuntimeError<D>> {
        let operation = DirectStoreOperation::try_new(control, limits, policy)?;
        Ok(Self { input, operation })
    }

    /// Lends the stored source and a short execution region on the original operation.
    pub fn with_action_execution<R, E>(
        &mut self,
        body: impl for<'source, 'op> FnOnce(
            &'source ValidatedScene,
            &mut StoreActionExecution<'op, O, PP, U, D>,
        ) -> Result<R, E>,
    ) -> Result<R, E>
    where
        E: From<StoreRuntimeError<D>>,
    {
        let input = &*self.input;
        self.operation
            .with_action_execution(|execution| body(input, execution))
    }

    /// Builds owned tables and evidence from a short borrow of the prepared selection.
    pub fn build_geometry<'build>(
        &'build mut self,
        replacements: &'build [SceneGeometryReplacement<'build>],
        scratch: SceneGeometryPlanScratch<'build>,
        limits: SceneValidationLimits,
        evidence_dimension: usize,
    ) -> Result<SceneGeometryEditCandidate, SceneEditRejection<D>>
    where
        'scene: 'build,
    {
        let input: &'build ValidatedScene = self.input;
        let built = self.operation.with_output_execution(|semantic| {
            semantic.tighten_remaining_work(limits.max_work())?;
            materialize_request(
                input,
                EditRequest::Selection { replacements },
                Some(scratch),
                semantic,
            )
        })?;
        let (EditStoragePlan::Selection(plan), evidence::SceneEditFacts::Selection(facts)) =
            (built.storage, built.facts)
        else {
            return Err(SceneEditRejection::construction_invariant());
        };
        let evidence = self.operation.with_action_execution(|execution| {
            evidence::build_selection_evidence(
                execution,
                plan,
                facts,
                built.source_generation,
                evidence_dimension,
            )
        })?;
        Ok(SceneGeometryEditCandidate(StagedSceneEdit {
            changes: built.changes,
            origin: built.origin,
            evidence,
        }))
    }

    /// Resolves and builds against the stored Scene; an identity request retains every owner.
    pub fn build_space<'build>(
        &'build mut self,
        target: TargetSpace,
        source_assumptions: Option<TargetSpace>,
        limits: SceneValidationLimits,
    ) -> Result<Option<SceneSpaceEditCandidate>, SceneEditRejection<D>>
    where
        'scene: 'build,
    {
        let input: &'build ValidatedScene = self.input;
        let built = self.operation.with_output_execution(|semantic| {
            semantic.tighten_remaining_work(limits.max_work())?;
            let resolved = semantic.run_unit(|| {
                space::resolve_scene_space_conversion(input, target, source_assumptions)
            })??;
            if resolved.is_unchanged() {
                return Ok(None);
            }
            materialize_request(input, EditRequest::ConvertSpace(resolved), None, semantic)
                .map(Some)
        })?;
        let Some(built) = built else {
            return Ok(None);
        };
        let evidence::SceneEditFacts::SpaceConversion(facts) = built.facts else {
            return Err(SceneEditRejection::construction_invariant());
        };
        Ok(Some(SceneSpaceEditCandidate(StagedSceneEdit {
            changes: built.changes,
            origin: built.origin,
            evidence: evidence::SpaceConversionEvidenceDraft {
                input_generation: built.source_generation,
                facts,
            },
        })))
    }
}

fn materialize_request<'build, O, PP, U, D>(
    input: &'build ValidatedScene,
    replacement: EditRequest<'build>,
    mut selection_scratch: Option<SceneGeometryPlanScratch<'build>>,
    semantic: &mut StoreOutputExecution<'_, O, PP, U, D>,
) -> Result<BuiltSceneEdit<'build>, SceneEditRejection<D>>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    let (plan, pending) = match replacement {
        EditRequest::Selection { replacements } => selected::plan(
            input,
            replacements,
            selection_scratch
                .take()
                .ok_or(SceneEditCompileError::InvalidSource)?,
            semantic,
        )?,
        EditRequest::ConvertSpace(resolved) => {
            space::check_capabilities(resolved, semantic)?;
            let plan = SceneSpacePlan::try_new(
                &input.as_node_scene().tables,
                resolved.conversion,
                semantic,
            )
            .map_err(map_space)?;
            let pending = BoundPendingNodeSceneEdit::try_space_conversion(
                input.as_node_scene(),
                plan,
                &mut || {
                    semantic
                        .run_unit(|| ())
                        .map_err(StoreRuntimeError::from)
                        .map_err(NodeSceneEditPlanError::from)
                },
            )
            .map_err(map_plan)?;
            (EditStoragePlan::ConvertSpace, pending)
        }
    };
    let changes = semantic
        .with_output_storage(|storage| super::graph::construct_scene_edit(storage, &pending))?;
    let facts = plan
        .facts(input.as_node_scene(), replacement, changes.as_ref())
        .ok_or_else(SceneEditRejection::construction_invariant)?;
    Ok(BuiltSceneEdit {
        changes,
        origin: semantic.origin(),
        facts,
        storage: plan,
        source_generation: input.generation(),
    })
}

impl<D> From<StoreWorkError<D>> for SceneEditRejection<D> {
    fn from(cause: StoreWorkError<D>) -> Self {
        Self::Runtime(cause.into())
    }
}

impl<O, PP, U, D> TypedStorageBuildControl for StoreOutputExecution<'_, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    type Error = StoreRuntimeError<D>;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        StoreOutputExecution::run_unit(self, action).map_err(StoreRuntimeError::from)
    }
    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        StoreOutputExecution::run_string_units(self, bytes, action).map_err(StoreRuntimeError::from)
    }
    fn run_bounded_unit<R>(
        &mut self,
        max_cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        StoreOutputExecution::run_bounded(self, max_cost, action).map_err(StoreRuntimeError::from)
    }
}

impl<O, PP, U, D> TypedStorageBuildControl for StoreOutputStorage<'_, '_, O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + Debug + Send + Sync + 'static,
{
    type Error = StoreRuntimeError<D>;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        TypedStorageBuildControl::run_unit(self.execution(), action)
    }
    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        TypedStorageBuildControl::run_string_units(self.execution(), bytes, action)
    }
    fn run_bounded_unit<R>(
        &mut self,
        max_cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        TypedStorageBuildControl::run_bounded_unit(self.execution(), max_cost, action)
    }
}

impl<D> SceneEditRejection<D> {
    pub const fn stable_code(&self) -> u32 {
        0x5343_1201
    }
    pub fn construction_invariant() -> Self {
        Self::Runtime(StoreRuntimeError::ConstructionInvariantUnverified)
    }
    pub fn control_cause(&self) -> Option<&baozi_operation::ControlCause> {
        match self {
            Self::Runtime(StoreRuntimeError::Control(cause)) => Some(cause),
            _ => None,
        }
    }
}

fn map_plan<D>(cause: NodeSceneEditPlanError<D>) -> SceneEditRejection<D> {
    match cause {
        NodeSceneEditPlanError::Runtime(cause) => cause.into(),
        NodeSceneEditPlanError::ValidationPlan(cause) => StoreRuntimeError::Plan(cause).into(),
        NodeSceneEditPlanError::InvalidSource { .. } => SceneEditCompileError::InvalidSource.into(),
    }
}

fn check_morph_dependencies<D, C: TypedStorageBuildControl<Error = StoreRuntimeError<D>>>(
    deformation: &crate::canonical_scene::store::typed_storage::deformation::DeformationStorage,
    geometry: &crate::canonical_scene::store::typed_storage::GeometryStorage,
    target: usize,
    invalidates: impl Fn(crate::deform::MorphDeltaSemantic) -> bool,
    control: &mut C,
) -> Result<(), SceneEditRejection<D>> {
    let targets = control.run_unit(|| {
        deformation
            .primitive(geometry, target)
            .and_then(|primitive| primitive.morph_targets.get(&deformation.morph_targets))
            .ok_or(SceneEditCompileError::InvalidSource)
    })??;
    for target in targets {
        let deltas = control.run_unit(|| {
            target
                .deltas
                .get(&deformation.morph_deltas)
                .ok_or(SceneEditCompileError::InvalidSource)
        })??;
        for delta in deltas {
            if control.run_unit(|| invalidates(delta.semantic))? {
                return Err(SceneEditRejection::MorphDependency {
                    semantic: delta.semantic,
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    use super::super::tests::{build_populated_spatial_scene, build_single_trs_scene};
    use super::space::resolve_scene_space_conversion;
    use super::*;
    use crate::canonical_scene::store::construction::TestDimension;
    use crate::scene_space::{Axis, FrontFaceWinding, Handedness, SceneSpaceField};
    use crate::space_conversion::{SourceSpaceError, TargetSpace};
    use std::sync::atomic::AtomicU64;

    #[derive(Default)]
    struct Control(u64);

    impl TypedStorageBuildControl for Control {
        type Error = StoreRuntimeError<TestDimension>;
        fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
            self.0 += 1;
            Ok(action())
        }
        fn run_string_units<R>(
            &mut self,
            bytes: u16,
            action: impl FnOnce() -> R,
        ) -> Result<R, Self::Error> {
            self.0 += u64::from(bytes);
            Ok(action())
        }
    }

    #[test]
    fn transaction_resolves_the_exact_same_generation_scene_it_exclusively_owns() {
        let first = build_populated_spatial_scene(&AtomicU64::new(1));
        let second = build_populated_spatial_scene(&AtomicU64::new(1));
        let mut first_scene = ValidatedScene::from_node_scene(first.scene);
        let second_scene = ValidatedScene::from_node_scene(second.scene);
        assert_eq!(first_scene.generation(), second_scene.generation());

        let mut conversion = None;
        let allocation = allocation_counter::measure(|| {
            let request =
                resolve_scene_space_conversion(&first_scene, TargetSpace::STANDARD, None).unwrap();
            assert!(request.is_unchanged());
            conversion = Some(request.conversion);
        });
        assert_eq!(allocation.count_total, 0);
        let first_address = &first_scene as *const ValidatedScene;
        let second_address = &second_scene as *const ValidatedScene;
        let (mut transaction, _, _) = super::super::tests::direct_scene_edit_operation(
            &mut first_scene,
            OperationControl::default(),
        );
        transaction
            .with_action_execution(|source, _| {
                assert!(std::ptr::eq(source, first_address));
                assert!(!std::ptr::eq(source, second_address));
                Ok::<_, StoreRuntimeError<TestDimension>>(())
            })
            .unwrap();
        assert!(
            transaction
                .build_space(
                    TargetSpace::STANDARD,
                    None,
                    SceneValidationLimits::default()
                )
                .unwrap()
                .is_none()
        );
        let completed = transaction
            .finish_without_output(
                None,
                crate::canonical_scene::store::construction::final_progress(),
            )
            .unwrap();
        assert!(completed.evidence.is_none());
        assert_eq!(
            completed.terminal_cause,
            baozi_operation::StoreTerminalCause::Success
        );
        assert_eq!(first_scene.generation(), second_scene.generation());
        drop(completed);
        let mut control = Control::default();
        let storage = SceneSpacePlan::try_new(
            &first_scene.as_node_scene().tables,
            conversion.unwrap(),
            &mut control,
        )
        .unwrap();
        control.0 = 0;
        let actual = storage.spatial().materialize(&mut control).unwrap().0;
        assert_eq!(
            control.0, 3,
            "one space write and one write per actual definition"
        );
        assert_eq!(actual.cameras.len(), 1);
        assert_eq!(actual.lights.len(), 1);
        assert_eq!(actual.space, crate::SceneSpace::STANDARD_TARGET);
        drop(first_scene);
        drop(second_scene);
    }

    #[test]
    fn explicit_source_assumptions_are_a_changed_declaration() {
        let source = build_single_trs_scene(&AtomicU64::new(1));
        let scene = ValidatedScene::from_node_scene(source.scene);
        assert!(matches!(
            resolve_scene_space_conversion(&scene, TargetSpace::STANDARD, None),
            Err(SourceSpaceError::MissingSourceConvention {
                field: SceneSpaceField::Handedness
            })
        ));
        let resolved = resolve_scene_space_conversion(
            &scene,
            TargetSpace::STANDARD,
            Some(TargetSpace::STANDARD),
        )
        .unwrap();
        assert!(!resolved.is_unchanged());
        assert!(!resolved.conversion.changes_coordinates());
        assert!(!resolved.reverses_winding());
        assert_eq!(resolved.source(), TargetSpace::STANDARD);
        assert_eq!(resolved.target(), TargetSpace::STANDARD);
        for field in [
            SceneSpaceField::Handedness,
            SceneSpaceField::UpAxis,
            SceneSpaceField::FrontAxis,
            SceneSpaceField::UnitScaleToMeters,
            SceneSpaceField::FrontFaceWinding,
        ] {
            assert!(resolved.conversion.assumed_fields().contains(field));
        }
        assert!(
            !resolved
                .conversion
                .assumed_fields()
                .contains(SceneSpaceField::UvOrigin)
        );
        // Independently encoded fixed domain, LE revision=1, twice [1,3,6,2]+f64(1), mask=31.

        let evidence::SceneEditFacts::SpaceConversion(facts) =
            evidence::SceneEditFacts::space(resolved)
        else {
            panic!("space conversion facts")
        };
        assert_eq!(facts.source, TargetSpace::STANDARD);
        assert_eq!(facts.target, TargetSpace::STANDARD);
        assert_eq!(facts.assumed_mask, 31);
        assert!(!facts.reverse_winding);
        drop(scene);
    }

    #[test]
    fn numeric_conversion_admits_camera_frames_and_winding_only_preserves_values() {
        let source = build_populated_spatial_scene(&AtomicU64::new(1));
        let scene = ValidatedScene::from_node_scene(source.scene);
        let scale = TargetSpace::try_new(
            Handedness::Right,
            Axis::PositiveY,
            Axis::NegativeZ,
            0.01,
            FrontFaceWinding::CounterClockwise,
        )
        .unwrap();
        let numeric = resolve_scene_space_conversion(&scene, scale, None).unwrap();
        space::check_capabilities(numeric, &mut Control::default()).unwrap();
        let plan = SceneSpacePlan::try_new(
            &scene.as_node_scene().tables,
            numeric.conversion,
            &mut Control::default(),
        )
        .unwrap();
        let actual = plan
            .spatial()
            .materialize(&mut Control::default())
            .unwrap()
            .0;
        let crate::CameraProjection::Perspective(camera) = actual.cameras[0] else {
            panic!("the perspective row must retain its authored projection");
        };
        assert_eq!(camera.near(), 10.0);
        assert_eq!(camera.far(), Some(10_000.0));
        assert_eq!(actual.lights[0].kind().range(), Some(5_000.0));
        let winding = TargetSpace::try_new(
            Handedness::Right,
            Axis::PositiveY,
            Axis::NegativeZ,
            1.0,
            FrontFaceWinding::Clockwise,
        )
        .unwrap();
        let winding = resolve_scene_space_conversion(&scene, winding, None).unwrap();
        assert!(!winding.conversion.changes_coordinates());
        assert!(winding.reverses_winding());
        space::check_capabilities(winding, &mut Control::default()).unwrap();
        let plan = SceneSpacePlan::try_new(
            &scene.as_node_scene().tables,
            winding.conversion,
            &mut Control::default(),
        )
        .unwrap();
        let actual = plan
            .spatial()
            .materialize(&mut Control::default())
            .unwrap()
            .0;
        assert_eq!(actual.space.front_face_winding, FrontFaceWinding::Clockwise);
        assert_eq!(actual.cameras, scene.as_node_scene().tables.spatial.cameras);
        assert_eq!(actual.lights, scene.as_node_scene().tables.spatial.lights);
        drop(scene);
    }
}
