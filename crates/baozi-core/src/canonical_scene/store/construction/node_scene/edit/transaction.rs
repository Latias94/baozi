//! Source-bound Scene edits using the original typed output execution and terminal owners.

mod evidence;
mod publication;
mod schema;
mod selected;
mod space;
#[cfg(test)]
mod tangents_tests;
mod validation;

pub use publication::*;
pub use schema::{
    SceneEditEvidenceTag, SceneGeometryCornerOriginsTag, SceneGeometryFaceOffsetsTag,
};
pub use selected::{
    SceneGeometryPlanScratch, SceneGeometryPlanStorage, SceneGeometryReplacement,
    SceneTriangleOrigins,
};
pub use space::{
    ResolvedSceneSpaceConversion, SceneSpaceConversionIssue, resolve_scene_space_conversion,
};

use super::SceneEditCompileError;
use super::plan::{BoundPendingNodeSceneEdit, NodeSceneEditPlanError};
use crate::SceneValidationLimits;
use crate::canonical_scene::store::api::scene::ValidatedScene;
use crate::canonical_scene::store::construction::node_scene::NodeSceneCandidate;
use crate::canonical_scene::store::construction::node_scene::geometry::map_build;
use crate::canonical_scene::store::construction::node_scene::scratch::ScopedNodeSceneValidationScratchOwner;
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
use crate::canonical_scene::store::validation::validate_scene_tables_metered;
use crate::identity::{PrimitiveId, SceneGenerationId};
use crate::provenance::OptionsDigest;
use baozi_operation::__retained_store_integration::authority::{
    FiniteStoreOutputAssembly, StoreOutputExecution, StoreOutputOrigin, StoreOutputPolicy,
    TypedStoreOutputEvidenceSeal,
};
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, RecordBlock, RetainedStoreFailureTerminalWorkPlan,
    RetainedStoreFailureTerminalWorkRequirement, StorePlanError, StoreRuntimeError, StoreWorkError,
};
use thiserror::Error;
use validation::SceneEditHandoffFacts;

#[derive(Clone, Copy)]
enum EditRequest<'a> {
    Selection {
        replacements: &'a [SceneGeometryReplacement<'a>],
        digest: OptionsDigest,
    },
    ConvertSpace(ResolvedSceneSpaceConversion<'a>),
}

/// The real source domain addressed by a Scene edit; whole-scene edits have no primitive ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneEditTarget {
    Primitive(PrimitiveId),
    WholeScene(SceneGenerationId),
}

impl EditRequest<'_> {
    fn target(self) -> SceneEditTarget {
        match self {
            Self::Selection { replacements, .. } => {
                SceneEditTarget::WholeScene(replacements[0].target.generation())
            }
            Self::ConvertSpace(v) => SceneEditTarget::WholeScene(v.input.generation()),
        }
    }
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
    ConvertSpace(SceneSpacePlan<'a>),
}

impl EditStoragePlan<'_> {
    fn correspondence_work(self) -> u64 {
        match self {
            Self::Selection(_) => 0,
            Self::ConvertSpace(plan) => plan.correspondence_work(),
        }
    }
    fn facts(
        self,
        input: &super::super::SceneStorage,
        replacement: EditRequest<'_>,
        counts: super::super::SceneEvidenceCounts,
    ) -> Option<evidence::SceneEditFacts> {
        match (self, replacement) {
            (
                Self::Selection(plan),
                EditRequest::Selection {
                    replacements,
                    digest,
                },
            ) => {
                let (corners, faces) = selected::evidence_counts(plan)?;
                Some(evidence::SceneEditFacts {
                    words: [
                        schema::OPERATION_SELECTION,
                        replacements.len() as u32,
                        1,
                        plan.source_geometry().primitives.len() as u32,
                        input
                            .proof
                            .counts()
                            .profile_metadata_entry_count
                            .checked_sub(counts.profile_metadata_entry_count)?,
                        0,
                        0,
                        corners as u32,
                        faces as u32,
                        plan.output_attribute_count(),
                        schema::PRESERVE_VERTEX_IDENTITY
                            | schema::PRESERVE_SOURCE_FIELDS_BY_ORIGIN
                            | schema::PRESERVE_SCALAR_BITS_AND_SPARSE_ENCODING,
                        schema::INVALIDATE_PRIMITIVE_MESH_SCENE_BOUNDS,
                        0,
                    ],
                    digest: evidence::digest_words(digest),
                    units: [plan.work(), 0],
                })
            }
            (Self::ConvertSpace(plan), EditRequest::ConvertSpace(resolved)) => {
                (std::ptr::eq(input, resolved.input.as_node_scene())
                    && plan.matches_source(&input.tables)
                    && plan.conversion() == resolved.conversion)
                    .then(|| evidence::SceneEditFacts::space(resolved))
            }
            _ => None,
        }
    }
}

