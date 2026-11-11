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
pub use space::{
    ResolvedSceneSpaceConversion, SceneSpaceConversionIssue, resolve_scene_space_conversion,
};

use super::SceneEditCompileError;
use super::plan::{BoundPendingNodeSceneEdit, NodeSceneEditPlanError};
use crate::SceneValidationLimits;
use crate::canonical_scene::store::api::scene::ValidatedScene;
use crate::canonical_scene::store::construction::node_scene::NodeSceneCandidate;
use crate::canonical_scene::store::construction::node_scene::geometry::map_build;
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
use crate::canonical_scene::store::validation::{SceneRelationFailure, validate_scene_relations};
use crate::identity::{PrimitiveId, SceneGenerationId};
use crate::provenance::OptionsDigest;
use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, StoreOutputExecution, StoreOutputOrigin,
};
use baozi_operation::{
    OperationOwner, ProgressPhase, ProgressUnit, StoreDimensionKey, StorePhaseKey,
    StoreRuntimeError, StoreWorkError,
};
use thiserror::Error;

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
    fn facts(
        self,
        input: &super::super::SceneStorage,
        replacement: EditRequest<'_>,
        output: &crate::canonical_scene::store::typed_storage::SceneTables,
    ) -> Option<evidence::SceneEditFacts> {
        match (self, replacement) {
            (Self::Selection(plan), EditRequest::Selection { replacements, .. }) => {
                if !std::ptr::eq(plan.source_geometry(), input.read_geometry())
                    || !std::ptr::eq(plan.edits(), replacements)
                {
                    return None;
                }
                Some(evidence::SceneEditFacts::Selection(
                    evidence::SelectionFacts {
                        reconstruction_work_items: plan.work(),
                        reconstructed_primitive_count: u32::try_from(
                            plan.source_geometry().primitives.len(),
                        )
                        .ok()?,
                        removed_metadata: u32::try_from(
                            input
                                .tables
                                .profile
                                .state
                                .as_ref()
                                .metadata_entries
                                .len()
                                .checked_sub(
                                    output.profile.state.as_ref().metadata_entries.len(),
                                )?,
                        )
                        .ok()?,
                    },
                ))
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

fn map_relation_failure(failure: SceneRelationFailure<StoreRuntimeError>) -> SceneEditRejection {
    match failure {
        SceneRelationFailure::Runtime(cause) => cause.into(),
        SceneRelationFailure::Work { actual, maximum } => SceneEditRejection::Limit {
            resource: "Scene work",
            unit: SceneEditLimitUnit::WorkActions,
            actual,
            maximum,
        },
        SceneRelationFailure::Scratch { actual, maximum } => SceneEditRejection::Limit {
            resource: "relation scratch",
            unit: SceneEditLimitUnit::Bytes,
            actual,
            maximum,
        },
        _ => SceneEditRejection::construction_invariant(),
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
    evidence: evidence::SceneEditEvidenceDraft,
}

struct BuiltSceneEdit<'a> {
    scene: NodeSceneCandidate,
    origin: StoreOutputOrigin,
    facts: evidence::SceneEditFacts,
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

    fn build<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>(
        mut self,
        semantic: &mut StoreOutputExecution<'_, O, PP, U>,
    ) -> Result<BuiltSceneEdit<'a>, SceneEditRejection> {
        let input = self.input;
        semantic.tighten_remaining_work(self.limits.max_work())?;
        let work_started = semantic.consumed_work()?;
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
            u64::from(pending.profile.maximum_depth),
            self.limits.max_provenance_depth(),
        )?;
        let tables = super::graph::try_rewrite_node_scene(semantic, &pending)?;
        let facts = plan
            .facts(input.as_node_scene(), self.replacement, &tables)
            .ok_or_else(SceneEditRejection::construction_invariant)?;
        if let EditStoragePlan::ConvertSpace(plan) = plan {
            let work = semantic
                .consumed_work()?
                .checked_sub(work_started)
                .and_then(|work| work.checked_add(plan.correspondence_work()))
                .ok_or(SceneEditCompileError::SizeOverflow)?;
            self.require_limit(
                "Scene work",
                SceneEditLimitUnit::WorkActions,
                work,
                self.limits.max_work(),
            )?;
            if !plan.validate_correspondence(&tables, semantic)? {
                return Err(SceneEditRejection::construction_invariant());
            }
        }
        let construction_work = semantic
            .consumed_work()?
            .checked_sub(work_started)
            .ok_or_else(SceneEditRejection::construction_invariant)?;
        validate_scene_relations(semantic, &tables, self.limits, construction_work)
            .map_err(map_relation_failure)?;
        Ok(BuiltSceneEdit {
            scene: NodeSceneCandidate::from_tables(tables),
            origin: semantic.origin(),
            facts,
            storage: plan,
            source_generation: input.generation(),
        })
    }
}

/// Builds the actual tables and retained evidence on the original source-bound operation.
pub fn build_direct_scene_edit<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>(
    transaction: SceneEditTransaction<'_>,
    operation: &mut DirectStoreOperation<O, PP, U>,
    evidence_phase: StorePhaseKey,
    evidence_dimension: StoreDimensionKey,
) -> Result<SceneEditCandidate, SceneEditRejection> {
    let source = transaction.input.as_node_scene().lineage();
    let built =
        operation.with_output_execution_from(source, |execution| transaction.build(execution))?;
    let evidence = operation.with_action_execution(|execution| {
        evidence::build_evidence(
            execution,
            built.storage,
            built.facts,
            built.source_generation,
            evidence_phase,
            evidence_dimension,
        )
    })?;
    Ok(SceneEditCandidate {
        scene: built.scene,
        origin: built.origin,
        evidence,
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
    fn resolved_request_keeps_the_exact_same_generation_source_borrow() {
        let factory = test_factory();
        let account = test_account(&factory, 1_024);
        let first = build_populated_spatial_scene(account, &AtomicU64::new(1));
        let second_factory = test_factory();
        let second =
            build_populated_spatial_scene(test_account(&second_factory, 1_024), &AtomicU64::new(1));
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
        assert_eq!(factory.snapshot().live_accounts(), 0);
        assert_eq!(second_factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn explicit_source_assumptions_are_a_changed_declaration_with_a_fixed_options_digest() {
        let factory = test_factory();
        let account = test_account(&factory, 1_024);
        let source = build_single_trs_scene(account, &AtomicU64::new(1));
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
        drop(source.report);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }

    #[test]
    fn numeric_conversion_admits_camera_frames_and_winding_only_preserves_values() {
        let factory = test_factory();
        let account = test_account(&factory, 1_024);
        let source = build_populated_spatial_scene(account, &AtomicU64::new(1));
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
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}
