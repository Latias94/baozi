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
pub use report::{GeometryPreparationReport, PreparedPrimitiveReport};

use crate::operation::PostProcessLedgerPhase;
use crate::operation::runtime::{REJECTION_CODE, ScratchVec};
use crate::scene_edit::{
    EditCause, EditFailure, EditTerminal, PreparedEdit, build_changed, finish_changed,
    reject_operation,
};
use crate::{
    PostProcessControl, PostProcessDimension, PostProcessReport, PostProcessResourceEvidence,
    PostProcessRunError,
};
use baozi_core::__scene_integration::integration::{
    SceneEditEvidence, SceneGeometryReplacement, SceneTriangleOrigins,
};
use baozi_core::{PrimitiveId, TopologyKind, ValidatedScene};

/// Prepare a generation-qualified selection atomically with explicit policies and limits.
/// Source positions and all retained attributes remain borrowed until the one final transaction.
/// Requested handles are resolved in caller order; the first failed lookup is reported before
/// duplicate-target or topology checks. Successfully resolved targets are processed in canonical
/// Scene mesh/primitive order, independently of the caller's order.
/// A changed success replaces the root once; unchanged success and every returned error preserve
/// the caller's original Scene. The report owns the final-generation target IDs and evidence.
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
/// as [`prepare_triangles`]. A changed report includes every primitive's final-generation ID,
/// including retained points and lines. Empty and non-surface Scenes finish unchanged.
/// Their topology summary is checked in constant time between initial and final control,
/// without data-sized work or allocation.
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
    #[error("the Scene edit shape exceeded its checked bounds")]
    CompileSizeOverflow,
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
    fn new(cause: PreparationCause) -> Self {
        Self {
            cause,
            resources: None,
        }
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
            EditCause::CompileSizeOverflow => PreparationCause::CompileSizeOverflow,
            EditCause::MorphDependency { semantic } => PreparationCause::MorphDependency(semantic),
            EditCause::PrecisionLoss { semantic } => PreparationCause::PrecisionLoss(semantic),
            EditCause::SpaceIssue { issue } => PreparationCause::Space(issue),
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
    let mut host = lean::Host::new(control.into_runtime(), options.budgets.max_work_actions);
    let inspected = host.inspect(&*input, selection, options);
    let (control, prefix) = host.into_parts();
    #[cfg(test)]
    cleanup_tests::record(cleanup_tests::Event::PreparationPrefix {
        attempted: prefix.attempted_work_actions(),
        consumed: prefix.consumed_work_actions(),
    });
    match inspected {
        Ok(true) => run_canonical(input, selection, options, control, invocation, prefix),
        result => {
            #[cfg(test)]
            if result.is_ok() {
                cleanup_tests::preparation_returned(&input::PreparedSelection::Unchanged);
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
            let generation = input.generation();
            let report = report_for(invocation, options, generation, generation, prefix, None);
            Ok(report)
        }
    }
}

#[inline(never)]
#[allow(clippy::result_large_err)]
fn run_canonical(
    input: &mut ValidatedScene,
    selection: Selection<'_>,
    mut options: TrianglePreparationOptions,
    control: crate::operation::RuntimePostProcessControl,
    invocation: Invocation,
    prefix: PostProcessResourceEvidence,
) -> Result<PostProcessReport, PostProcessRunError> {
    let requested_options = options;
    options.budgets.max_work_actions -= prefix.attempted_work_actions();
    let plan = match crate::operation::runtime::plan_selected_runtime(options.budgets) {
        Ok(plan) => plan,
        Err(failure) => {
            return Err(PostProcessRunError::Invocation {
                failure: failure
                    .finish_unstarted(control)
                    .with_preparation_resources(prefix),
            });
        }
    };
    let source_generation = input.generation();
    let (result, mut invocation_failure, body_cause) = {
        let mut invocation_error = None;
        let mut body_cause = None;
        let mut result = execute_selected(
            input,
            selection,
            options,
            control,
            plan,
            &mut invocation_error,
            &mut body_cause,
        );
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

#[allow(clippy::too_many_arguments, clippy::result_large_err)]
fn execute_selected(
    source: &ValidatedScene,
    selection: Selection<'_>,
    options: TrianglePreparationOptions,
    control: crate::operation::RuntimePostProcessControl,
    plan: crate::operation::runtime::RuntimePlan,
    invocation_error: &mut Option<crate::operation::runtime::EditInvocationError>,
    body_cause: &mut Option<PreparationCause>,
) -> Result<EditTerminal, EditFailure> {
    let mut operation = match plan.start(source, control) {
        Ok(operation) => operation,
        Err(cause) => return Err(EditFailure::invocation(cause, invocation_error)),
    };
    let prepared = operation.with_action_execution(|runtime| {
        let prepared = input::prepare(source, selection, options, runtime)?;
        #[cfg(test)]
        cleanup_tests::preparation_returned(&prepared);
        Ok::<_, PreparationCause>(prepared)
    });
    let prepared = match prepared {
        Ok(input::PreparedSelection::Prepared(prepared)) => prepared,
        result => {
            let requested = match result {
                Ok(input::PreparedSelection::Unchanged) => None,
                Err(cause) => {
                    *body_cause = Some(cause);
                    Some(REJECTION_CODE)
                }
                Ok(input::PreparedSelection::Prepared(_)) => unreachable!(),
            };
            return crate::scene_edit::finish_read_only(operation, requested, invocation_error);
        }
    };
    let mut replacements = match operation
        .with_action_execution(|runtime| ScratchVec::new(runtime, prepared.values().len()))
    {
        Ok(replacements) => replacements,
        Err(cause) => {
            drop(prepared);
            *body_cause = Some(cause.into());
            return reject_operation(operation, invocation_error);
        }
    };
    let append_result = operation.with_action_execution(|runtime| {
        for p in prepared.values() {
            let mut edit = SceneGeometryReplacement::new(p.target);
            edit.origins = p.origins.as_ref().map(|o| SceneTriangleOrigins {
                triangles: o.triangles.values(),
                face_offsets: o.face_offsets.values(),
            });
            edit.normals = p.normals.as_ref().map(|n| n.values());
            edit.tangents = p.tangents.as_ref().map(|t| t.values());
            edit.remove_tangents = p.remove_tangents;
            edit.smooth = p.smooth;
            edit.normal_domain = p.normal_domain;
            edit.uv_set = p.uv_set;
            edit.uv_domain = p.uv_domain;
            crate::operation::runtime::run_unit(runtime, || {
                replacements.values_mut().push(edit);
            })?;
        }
        Ok::<_, baozi_operation::StoreRuntimeError<PostProcessDimension>>(())
    });
    if let Err(cause) = append_result {
        drop(replacements);
        drop(prepared);
        *body_cause = Some(cause.into());
        return reject_operation(operation, invocation_error);
    }
    let mappings = match operation.with_action_execution(|runtime| {
        baozi_core::__scene_integration::integration::SceneGeometryPlanStorage::try_new(
            runtime,
            PostProcessLedgerPhase::Planning,
            PostProcessDimension::ScratchBytes,
            replacements.values().len(),
        )
    }) {
        Ok(mappings) => mappings,
        Err(cause) => {
            drop(replacements);
            drop(prepared);
            *body_cause = Some(cause.into());
            return reject_operation(operation, invocation_error);
        }
    };
    #[cfg(test)]
    cleanup_tests::selection_ready(&prepared, replacements.values());
    let candidate = build_changed(
        source,
        &mut operation,
        PreparedEdit::Selection {
            replacements: replacements.values(),
            mappings,
            digest: options.digest(),
            limits: baozi_core::SceneValidationLimits::default()
                .with_max_work(options.budgets.max_work_actions)
                .with_max_scratch_bytes(options.budgets.storage_bytes)
                .with_max_canonical_bytes(options.budgets.storage_bytes),
        },
    );
    drop(replacements);
    drop(prepared);
    finish_changed(candidate, operation, invocation_error)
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
    result: Result<EditTerminal, EditFailure>,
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
            mut scene,
            evidence: SceneEditEvidence::Selection(evidence),
            resources,
        }) => {
            let report = report_for(
                invocation,
                options,
                source_generation,
                scene.generation(),
                resources,
                Some(evidence),
            );
            std::mem::swap(input, &mut scene);
            drop(scene);
            Ok(report)
        }
        Ok(_) => Err(failure(
            PreparationFailure::new(PreparationCause::Transaction),
            invocation,
        )),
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
    match invocation {
        Invocation::Preparation => PostProcessReport::preparation(
            input_generation,
            options,
            output_generation,
            resources,
            evidence.map(GeometryPreparationReport::new),
        ),
        Invocation::Triangulation(target) => PostProcessReport::triangulation(
            target,
            output_generation,
            resources,
            evidence.map(crate::TriangulationRemap::selected),
        ),
        Invocation::Normals(target, options) => match evidence {
            Some(evidence)
                if evidence
                    .target(0)
                    .is_some_and(|t| t.normal_attribute_index().is_some()) =>
            {
                PostProcessReport::normals(
                    target,
                    options,
                    output_generation,
                    resources,
                    Some(crate::NormalGenerationReport::selected(evidence)),
                )
            }
            Some(evidence) => PostProcessReport::normal_preparation(
                target,
                options,
                output_generation,
                resources,
                GeometryPreparationReport::new(evidence),
            ),
            None => PostProcessReport::normals(target, options, output_generation, resources, None),
        },
        Invocation::Tangents(target, options) => PostProcessReport::tangents(
            target,
            options,
            output_generation,
            resources,
            evidence.map(crate::TangentGenerationReport::selected),
        ),
    }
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
                PreparationCause::CompileSizeOverflow => N::CompileSizeOverflow,
                PreparationCause::Publication => N::Publication,
                PreparationCause::PublicationRejected { class, code } => {
                    N::PublicationRejected { class, code }
                }
                PreparationCause::GenerationExhausted { code } => N::GenerationExhausted { code },
                PreparationCause::Space(issue) => N::Space { issue },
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
                PreparationCause::CompileSizeOverflow => T::CompileSizeOverflow,
                PreparationCause::Publication => T::Publication,
                PreparationCause::PublicationRejected { class, code } => {
                    T::PublicationRejected { class, code }
                }
                PreparationCause::GenerationExhausted { code } => T::GenerationExhausted { code },
                PreparationCause::Space(issue) => T::Space { issue },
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
                PreparationCause::CompileSizeOverflow => P::CompileSizeOverflow,
                PreparationCause::Publication => P::Publication,
                PreparationCause::PublicationRejected { class, code } => {
                    P::PublicationRejected { class, code }
                }
                PreparationCause::GenerationExhausted { code } => P::GenerationExhausted { code },
                PreparationCause::Space(issue) => P::Space { issue },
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
        assert_eq!(result.resources().current_live_bytes(), 0);
        assert_eq!(result.resources().active_reservations(), 0);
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
            assert_eq!(result.geometry_preparation().unwrap().len(), 1);
            let resources = result.resources();
            assert_eq!(resources.current_live_bytes(), 0);
            assert_eq!(resources.active_reservations(), 0);
            assert!(
                resources.attempted_work_actions()
                    <= PostProcessBudgets::default().max_work_actions
            );
            assert!(resources.consumed_work_actions() <= resources.attempted_work_actions());
            assert!(resources.published_outcome_evidence_members() > 0);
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
                assert_eq!(actual.resources().committed_scene_outputs(), 1);
                assert_eq!(actual.resources().published_outcome_evidence_members(), 3);
                let expected = report.geometry_preparation().unwrap().target(0).unwrap();
                let actual = actual.geometry_preparation().unwrap().target(0).unwrap();
                assert_eq!(
                    actual.source_corner_origins(),
                    expected.source_corner_origins()
                );
                assert_eq!(actual.source_face_triangle_offsets(), Some(&[0, 2][..]));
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
                assert_eq!(resources.committed_scene_outputs(), 0);
                assert_eq!(resources.published_outcome_evidence_members(), 0);
                assert_eq!(resources.current_live_bytes(), 0);
                assert_eq!(resources.active_reservations(), 0);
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
                max_work_actions: 10,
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
        let PreparationCause::Runtime(baozi_operation::StoreRuntimeError::Ledger(
            baozi_operation::LedgerCause::LimitExceeded {
                class: baozi_operation::CounterClass::Attempted,
                dimension,
                value,
                limit,
            },
        )) = failure.cause()
        else {
            panic!("the actual denied work admission must remain typed: {failure:?}")
        };
        assert_eq!(*value, limit + 1);
        // Lookup and effect discovery completed two actions before this canonical budget.
        assert_eq!(*limit, 8);
        let resources = failure
            .resources()
            .expect("startup admitted the actual terminal snapshot");
        assert_eq!(*dimension, PostProcessDimension::Work);
        assert!(std::error::Error::source(failure.cause()).is_some());
        assert_eq!(resources.attempted_work_actions(), 11);
        assert_eq!(resources.consumed_work_actions(), 10);
        assert_eq!(resources.current_live_bytes(), 0);
        assert_eq!(resources.active_reservations(), 0);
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