fn map_space(error: SceneSpacePlanError<StoreRuntimeError>) -> SceneEditRejection {
    match error {
        SceneSpacePlanError::Nodes(error) => map_node_space(error),
        SceneSpacePlanError::Geometry(error) => map_geometry_space(error),
        SceneSpacePlanError::Deformation(error) => map_deformation_space(error),
        SceneSpacePlanError::Animation(error) => map_animation_space(error),
        SceneSpacePlanError::Spatial(error) => map_spatial_space(error),
        SceneSpacePlanError::Appearance(error) => map_appearance_space(error),
        SceneSpacePlanError::Plan(error) => StoreRuntimeError::Plan(error).into(),
    }
}

fn map_appearance_space(error: AppearanceSpacePlanError<StoreRuntimeError>) -> SceneEditRejection {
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

fn map_spatial_space(error: SpatialSpacePlanError<StoreRuntimeError>) -> SceneEditRejection {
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

fn map_node_space(error: NodeSpacePlanError<StoreRuntimeError>) -> SceneEditRejection {
    match error {
        NodeSpacePlanError::Control(error) => error.into(),
        NodeSpacePlanError::Numeric { node, source } => {
            SceneSpaceConversionIssue::NumericNode { node, source }.into()
        }
        NodeSpacePlanError::Plan(error) => StoreRuntimeError::Plan(error).into(),
        NodeSpacePlanError::Invariant => SceneEditRejection::construction_invariant(),
    }
}

fn map_geometry_space(error: GeometrySpacePlanError<StoreRuntimeError>) -> SceneEditRejection {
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

fn map_deformation_space(
    error: DeformationSpacePlanError<StoreRuntimeError>,
) -> SceneEditRejection {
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

fn map_animation_space(error: AnimationSpacePlanError<StoreRuntimeError>) -> SceneEditRejection {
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
    /// Maximum provenance graph depth.
    Depth,
    /// Bounded semantic work actions.
    WorkActions,
}

impl std::fmt::Display for SceneEditLimitUnit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Bytes => "bytes",
            Self::Depth => "depth",
            Self::WorkActions => "work actions",
        })
    }
}

#[derive(Debug, Error)]
pub enum SceneEditRejection {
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
    Runtime(#[from] StoreRuntimeError),
    #[error("Scene-edit {resource} value {actual} exceeds limit {maximum} ({unit})")]
    Limit {
        resource: &'static str,
        unit: SceneEditLimitUnit,
        actual: u64,
        maximum: u64,
    },
}

/// One request borrowing the exact input and its charged preparation buffers until build.
pub struct SceneEditTransaction<'a> {
    input: &'a ValidatedScene,
    replacement: EditRequest<'a>,
    limits: SceneValidationLimits,
    selection_scratch: Option<SceneGeometryPlanScratch<'a>>,
}

/// Actual validated owners and evidence. No source or preparation buffer is borrowed here.
#[must_use = "a validated Scene edit must be published or dropped"]
pub struct SceneEditCandidate {
    scene: NodeSceneCandidate,
    origin: StoreOutputOrigin,
    evidence: TypedStoreOutputEvidenceSeal<RecordBlock, SceneEditEvidenceTag>,
    handoff: SceneEditHandoffFacts,
}

struct BuiltSceneEdit<'a> {
    scene: NodeSceneCandidate,
    origin: StoreOutputOrigin,
    facts: evidence::SceneEditFacts,
    replacement: EditRequest<'a>,
    storage: EditStoragePlan<'a>,
    source_generation: SceneGenerationId,
}

