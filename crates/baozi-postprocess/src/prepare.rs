//! Triangle preparation: lowering, normals, tangents, and one direct completion.

#[cfg(test)]
mod cancellation_tests;
#[cfg(test)]
pub(crate) mod cleanup_tests;
mod input;
mod lean;
mod options;
mod report;

pub use options::{
    NormalOrientation, PostProcessBudgets, TangentPolicy, TriangleLowering,
    TrianglePreparationOptions,
};
pub use report::{GeometryFieldEffects, GeometryPreparationReport};

use crate::operation::runtime::REJECTION_CODE;
use crate::scene_edit::{
    EditCause, EditFailure, EditTerminal, PreparedEdit, build_changed, finish_changed,
    reject_operation,
};
use crate::{
    PostProcessControl, PostProcessDimension, PostProcessReport, PostProcessResourceEvidence,
    PostProcessRunError,
};
use baozi_core::__scene_integration::integration::SceneGeometrySelectionEvidence;
use baozi_core::{PrimitiveId, TopologyKind, ValidatedScene};

/// Prepare a generation-qualified selection atomically with explicit policies and limits.
/// Source positions and retained attributes are borrowed only during bounded preparation.
/// Requested handles are resolved in caller order; the first failed lookup is reported before
/// duplicate-target or topology checks. Successfully resolved targets are processed in canonical
/// Scene mesh/primitive order, independently of the caller's order.
/// A changed success commits the changed domains once; unchanged success and every returned error
/// preserve the caller's original Scene. The report owns final-generation target IDs and evidence.
#[allow(clippy::result_large_err)]
#[inline(always)]
pub fn prepare_triangles(
    input: &mut ValidatedScene,
    targets: &[PrimitiveId],
    options: TrianglePreparationOptions,
    control: PostProcessControl,
) -> Result<PostProcessReport, PostProcessRunError> {
    #[cfg(feature = "tracing")]
    let _span = tracing::info_span!("baozi.postprocess.prepare_triangles").entered();
    run(
        input,
        Selection::Explicit(targets),
        options,
        control,
        Invocation::Preparation,
    )
}

/// Prepare every surface primitive atomically in canonical Scene mesh/primitive order.
/// Points and lines retain their topology and all authored fields, including normals and tangents.
/// No target IDs are collected or resolved. Surfaces use the same policies and single transaction
/// as [`prepare_triangles`]. A changed report summarizes field writes and lends remaps for
/// topology lowering. Empty and non-surface Scenes finish unchanged.
/// The topology summary also finishes list-only Scenes unchanged when normals are not requested
/// and tangents are preserved. These unchanged requests perform no discovery actions or allocation,
/// while retaining initial and final control checks.
/// Any returned error preserves the caller's original Scene and generation.
#[allow(clippy::result_large_err)]
#[inline(always)]
pub fn prepare_scene_triangles(
    input: &mut ValidatedScene,
    options: TrianglePreparationOptions,
    control: PostProcessControl,
) -> Result<PostProcessReport, PostProcessRunError> {
    #[cfg(feature = "tracing")]
    let _span = tracing::info_span!("baozi.postprocess.prepare_scene_triangles").entered();
    run(
        input,
        Selection::Scene,
        options,
        control,
        Invocation::Preparation,
    )
}

#[derive(Clone, Copy)]
pub(crate) enum Selection<'targets> {
    Explicit(&'targets [PrimitiveId]),
    Scene,
}