impl<'a> SceneEditTransaction<'a> {
    pub fn geometry(
        input: &'a ValidatedScene,
        replacements: &'a [SceneGeometryReplacement<'a>],
        scratch: SceneGeometryPlanScratch<'a>,
        digest: OptionsDigest,
        limits: SceneValidationLimits,
    ) -> Self {
        Self {
            input,
            replacement: EditRequest::Selection {
                replacements,
                digest,
            },
            limits,
            selection_scratch: Some(scratch),
        }
    }

    pub fn space(
        resolved: ResolvedSceneSpaceConversion<'a>,
        limits: SceneValidationLimits,
    ) -> Self {
        Self {
            input: resolved.input,
            replacement: EditRequest::ConvertSpace(resolved),
            limits,
            selection_scratch: None,
        }
    }

    pub const fn max_evidence_members() -> usize {
        3
    }

    pub const fn failure_evidence_members() -> usize {
        1
    }

    pub const fn failure_field_work() -> u64 {
        schema::ROOT_FIELDS as u64
    }

    pub fn failure_terminal_work_requirement()
    -> Result<RetainedStoreFailureTerminalWorkRequirement, StorePlanError> {
        RetainedStoreFailureTerminalWorkPlan::requirement_for_evidence_work(
            Self::failure_evidence_members(),
            Self::failure_field_work(),
            Self::failure_field_work(),
        )
    }

    fn require_limit(
        &self,
        resource: &'static str,
        unit: SceneEditLimitUnit,
        actual: u64,
        maximum: u64,
    ) -> Result<(), SceneEditRejection> {
        if actual > maximum {
            Err(SceneEditRejection::Limit {
                resource,
                unit,
                actual,
                maximum,
            })
        } else {
            Ok(())
        }
    }

    fn require_validation_scratch(&self, actual: u64) -> Result<(), SceneEditRejection> {
        self.require_limit(
            "central validation scratch",
            SceneEditLimitUnit::Bytes,
            actual,
            self.limits.max_scratch_bytes(),
        )
    }

    fn build<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>(
        mut self,
        semantic: &mut StoreOutputExecution<'_, O, PP, U>,
    ) -> Result<BuiltSceneEdit<'a>, SceneEditRejection> {
        let input = self.input;
        let (plan, pending) = match self.replacement {
            EditRequest::Selection {
                replacements,
                digest,
            } => selected::plan(
                input,
                replacements,
                self.selection_scratch
                    .take()
                    .ok_or(SceneEditCompileError::InvalidSource)?,
                digest,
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
                    resolved.options_digest(),
                    &mut || {
                        semantic
                            .run_unit(|| ())
                            .map_err(StoreRuntimeError::from)
                            .map_err(NodeSceneEditPlanError::from)
                    },
                )
                .map_err(map_plan)?;
                (EditStoragePlan::ConvertSpace(plan), pending)
            }
        };
        self.require_limit(
            "provenance depth",
            SceneEditLimitUnit::Depth,
            u64::from(pending.counts.profile.maximum_depth),
            self.limits.max_provenance_depth(),
        )?;
        let central = pending.counts.central_validation_plan;
        let facts = plan
            .facts(
                input.as_node_scene(),
                self.replacement,
                pending.counts.evidence,
            )
            .ok_or_else(SceneEditRejection::construction_invariant)?;
        let tables = super::graph::try_rewrite_node_scene(semantic, &pending)?;
        if let EditStoragePlan::ConvertSpace(plan) = plan
            && !plan.validate_correspondence(&tables, semantic)?
        {
            return Err(SceneEditRejection::construction_invariant());
        }
        self.require_validation_scratch(
            central
                .scratch_plan()
                .envelope_bytes_for(&tables)
                .map_err(StoreRuntimeError::Plan)?,
        )?;
        let validation_work = central
            .work_for(&tables)
            .map_err(StoreRuntimeError::Plan)?
            .checked_add(plan.correspondence_work())
            .and_then(|work| work.checked_add(schema::ROOT_FIELDS as u64))
            .ok_or(SceneEditCompileError::SizeOverflow)?;
        self.require_limit(
            "central validation work",
            SceneEditLimitUnit::WorkActions,
            validation_work,
            self.limits.max_work(),
        )?;
        let mut scratch = ScopedNodeSceneValidationScratchOwner::try_allocate(
            semantic,
            central.scratch_plan(),
            &tables,
        )?;
        if !scratch.initialize(semantic, central.scratch_plan())? {
            return Err(SceneEditRejection::construction_invariant());
        }
        let proof = validate_scene_tables_metered(
            semantic,
            pending.counts.evidence,
            pending.counts.source_root_rows.as_usize(),
            &tables,
            central,
            &mut scratch.metered_view(),
        )
        .map_err(|failure| match failure {
            crate::canonical_scene::store::validation::NodeSceneValidationFailure::Control(
                cause,
            ) => SceneEditRejection::Runtime(cause.into()),
            // Edit requests cannot change animation targets or target widths. A failed relation
            // here is an invalid reconstruction of the accepted source, not a new authoring input.
            crate::canonical_scene::store::validation::NodeSceneValidationFailure::Animation(_) => {
                SceneEditRejection::construction_invariant()
            }
        })?
        .ok_or_else(SceneEditRejection::construction_invariant)?;
        drop(scratch);
        Ok(BuiltSceneEdit {
            scene: NodeSceneCandidate::from_validated(tables, proof),
            origin: semantic.origin(),
            facts,
            replacement: self.replacement,
            storage: plan,
            source_generation: input.generation(),
        })
    }
}

/// Builds the actual tables and evidence without borrowing source buffers into the candidate.
pub fn build_finite_scene_edit<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>(
    transaction: SceneEditTransaction<'_>,
    assembly: &mut FiniteStoreOutputAssembly<'_, O, PP, U>,
    policy: StoreOutputPolicy,
) -> Result<SceneEditCandidate, SceneEditRejection> {
    let source = &transaction.input.as_node_scene().lineage;
    let built = assembly.with_output_execution(policy, Some(source), |execution| {
        transaction.build(execution)
    })?;
    let recipe = evidence::SceneEditEvidenceRecipe::new(built.facts, built.replacement)
        .map_err(StoreRuntimeError::Plan)?;
    let receipt = evidence::build_evidence(
        &mut assembly.ordinary(),
        &recipe,
        built.storage,
        policy.work_dimension,
    )?;
    let root = receipt.root();
    let mut handoff = None;
    let seal = assembly.validate_typed_evidence(root, |session, root| {
        handoff =
            validation::validate_changed_root(session, root, &receipt, built.source_generation);
        handoff.is_some()
    })?;
    Ok(SceneEditCandidate {
        scene: built.scene,
        origin: built.origin,
        evidence: seal,
        handoff: handoff.ok_or_else(SceneEditRejection::construction_invariant)?,
    })
}

impl From<StoreWorkError> for SceneEditRejection {
    fn from(cause: StoreWorkError) -> Self {
        Self::Runtime(cause.into())
    }
}

impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> TypedStorageBuildControl
    for StoreOutputExecution<'_, O, PP, U>
{
    type Error = StoreRuntimeError;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        StoreOutputExecution::run_unit(self, action).map_err(StoreRuntimeError::from)
    }
    fn run_copy_unit<R: Copy>(
        &mut self,
        action: impl FnOnce() -> R + Copy,
    ) -> Result<R, Self::Error> {
        StoreOutputExecution::run_copy(self, 1, action).map_err(StoreRuntimeError::from)
    }
    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        StoreOutputExecution::run_string_unit(self, action).map_err(StoreRuntimeError::from)
    }
}

impl SceneEditRejection {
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

fn map_plan(cause: NodeSceneEditPlanError) -> SceneEditRejection {
    match cause {
        NodeSceneEditPlanError::Runtime(cause) => cause.into(),
        NodeSceneEditPlanError::ValidationPlan(cause) => StoreRuntimeError::Plan(cause).into(),
        NodeSceneEditPlanError::SizeOverflow { .. } => SceneEditCompileError::SizeOverflow.into(),
        NodeSceneEditPlanError::InvalidSource { .. } => SceneEditCompileError::InvalidSource.into(),
    }
}

fn check_morph_dependencies<C: TypedStorageBuildControl<Error = StoreRuntimeError>>(
    deformation: &crate::canonical_scene::store::typed_storage::deformation::DeformationStorage,
    target: usize,
    invalidates: impl Fn(crate::deform::MorphDeltaSemantic) -> bool,
    control: &mut C,
) -> Result<(), SceneEditRejection> {
    let targets = control.run_unit(|| {
        deformation
            .primitives
            .get(target)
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
    use super::super::super::tests::{test_account, test_factory};
    use super::super::tests::{build_populated_spatial_scene, build_single_trs_scene};
    use super::*;
    use crate::scene_space::{Axis, FrontFaceWinding, Handedness, SceneSpaceField};
    use crate::space_conversion::{SourceSpaceError, TargetSpace};
    use std::sync::atomic::AtomicU64;

    #[derive(Default)]
    struct Control(u64);

    impl TypedStorageBuildControl for Control {
        type Error = StoreRuntimeError;
        fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
            self.0 += 1;
            Ok(action())
        }
        fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
            self.run_unit(action)
        }
    }

    impl crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl
        for Control
    {
        type Error = StoreRuntimeError;
        fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
            TypedStorageBuildControl::run_unit(self, action).map(Some)
        }
    }