impl Selection<'_> {
    fn prepares(
        self,
        topology: TopologyKind,
        lowering: TriangleLowering,
    ) -> Result<bool, PreparationCause> {
        if matches!(self, Self::Scene)
            && matches!(
                topology,
                TopologyKind::Points
                    | TopologyKind::LineList
                    | TopologyKind::LineStrip
                    | TopologyKind::LineLoop
            )
        {
            return Ok(false);
        }
        if !matches!(
            topology,
            TopologyKind::TriangleList
                | TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan
                | TopologyKind::Polygons
        ) || lowering == TriangleLowering::Preserve && topology != TopologyKind::TriangleList
        {
            return Err(PreparationCause::UnsupportedTopology(topology));
        }
        Ok(true)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Invocation {
    Preparation,
    Triangulation(PrimitiveId),
    Normals(PrimitiveId, crate::NormalOptions),
    Tangents(PrimitiveId, crate::TangentOptions),
}

/// Typed preparation causes also retain the existing single-operation numeric vocabulary.
#[derive(Debug, thiserror::Error)]
pub enum PreparationCause {
    #[error("the target primitive could not be looked up: {0}")]
    Target(#[source] baozi_core::SceneLookupError),
    #[error("the selected primitive appears more than once")]
    DuplicateTarget,
    #[error("the selected primitive has unsupported topology: {0:?}")]
    UnsupportedTopology(baozi_core::TopologyKind),
    #[error("the Scene front-face declaration is unknown; an explicit assumption is required")]
    UnknownFrontFace,
    #[error("preserving a tangent invalidated by normal replacement requires an explicit policy")]
    InvalidatedTangent,
    #[error("triangle preparation failed: {0}")]
    Triangulation(#[source] crate::TriangulationCause),
    #[error("normal preparation failed: {0}")]
    Normal(#[source] crate::NormalCause),
    #[error("tangent preparation failed: {0}")]
    Tangent(#[source] crate::TangentCause),
    #[error("operation control stopped final publication")]
    FinalControl,
    #[error("preparation was rejected by the canonical transaction; detail unavailable")]
    Transaction,
    #[error("Scene-edit {resource} value {actual} exceeds limit {maximum} ({unit})")]
    Limit {
        resource: &'static str,
        unit: crate::SceneEditLimitUnit,
        actual: u64,
        maximum: u64,
    },
    #[error("the Scene edit target is not valid for the input generation")]
    CompileInvalidTarget,
    #[error("the validated Scene semantic view could not be read")]
    CompileSemanticRead,
    #[error("the validated Scene cannot support the requested edit")]
    CompileInvalidSource,
    #[error("the geometry edit could not publish its final generation; detail unavailable")]
    Publication,
    #[error("geometry edit publication failed: {class:?}, code {code}; further detail unavailable")]
    PublicationRejected {
        class: baozi_operation::StorePreparationFailureClass,
        code: u32,
    },
    #[error("Scene generation admission was exhausted (code {code})")]
    GenerationExhausted { code: u32 },
    #[error("scene conversion cannot preserve a present semantic: {0}")]
    Space(#[source] crate::SpaceConversionIssue),
    #[error("source conventions cannot define the conversion: {0}")]
    SourceSpace(#[source] baozi_core::SourceSpaceError),
    #[error("preparation would invalidate authored {0:?} morph deltas")]
    MorphDependency(baozi_core::MorphDeltaSemantic),
    #[error("preparation would narrow the {0:?} dependency")]
    PrecisionLoss(baozi_core::AttributeSemanticKind),
    #[error("preparation was interrupted: {0}")]
    Runtime(#[source] baozi_operation::StoreRuntimeError<PostProcessDimension>),
    #[error("preparation stopped: {0}")]
    Control(#[source] crate::PostProcessControlCause),
}

pub struct PreparationFailure {
    cause: PreparationCause,
    resources: Option<PostProcessResourceEvidence>,
}
impl PreparationFailure {
    pub const fn cause(&self) -> &PreparationCause {
        &self.cause
    }
    pub const fn resources(&self) -> Option<&PostProcessResourceEvidence> {
        self.resources.as_ref()
    }
}
impl std::fmt::Debug for PreparationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparationFailure")
            .field("cause", &self.cause)
            .field("resources", &self.resources)
            .finish_non_exhaustive()
    }
}
impl std::fmt::Display for PreparationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.cause.fmt(f)
    }
}
impl std::error::Error for PreparationFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}
impl From<baozi_operation::StoreRuntimeError<PostProcessDimension>> for PreparationCause {
    fn from(e: baozi_operation::StoreRuntimeError<PostProcessDimension>) -> Self {
        match e {
            baozi_operation::StoreRuntimeError::Control(c) => {
                Self::Control(crate::error::project_control_cause(c))
            }
            e => Self::Runtime(e),
        }
    }
}
impl From<crate::scene_edit::EditSemanticFailure> for PreparationFailure {
    fn from(e: crate::scene_edit::EditSemanticFailure) -> Self {
        let cause = match e.cause {
            EditCause::Runtime { source } => source.into(),
            EditCause::Control { cause } => PreparationCause::Control(cause),
            EditCause::FinalControl => PreparationCause::FinalControl,
            EditCause::TangentDependency => PreparationCause::InvalidatedTangent,
            EditCause::Limit {
                resource,
                unit,
                actual,
                maximum,
            } => PreparationCause::Limit {
                resource,
                unit,
                actual,
                maximum,
            },
            EditCause::CompileInvalidTarget => PreparationCause::CompileInvalidTarget,
            EditCause::CompileSemanticRead => PreparationCause::CompileSemanticRead,
            EditCause::CompileInvalidSource => PreparationCause::CompileInvalidSource,
            EditCause::MorphDependency { semantic } => PreparationCause::MorphDependency(semantic),
            EditCause::PrecisionLoss { semantic } => PreparationCause::PrecisionLoss(semantic),
            EditCause::SpaceIssue { issue } => PreparationCause::Space(issue),
            EditCause::SourceSpace { source } => PreparationCause::SourceSpace(source),
            EditCause::Publication => PreparationCause::Publication,
            EditCause::PublicationRejected { class, code } => {
                PreparationCause::PublicationRejected { class, code }
            }
            EditCause::GenerationExhausted { code } => {
                PreparationCause::GenerationExhausted { code }
            }
        };
        Self {
            cause,
            resources: e.resources,
        }
    }
}

#[allow(clippy::result_large_err)]
#[inline(always)]
pub(crate) fn run(
    input: &mut ValidatedScene,
    selection: Selection<'_>,
    options: TrianglePreparationOptions,
    control: PostProcessControl,
    invocation: Invocation,
) -> Result<PostProcessReport, PostProcessRunError> {
    let (prepared, runtime_options, source_generation, prefix) = {
        let scene = &*input;
        let mut host = lean::Host::new(control.into_runtime(), options.budgets.max_work_actions);
        let inspected = host.inspect(scene, selection, options);
        let (control, prefix) = host.into_parts();
        #[cfg(test)]
        cleanup_tests::record(cleanup_tests::Event::PreparationPrefix {
            attempted: prefix.attempted_work_actions(),
            consumed: prefix.consumed_work_actions(),
        });
        match inspected {
            Ok(Some(discovery)) => {
                let source_generation = scene.generation();
                let mut options = options;
                options.budgets.max_work_actions -= prefix.attempted_work_actions();
                let prepared = prepare_unbound(scene, discovery, selection, options, control);
                (prepared, options, source_generation, prefix)
            }
            result => {
                #[cfg(test)]
                if result.is_ok() {
                    cleanup_tests::preparation_returned(None);
                }
                let closed = control.finish_read_only(
                    result
                        .is_ok()
                        .then(crate::operation::runtime::final_progress),
                );
                let cause = match (result, closed) {
                    (_, Err(cause)) => Some(
                        if matches!(
                            cause,
                            baozi_operation::ControlCause::Cancelled {
                                origin: baozi_operation::CancellationOrigin::Observer
                            }
                        ) {
                            PreparationCause::FinalControl
                        } else {
                            baozi_operation::StoreRuntimeError::Control(cause).into()
                        },
                    ),
                    (Err(cause), Ok(())) => Some(cause),
                    (Ok(_), Ok(())) => None,
                };
                if let Some(cause) = cause {
                    return Err(failure(
                        PreparationFailure {
                            cause,
                            resources: Some(prefix),
                        },
                        invocation,
                    ));
                }
                let generation = scene.generation();
                let report = report_for(invocation, options, generation, generation, prefix, None);
                return Ok(report);
            }
        }
    };
    run_prepared(
        input,
        prepared,
        runtime_options,
        options,
        invocation,
        source_generation,
        prefix,
    )
}

#[allow(clippy::result_large_err)]
fn prepare_unbound<'scene, I: Iterator<Item = baozi_core::PrimitiveRef<'scene>> + Clone>(
    scene: &'scene ValidatedScene,
    discovery: lean::Discovery<'scene, '_, I>,
    selection: Selection<'_>,
    options: TrianglePreparationOptions,
    control: crate::operation::RuntimePostProcessControl,
) -> Result<OwnedPreparation, crate::operation::runtime::EditInvocationError> {
    let plan = match crate::operation::runtime::plan_selected_runtime(options.budgets) {
        Ok(plan) => plan,
        Err(failure) => {
            drop(discovery);
            return Err(failure.finish_unstarted(control));
        }
    };
    let mut operation = match plan.start_operation(control) {
        Ok(operation) => operation,
        Err(failure) => {
            drop(discovery);
            return Err(failure);
        }
    };
    let prepared = operation.with_action_execution(|runtime| {
        let prepared = input::prepare(scene, discovery, selection, options, runtime)?;
        #[cfg(test)]
        cleanup_tests::preparation_returned(Some(&prepared));
        Ok::<_, PreparationCause>(prepared)
    });
    Ok((operation, prepared))
}

type OwnedPreparation = (
    crate::operation::runtime::DirectEditOperation,
    Result<crate::operation::runtime::ScratchVec<input::PreparedPrimitive>, PreparationCause>,
);

#[inline(never)]
#[allow(clippy::too_many_arguments, clippy::result_large_err)]
fn run_prepared(
    input: &mut ValidatedScene,
    prepared: Result<OwnedPreparation, crate::operation::runtime::EditInvocationError>,
    options: TrianglePreparationOptions,
    requested_options: TrianglePreparationOptions,
    invocation: Invocation,
    source_generation: baozi_core::SceneGenerationId,
    prefix: PostProcessResourceEvidence,
) -> Result<PostProcessReport, PostProcessRunError> {
    let (result, mut invocation_failure, body_cause) = {
        let mut invocation_error = None;
        let mut body_cause = None;
        let mut result = match prepared {
            Ok((operation, prepared)) => execute_prepared(
                input,
                operation,
                prepared,
                options,
                &mut invocation_error,
                &mut body_cause,
            ),
            Err(cause) => Err(EditFailure::invocation(cause, &mut invocation_error)),
        };
        let mut invocation_failure = None;
        match &mut result {
            Ok(EditTerminal::Unchanged { resources } | EditTerminal::Changed { resources, .. }) => {
                resources.prepend_preparation(&prefix);
            }
            Err(EditFailure::Semantic(error)) => match &mut error.resources {
                Some(resources) => resources.prepend_preparation(&prefix),
                None => error.resources = Some(prefix),
            },
            Err(EditFailure::Invocation) => {
                invocation_failure = Some(
                    invocation_error
                        .take()
                        .expect("the entry owns its original invocation error")
                        .with_preparation_resources(prefix),
                );
            }
        }
        (result, invocation_failure, body_cause)
    };
    finish_preparation(
        input,
        invocation,
        requested_options,
        source_generation,
        result,
        &mut invocation_failure,
        body_cause,
    )
}

#[allow(clippy::result_large_err)]
fn execute_prepared(
    source: &mut ValidatedScene,
    operation: crate::operation::runtime::DirectEditOperation,
    prepared: Result<
        crate::operation::runtime::ScratchVec<input::PreparedPrimitive>,
        PreparationCause,
    >,
    options: TrianglePreparationOptions,
    invocation_error: &mut Option<crate::operation::runtime::EditInvocationError>,
    body_cause: &mut Option<PreparationCause>,
) -> Result<EditTerminal<SceneGeometrySelectionEvidence>, EditFailure> {
    let mut transaction =
        crate::operation::runtime::DirectEditTransaction::from_operation(source, operation);
    let prepared = match prepared {
        Ok(prepared) => prepared,
        Err(cause) => {
            *body_cause = Some(cause);
            return crate::scene_edit::finish_read_only(
                transaction,
                Some(REJECTION_CODE),
                invocation_error,
            );
        }
    };
    let candidate = {
        let selection = transaction.with_action_execution(|_, runtime| {
            baozi_core::__scene_integration::integration::SceneGeometryPlanStorage::try_new(
                runtime,
                PostProcessDimension::ScratchBytes as usize,
                prepared
                    .values()
                    .iter()
                    .map(input::PreparedPrimitive::replacement),
            )
        });
        match selection {
            Ok(selection) => {
                #[cfg(test)]
                cleanup_tests::selection_ready(&prepared);
                Some(build_changed(
                    &mut transaction,
                    PreparedEdit {
                        selection,
                        limits: baozi_core::SceneValidationLimits::default()
                            .with_max_work(options.budgets.max_work_actions)
                            .with_max_scratch_bytes(options.budgets.storage_bytes),
                    },
                ))
            }
            Err(cause) => {
                *body_cause = Some(cause.into());
                None
            }
        }
    };
    drop(prepared);
    let Some(candidate) = candidate else {
        return reject_operation(transaction, invocation_error);
    };
    finish_changed(
        candidate,
        transaction,
        invocation_error,
        |transaction, candidate| {
            transaction.complete_geometry(candidate, crate::operation::runtime::final_progress())
        },
    )
}

// Build the public result after materialization releases its nested stack frames.
#[expect(
    clippy::result_large_err,
    reason = "the public error owns its original invocation failure without allocating"
)]
fn finish_preparation(
    input: &mut ValidatedScene,
    invocation: Invocation,
    options: TrianglePreparationOptions,
    source_generation: baozi_core::SceneGenerationId,
    result: Result<EditTerminal<SceneGeometrySelectionEvidence>, EditFailure>,
    invocation_failure: &mut Option<crate::PostProcessInvocationFailure>,
    body_cause: Option<PreparationCause>,
) -> Result<PostProcessReport, PostProcessRunError> {
    match result {
        Ok(EditTerminal::Unchanged { resources }) => {
            let report = report_for(
                invocation,
                options,
                source_generation,
                source_generation,
                resources,
                None,
            );
            Ok(report)
        }
        Ok(EditTerminal::Changed {
            evidence,
            resources,
        }) => {
            let report = report_for(
                invocation,
                options,
                source_generation,
                input.generation(),
                resources,
                Some(evidence),
            );
            Ok(report)
        }
        Err(EditFailure::Invocation) => Err(PostProcessRunError::Invocation {
            failure: invocation_failure
                .take()
                .expect("the entry owns its original invocation failure and preparation"),
        }),
        Err(EditFailure::Semantic(error)) => {
            let mut error = PreparationFailure::from(error);
            if let Some(cause) = body_cause {
                error.cause = match error.cause {
                    PreparationCause::Transaction
                    | PreparationCause::Publication
                    | PreparationCause::PublicationRejected { .. } => cause,
                    PreparationCause::FinalControl => match cause {
                        cause @ PreparationCause::Control(_) => cause,
                        _ => PreparationCause::FinalControl,
                    },
                    cause => cause,
                };
            }
            Err(failure(error, invocation))
        }
    }
}

#[inline(always)]
fn report_for(
    invocation: Invocation,
    options: TrianglePreparationOptions,
    input_generation: baozi_core::SceneGenerationId,
    output_generation: baozi_core::SceneGenerationId,
    resources: PostProcessResourceEvidence,
    evidence: Option<baozi_core::__scene_integration::integration::SceneGeometrySelectionEvidence>,
) -> PostProcessReport {
    let operation = match invocation {
        Invocation::Preparation => crate::PostProcessOperation::PrepareTriangles {
            input_generation,
            options,
        },
        Invocation::Triangulation(target) => crate::PostProcessOperation::Triangulate { target },
        Invocation::Normals(target, options) => {
            crate::PostProcessOperation::GenerateNormals { target, options }
        }
        Invocation::Tangents(target, options) => {
            crate::PostProcessOperation::GenerateTangents { target, options }
        }
    };
    PostProcessReport::geometry(
        operation,
        output_generation,
        resources,
        evidence.map(GeometryPreparationReport::new),
    )
}

fn failure(e: PreparationFailure, invocation: Invocation) -> PostProcessRunError {
    use crate::{NormalCause as N, TangentCause as T, TriangulationCause as P};
    let PreparationFailure { cause, resources } = e;
    match invocation {
        Invocation::Preparation => PostProcessRunError::Preparation {
            failure: PreparationFailure { cause, resources },
        },
        Invocation::Normals(..) => {
            let c = match cause {
                PreparationCause::Normal(c) => c,
                PreparationCause::Tangent(crate::TangentCause::MultipleTangentFields) => {
                    N::MultipleTangentFields
                }
                PreparationCause::Tangent(cause) => N::Tangent { cause },
                PreparationCause::FinalControl => N::FinalControl,
                PreparationCause::Target(source) => N::Target { source },
                PreparationCause::UnsupportedTopology(_) => N::UnsupportedTopology,
                PreparationCause::InvalidatedTangent => N::TangentsRequireRemoval,
                PreparationCause::MorphDependency(semantic) => N::MorphDeltas { semantic },
                PreparationCause::PrecisionLoss(semantic) => N::PrecisionLoss { semantic },
                PreparationCause::Runtime(source) => source.into(),
                PreparationCause::Control(cause) => N::Control { cause },
                PreparationCause::Limit {
                    resource,
                    unit,
                    actual,
                    maximum,
                } => N::Limit {
                    resource,
                    unit,
                    actual,
                    maximum,
                },
                PreparationCause::CompileInvalidTarget => N::CompileInvalidTarget,
                PreparationCause::CompileSemanticRead => N::CompileSemanticRead,
                PreparationCause::CompileInvalidSource => N::CompileInvalidSource,
                PreparationCause::Publication => N::Publication,
                PreparationCause::PublicationRejected { class, code } => {
                    N::PublicationRejected { class, code }
                }
                PreparationCause::GenerationExhausted { code } => N::GenerationExhausted { code },
                PreparationCause::Space(issue) => N::Space { issue },
                PreparationCause::SourceSpace(source) => N::SourceSpace { source },
                _ => N::CoreRejected,
            };
            PostProcessRunError::Normals {
                failure: match resources {
                    Some(r) => crate::NormalFailure::terminal(c, r),
                    None => crate::NormalFailure::new(c),
                },
            }
        }
        Invocation::Tangents(..) => {
            let c = match cause {
                PreparationCause::Tangent(c) => c,
                PreparationCause::FinalControl => T::FinalControl,
                PreparationCause::Target(source) => T::Target { source },
                PreparationCause::UnsupportedTopology(_) => T::UnsupportedTopology,
                PreparationCause::MorphDependency(semantic) => T::MorphDeltas { semantic },
                PreparationCause::PrecisionLoss(semantic) => T::PrecisionLoss { semantic },
                PreparationCause::InvalidatedTangent => T::TangentDependency,
                PreparationCause::Runtime(source) => source.into(),
                PreparationCause::Control(cause) => T::Control { cause },
                PreparationCause::Limit {
                    resource,
                    unit,
                    actual,
                    maximum,
                } => T::Limit {
                    resource,
                    unit,
                    actual,
                    maximum,
                },
                PreparationCause::CompileInvalidTarget => T::CompileInvalidTarget,
                PreparationCause::CompileSemanticRead => T::CompileSemanticRead,
                PreparationCause::CompileInvalidSource => T::CompileInvalidSource,
                PreparationCause::Publication => T::Publication,
                PreparationCause::PublicationRejected { class, code } => {
                    T::PublicationRejected { class, code }
                }
                PreparationCause::GenerationExhausted { code } => T::GenerationExhausted { code },
                PreparationCause::Space(issue) => T::Space { issue },
                PreparationCause::SourceSpace(source) => T::SourceSpace { source },
                _ => T::CoreRejected,
            };
            PostProcessRunError::Tangents {
                failure: match resources {
                    Some(r) => crate::TangentFailure::terminal(c, r),
                    None => crate::TangentFailure::new(c),
                },
            }
        }
        Invocation::Triangulation(_) => {
            let c = match cause {
                PreparationCause::Triangulation(c) => c,
                PreparationCause::FinalControl => P::FinalControl,
                PreparationCause::Target(source) => P::Target { source },
                PreparationCause::UnsupportedTopology(topology) => {
                    P::UnsupportedTopology { topology }
                }
                PreparationCause::Runtime(source) => source.into(),
                PreparationCause::Control(cause) => P::Control { cause },
                PreparationCause::MorphDependency(semantic) => P::MorphDependency { semantic },
                PreparationCause::PrecisionLoss(semantic) => P::PrecisionLoss { semantic },
                PreparationCause::InvalidatedTangent => P::TangentDependency,
                PreparationCause::Limit {
                    resource,
                    unit,
                    actual,
                    maximum,
                } => P::Limit {
                    resource,
                    unit,
                    actual,
                    maximum,
                },
                PreparationCause::CompileInvalidTarget => P::CompileInvalidTarget,
                PreparationCause::CompileSemanticRead => P::CompileSemanticRead,
                PreparationCause::CompileInvalidSource => P::CompileInvalidSource,
                PreparationCause::Publication => P::Publication,
                PreparationCause::PublicationRejected { class, code } => {
                    P::PublicationRejected { class, code }
                }
                PreparationCause::GenerationExhausted { code } => P::GenerationExhausted { code },
                PreparationCause::Space(issue) => P::Space { issue },
                PreparationCause::SourceSpace(source) => P::SourceSpace { source },
                _ => P::CoreRejected,
            };
            PostProcessRunError::Triangulation {
                failure: match resources {
                    Some(r) => crate::TriangulationFailure::terminal(c, r),
                    None => crate::TriangulationFailure::new(c),
                },
            }
        }
    }
}

#[cfg(test)]
mod work_budget_tests {
    use super::*;

    #[test]
    fn default_work_and_storage_budgets_admit_empty_selection() {
        let mut scene = crate::test_fixtures::canonical_triangle_scene();
        let generation = scene.generation();
        let result = prepare_triangles(
            &mut scene,
            &[],
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
        .unwrap();
        assert_eq!(scene.generation(), generation);
        assert_eq!(
            result.disposition(),
            crate::PostProcessRunDisposition::Unchanged
        );
    }

    #[test]
    fn default_work_and_storage_budgets_publish_the_actual_quad_evidence() {
        for whole_scene in [false, true] {
            let mut scene = crate::test_fixtures::canonical_quad_scene();
            let target = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            let generation = scene.generation();
            let result = if whole_scene {
                prepare_scene_triangles(
                    &mut scene,
                    TrianglePreparationOptions::default(),
                    PostProcessControl::default(),
                )
            } else {
                prepare_triangles(
                    &mut scene,
                    &[target],
                    TrianglePreparationOptions::default(),
                    PostProcessControl::default(),
                )
            }
            .unwrap();
            assert_ne!(scene.generation(), generation);
            assert_eq!(
                result.disposition(),
                crate::PostProcessRunDisposition::Changed
            );
            let geometry = crate::test_fixtures::geometry(&result);
            assert_eq!(geometry.selected_target_count(), 1);
            assert_eq!(geometry.field_effects(), GeometryFieldEffects::default());
            assert_eq!(geometry.remaps().len(), 1);
            let remap = geometry.remaps().next().unwrap();
            assert_eq!(remap.input_target(), target);
            assert_eq!(
                remap.output_target(),
                geometry.resolve_primitive(&scene, target).unwrap().id()
            );
            let resources = result.resources();
            assert!(
                resources.attempted_work_actions()
                    <= PostProcessBudgets::default().max_work_actions
            );
            assert!(resources.consumed_work_actions() <= resources.attempted_work_actions());
        }
    }

    #[test]
    fn quad_evidence_uses_the_exact_real_work_budget_without_a_terminal_reserve() {
        let mut baseline = crate::test_fixtures::canonical_quad_scene();
        let target = baseline
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let report = prepare_triangles(
            &mut baseline,
            &[target],
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
        .unwrap();
        let completed_work = report.resources().consumed_work_actions();
        assert_eq!(report.resources().attempted_work_actions(), completed_work);
        let exact_budget = completed_work;

        for maximum in [exact_budget, exact_budget - 1] {
            let (mut scene, import) = crate::test_fixtures::canonical_quad_import().into_parts();
            let target = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            let generation = scene.generation();
            let result = prepare_triangles(
                &mut scene,
                &[target],
                TrianglePreparationOptions {
                    budgets: PostProcessBudgets {
                        max_work_actions: maximum,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                PostProcessControl::default(),
            );
            if maximum == exact_budget {
                let actual = result.expect("the exact total of real work actions must fit");
                assert_eq!(
                    actual.disposition(),
                    crate::PostProcessRunDisposition::Changed
                );
                assert_ne!(scene.generation(), generation);
                assert!(actual.matches_scene(&scene));
                assert_eq!(actual.resources().attempted_work_actions(), completed_work);
                assert_eq!(actual.resources().consumed_work_actions(), completed_work);
                let expected = crate::test_fixtures::geometry(&report)
                    .remaps()
                    .next()
                    .unwrap();
                let actual = crate::test_fixtures::geometry(&actual)
                    .remaps()
                    .next()
                    .unwrap();
                assert_eq!(
                    actual.source_corner_origins(),
                    expected.source_corner_origins()
                );
                assert_eq!(actual.source_face_triangle_offsets(), &[0, 2]);
            } else {
                let PostProcessRunError::Preparation { failure } =
                    result.expect_err("one fewer ordinary work action must reject")
                else {
                    panic!("the exact boundary must retain its preparation failure")
                };
                assert_eq!(scene.generation(), generation);
                assert!(import.matches_scene(&scene));
                let PreparationCause::Runtime(baozi_operation::StoreRuntimeError::Ledger(
                    baozi_operation::LedgerCause::LimitExceeded {
                        class: baozi_operation::CounterClass::Attempted,
                        dimension,
                        value,
                        limit,
                    },
                )) = failure.cause()
                else {
                    panic!("one fewer work action must retain the actual ledger cause: {failure:?}")
                };
                assert_eq!(*value, limit + 1);
                let resources = failure.resources().unwrap();
                assert_eq!(*dimension, PostProcessDimension::Work);
                assert_eq!(resources.consumed_work_actions(), maximum);
                assert_eq!(resources.attempted_work_actions(), maximum + 1);
                assert!(std::error::Error::source(failure.cause()).is_some());
            }
        }
    }

    #[test]
    fn small_admitted_work_budget_returns_the_input_with_terminal_evidence() {
        let (mut scene, import) = crate::test_fixtures::canonical_quad_import().into_parts();
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let generation = scene.generation();
        let options = TrianglePreparationOptions {
            budgets: PostProcessBudgets {
                max_work_actions: 6,
                ..Default::default()
            },
            ..Default::default()
        };
        let failure = prepare_triangles(
            &mut scene,
            &[target],
            options,
            PostProcessControl::default(),
        )
        .unwrap_err();
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        let PostProcessRunError::Preparation { failure } = &failure else {
            panic!("selected preparation failure")
        };
        let PreparationCause::Triangulation(crate::TriangulationCause::Runtime {
            source:
                baozi_operation::StoreRuntimeError::Ledger(
                    baozi_operation::LedgerCause::LimitExceeded {
                        class: baozi_operation::CounterClass::Attempted,
                        dimension,
                        value,
                        limit,
                    },
                ),
        }) = failure.cause()
        else {
            panic!("the actual denied work admission must remain typed: {failure:?}")
        };
        assert_eq!(*value, limit + 1);
        // Lookup and effect discovery completed two actions before this canonical budget.
        assert_eq!(*limit, 4);
        let resources = failure
            .resources()
            .expect("qualified completion retains the actual resource usage");
        assert_eq!(*dimension, PostProcessDimension::Work);
        assert!(std::error::Error::source(failure.cause()).is_some());
        assert_eq!(resources.attempted_work_actions(), 7);
        assert_eq!(resources.consumed_work_actions(), 6);
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;

    #[test]
    fn known_limits_survive_preparation_and_direct_operation_boundaries() {
        for operation in 0..4 {
            let (mut scene, import) = crate::test_fixtures::canonical_quad_import().into_parts();
            let generation = scene.generation();
            let target = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            let invocation = match operation {
                0 => Invocation::Preparation,
                1 => Invocation::Triangulation(target),
                2 => Invocation::Normals(target, crate::NormalOptions::default()),
                _ => Invocation::Tangents(
                    target,
                    crate::TangentOptions::new(
                        baozi_core::AttributeDomain::Corner,
                        0,
                        baozi_core::AttributeDomain::Vertex,
                    ),
                ),
            };
            let failure = finish_preparation(
                &mut scene,
                invocation,
                TrianglePreparationOptions::default(),
                generation,
                Err(EditFailure::Semantic(
                    crate::scene_edit::EditSemanticFailure {
                        cause: EditCause::Limit {
                            resource: "central validation work",
                            unit: crate::SceneEditLimitUnit::WorkActions,
                            actual: 101,
                            maximum: 100,
                        },
                        resources: None,
                    },
                )),
                &mut None,
                None,
            )
            .unwrap_err();
            assert_eq!(scene.generation(), generation);
            assert!(import.matches_scene(&scene));
            let message = match &failure {
                PostProcessRunError::Preparation { failure } => {
                    assert!(matches!(
                        failure.cause(),
                        PreparationCause::Limit {
                            unit: crate::SceneEditLimitUnit::WorkActions,
                            actual: 101,
                            maximum: 100,
                            ..
                        }
                    ));
                    assert!(failure.resources().is_none());
                    failure.to_string()
                }
                PostProcessRunError::Triangulation { failure } => {
                    assert!(matches!(
                        failure.cause(),
                        crate::TriangulationCause::Limit {
                            unit: crate::SceneEditLimitUnit::WorkActions,
                            actual: 101,
                            maximum: 100,
                            ..
                        }
                    ));
                    assert!(failure.resources().is_none());
                    failure.to_string()
                }
                PostProcessRunError::Normals { failure } => {
                    assert!(matches!(
                        failure.cause(),
                        crate::NormalCause::Limit {
                            unit: crate::SceneEditLimitUnit::WorkActions,
                            actual: 101,
                            maximum: 100,
                            ..
                        }
                    ));
                    assert!(failure.resources().is_none());
                    failure.to_string()
                }
                PostProcessRunError::Tangents { failure } => {
                    assert!(matches!(
                        failure.cause(),
                        crate::TangentCause::Limit {
                            unit: crate::SceneEditLimitUnit::WorkActions,
                            actual: 101,
                            maximum: 100,
                            ..
                        }
                    ));
                    assert!(failure.resources().is_none());
                    failure.to_string()
                }
                other => panic!("the selected operation must retain its own failure: {other:?}"),
            };
            assert_eq!(
                message,
                "Scene-edit central validation work value 101 exceeds limit 100 (work actions)"
            );
        }
    }

    #[test]
    fn publication_facts_and_generation_exhaustion_remain_distinct() {
        let failure = PreparationFailure::from(crate::scene_edit::EditSemanticFailure {
            cause: EditCause::PublicationRejected {
                class: baozi_operation::StorePreparationFailureClass::Ledger,
                code: 17,
            },
            resources: None,
        });
        assert!(matches!(
            failure.cause(),
            PreparationCause::PublicationRejected {
                class: baozi_operation::StorePreparationFailureClass::Ledger,
                code: 17,
            }
        ));
        assert!(
            failure
                .to_string()
                .contains("Ledger, code 17; further detail unavailable")
        );
        let failure = PreparationFailure::from(crate::scene_edit::EditSemanticFailure {
            cause: EditCause::GenerationExhausted { code: 23 },
            resources: None,
        });
        assert!(matches!(
            failure.cause(),
            PreparationCause::GenerationExhausted { code: 23 }
        ));
        assert_eq!(
            failure.to_string(),
            "Scene generation admission was exhausted (code 23)"
        );
    }
}