    #[test]
    fn evidence_budget_counts_only_actual_edit_members() {
        assert_eq!(SceneEditTransaction::max_evidence_members(), 3);
        assert_eq!(SceneEditTransaction::failure_evidence_members(), 1);
        assert_eq!(SceneEditTransaction::failure_field_work(), 24);
        let _ = SceneEditTransaction::failure_terminal_work_requirement().unwrap();
    }

    #[test]
    fn resolved_request_keeps_the_exact_same_generation_source_borrow() {
        let factory = test_factory();
        let account = test_account(&factory, 1_024);
        let first = build_populated_spatial_scene(&account, &AtomicU64::new(1));
        let second = build_populated_spatial_scene(&account, &AtomicU64::new(1));
        let first_scene = ValidatedScene::from_node_scene(first.scene);
        let second_scene = ValidatedScene::from_node_scene(second.scene);
        assert_eq!(first_scene.generation(), second_scene.generation());
        assert!(
            !first_scene
                .as_node_scene()
                .lineage()
                .is_same_publication(second_scene.as_node_scene().lineage())
        );
        let mut resolved = None;
        let allocation = allocation_counter::measure(|| {
            let request =
                resolve_scene_space_conversion(&first_scene, TargetSpace::STANDARD, None).unwrap();
            assert!(request.is_unchanged());
            let _ = request.options_digest();
            resolved = Some(request);
        });
        assert_eq!(allocation.count_total, 0);
        let transaction =
            SceneEditTransaction::space(resolved.unwrap(), SceneValidationLimits::default());
        assert!(std::ptr::eq(transaction.input, &first_scene));
        assert!(!std::ptr::eq(transaction.input, &second_scene));
        assert_eq!(
            transaction.replacement.target(),
            SceneEditTarget::WholeScene(first_scene.generation())
        );
        let mut control = Control::default();
        let storage = SceneSpacePlan::try_new(
            &first_scene.as_node_scene().tables,
            resolved.unwrap().conversion,
            &mut control,
        )
        .unwrap();
        assert!(storage.matches_source(&first_scene.as_node_scene().tables));
        assert!(!storage.matches_source(&second_scene.as_node_scene().tables));
        control.0 = 0;
        assert!(
            storage
                .spatial()
                .validate_correspondence(
                    first_scene.as_node_scene().tables.spatial.as_ref(),
                    &mut control,
                )
                .unwrap()
        );
        assert_eq!(
            control.0, 3,
            "one bounded space action and one action per actual definition"
        );
        drop(first_scene);
        drop(second_scene);
        drop(first.report);
        drop(second.report);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
    }

    #[test]
    fn explicit_source_assumptions_are_a_changed_declaration_with_a_fixed_options_digest() {
        let factory = test_factory();
        let account = test_account(&factory, 1_024);
        let source = build_single_trs_scene(&account, &AtomicU64::new(1));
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
        assert!(!resolved.changes_coordinates());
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
            assert!(resolved.assumed_source_field(field));
        }
        assert!(!resolved.assumed_source_field(SceneSpaceField::UvOrigin));
        // Independently encoded fixed domain, LE revision=1, twice [1,3,6,2]+f64(1), mask=31.
        assert_eq!(
            *resolved.options_digest().as_bytes(),
            [
                0x96, 0x29, 0xcc, 0xdd, 0x92, 0x8c, 0x66, 0x42, 0xcc, 0x43, 0x87, 0x33, 0x47, 0x88,
                0x14, 0xa4, 0x88, 0x4d, 0x91, 0xf8, 0x64, 0xbf, 0x8a, 0x36, 0x86, 0x53, 0x12, 0x33,
                0x29, 0xc9, 0xeb, 0x2a,
            ]
        );
        let facts = evidence::SceneEditFacts::space(resolved);
        assert_eq!(facts.units, [1.0_f64.to_bits(); 2]);
        assert_eq!(
            facts.words,
            [
                schema::OPERATION_SPACE_CONVERSION,
                1,
                3,
                6,
                2,
                1,
                3,
                6,
                2,
                31,
                0,
                0,
                0
            ]
        );
        drop(scene);
        drop(source.report);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
    }

    #[test]
    fn rebound_validation_scratch_accepts_exact_limit_and_rejects_one_byte_less() {
        let factory = test_factory();
        let account = test_account(&factory, 1_024);
        let source = build_single_trs_scene(&account, &AtomicU64::new(1));
        let scene = ValidatedScene::from_node_scene(source.scene);
        let resolved = resolve_scene_space_conversion(
            &scene,
            TargetSpace::STANDARD,
            Some(TargetSpace::STANDARD),
        )
        .unwrap();
        assert!(!resolved.is_unchanged());
        let input = scene.as_node_scene();
        let mut control = Control::default();
        let plan =
            SceneSpacePlan::try_new(&input.tables, resolved.conversion, &mut control).unwrap();
        let pending = BoundPendingNodeSceneEdit::try_space_conversion(
            input,
            plan,
            resolved.options_digest(),
            &mut || Ok(()),
        )
        .unwrap();
        let source_bytes = input
            .proof
            .central_validation_plan()
            .scratch_plan()
            .envelope_bytes_for(&input.tables)
            .unwrap();
        let required = pending
            .counts
            .central_validation_plan
            .scratch_plan()
            .envelope_bytes_for(&input.tables)
            .unwrap();
        assert!(
            pending.counts.evidence.profile_provenance_count
                > input.proof.counts().profile_provenance_count
        );
        assert!(required > source_bytes);
        let one_below = required - 1;
        assert!(one_below >= source_bytes);

        for maximum in [required, one_below] {
            let transaction = SceneEditTransaction::space(
                resolved,
                SceneValidationLimits::default().with_max_scratch_bytes(maximum),
            );
            let result = transaction.require_validation_scratch(required);
            if maximum == required {
                result.expect("the rebound validation scratch fits its exact byte limit");
            } else {
                assert!(matches!(
                    result,
                    Err(SceneEditRejection::Limit {
                        resource: "central validation scratch",
                        unit: SceneEditLimitUnit::Bytes,
                        actual,
                        maximum,
                    }) if actual == required && maximum == one_below
                ));
            }
        }

        drop(scene);
        drop(source.report);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
    }

    #[test]
    fn numeric_conversion_admits_camera_frames_and_winding_only_preserves_values() {
        let factory = test_factory();
        let account = test_account(&factory, 1_024);
        let source = build_populated_spatial_scene(&account, &AtomicU64::new(1));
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
        assert!(
            !plan
                .spatial()
                .validate_correspondence(
                    scene.as_node_scene().tables.spatial.as_ref(),
                    &mut Control::default(),
                )
                .unwrap(),
            "valid input data does not prove scaled output"
        );
        let winding = TargetSpace::try_new(
            Handedness::Right,
            Axis::PositiveY,
            Axis::NegativeZ,
            1.0,
            FrontFaceWinding::Clockwise,
        )
        .unwrap();
        let winding = resolve_scene_space_conversion(&scene, winding, None).unwrap();
        assert!(!winding.changes_coordinates());
        assert!(winding.reverses_winding());
        space::check_capabilities(winding, &mut Control::default()).unwrap();
        let plan = SceneSpacePlan::try_new(
            &scene.as_node_scene().tables,
            winding.conversion,
            &mut Control::default(),
        )
        .unwrap();
        assert!(
            !plan
                .spatial()
                .validate_correspondence(
                    scene.as_node_scene().tables.spatial.as_ref(),
                    &mut Control::default(),
                )
                .unwrap(),
            "valid storage without the target declaration is not a converted Scene"
        );
        drop(scene);
        drop(source.report);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
    }
}
