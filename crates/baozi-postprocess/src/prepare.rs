//! Finite selected triangle preparation: lowering, normals, tangents, and one publication.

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

use crate::direct_error::FailureOwner;
use crate::operation::runtime::{REJECTION_CODE, ScratchVec};
use crate::scene_edit::{
    EditCanonicalSlots, EditCause, EditFailure, EditTerminal, PreparedEdit, validate_changed,
};
use crate::{
    PostProcessControl, PostProcessReport, PostProcessResourceEvidence, PostProcessRunError,
};
use baozi_core::__scene_integration::integration::{
    SceneEditBootstrap, SceneEditEvidence, SceneGeometryReplacement, SceneTriangleOrigins,
    run_finite_scene_edit_body,
};
use baozi_core::{PrimitiveId, ValidatedScene};

/// Scalar counts for the selected evidence wire format, accumulated with replacement admission.
#[derive(Default)]
struct SelectionEvidenceWork {
    corner_fields: u32,
    target_and_face_fields: u32,
}

impl SelectionEvidenceWork {
    fn include(&mut self, triangles: usize, face_offsets: usize) -> Option<()> {
        // Each target contributes the fixed header defined by core's selected evidence schema.
        const TARGET_FIELDS: u32 = 18;
        let corners = u32::try_from(triangles).ok()?.checked_mul(3)?;
        let faces = u32::try_from(face_offsets)
            .ok()?
            .checked_add(TARGET_FIELDS)?;
        let corner_fields = self.corner_fields.checked_add(corners)?;
        let target_and_face_fields = self.target_and_face_fields.checked_add(faces)?;
        self.corner_fields = corner_fields;
        self.target_and_face_fields = target_and_face_fields;
        Some(())
    }

    fn validation_work(&self) -> Option<u64> {
        SceneEditBootstrap::selected_evidence_field_work(
            self.corner_fields,
            self.target_and_face_fields,
        )
    }
}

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
    run(input, targets, options, control, Invocation::Preparation)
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
    /// Finite invocation planning failed without a more specific cause.
    /// Resources contain only the completed read-only preparation prefix.
    #[error("triangle preparation could not be initialized; detail unavailable")]
    Initialization,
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
    #[error("central validation rejected the geometry edit: {source}")]
    CentralValidation {
        #[source]
        source: baozi_operation::StoreWorkError,
    },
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
    Runtime(#[source] baozi_operation::StoreRuntimeError),
    #[error("preparation stopped: {0}")]
    Control(#[source] crate::PostProcessControlCause),
}

pub struct PreparationFailure {
    cause: PreparationCause,
    resources: Option<PostProcessResourceEvidence>,
    owner: FailureOwner,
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
            owner: FailureOwner::None,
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
impl From<baozi_operation::StoreRuntimeError> for PreparationCause {
    fn from(e: baozi_operation::StoreRuntimeError) -> Self {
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
            EditCause::CentralValidation { source } => {
                PreparationCause::CentralValidation { source }
            }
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
            owner: e.owner,
        }
    }
}

#[allow(clippy::result_large_err)]
#[inline(always)]
pub(crate) fn run(
    input: &mut ValidatedScene,
    targets: &[PrimitiveId],
    options: TrianglePreparationOptions,
    control: PostProcessControl,
    invocation: Invocation,
) -> Result<PostProcessReport, PostProcessRunError> {
    let mut host = lean::Host::new(control.into_runtime(), options.budgets.max_work_actions);
    let inspected = host.inspect(&*input, targets, options);
    let (control, prefix) = host.into_parts();
    #[cfg(test)]
    cleanup_tests::record(cleanup_tests::Event::PreparationPrefix {
        attempted: prefix.attempted_work_actions(),
        consumed: prefix.consumed_work_actions(),
    });
    match inspected {
        Ok(true) => run_canonical(input, targets, options, control, invocation, prefix),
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
                        owner: FailureOwner::None,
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
    targets: &[PrimitiveId],
    mut options: TrianglePreparationOptions,
    control: crate::operation::RuntimePostProcessControl,
    invocation: Invocation,
    prefix: PostProcessResourceEvidence,
) -> Result<PostProcessReport, PostProcessRunError> {
    let requested_options = options;
    options.budgets.max_work_actions -= prefix.attempted_work_actions();
    let requirement = match SceneEditBootstrap::failure_terminal_work_requirement() {
        Ok(requirement) => requirement.attempted_work_limit(),
        Err(cause) => {
            return Err(reject_canonical_start(
                control,
                prefix,
                invocation,
                Some(baozi_operation::StoreRuntimeError::Plan(cause).into()),
            ));
        }
    };
    if options.budgets.max_work_actions < requirement {
        let cause = PreparationCause::Limit {
            resource: "canonical preparation work",
            unit: crate::SceneEditLimitUnit::WorkActions,
            actual: prefix.attempted_work_actions().saturating_add(requirement),
            maximum: prefix.attempted_work_actions() + options.budgets.max_work_actions,
        };
        return Err(reject_canonical_start(
            control,
            prefix,
            invocation,
            Some(cause),
        ));
    }
    let bootstrap = match SceneEditBootstrap::try_new() {
        Ok(b) => b,
        Err(cause) => {
            let cause = match cause {
                baozi_core::__scene_integration::integration::SceneEditBootstrapError::Plan(cause) => {
                    Some(baozi_operation::StoreRuntimeError::Plan(cause).into())
                }
                baozi_core::__scene_integration::integration::SceneEditBootstrapError::RequestIdentityExhausted => None,
            };
            return Err(reject_canonical_start(control, prefix, invocation, cause));
        }
    };
    let (writer_limits, failure_requirements, admission) = bootstrap.into_parts();
    let Some((keys, ledger, start)) =
        crate::operation::runtime::plan_selected_runtime(writer_limits, options.budgets)
    else {
        return Err(reject_canonical_start(control, prefix, invocation, None));
    };
    let source_generation = input.generation();
    let (result, mut invocation_failure, body_cause) = {
        let mut invocation_host = crate::operation::runtime::EditHost::new();
        let mut body_cause = None;
        let did_attach = std::cell::Cell::new(false);
        let source = &*input;
        let local_cause = &mut body_cause;
        let attached = &did_attach;
        let mut activation = Some((admission, failure_requirements));
        let body = run_finite_scene_edit_body(
            &mut invocation_host,
            source,
            control,
            ledger,
            start,
            move |parts, disposition| {
                let mut startup = parts.startup;
                let prepared = match startup.with_action_execution(keys.work, |runtime| {
                    let prepared = input::prepare(source, targets, options, runtime, keys)?;
                    #[cfg(test)]
                    cleanup_tests::preparation_returned(&prepared);
                    Ok::<_, PreparationCause>(prepared)
                }) {
                    Ok(prepared) => prepared,
                    Err(cause) => {
                        *local_cause = Some(cause);
                        if let Err(cause) = startup.request_failure(disposition, REJECTION_CODE) {
                            *local_cause = Some(cause.into());
                        }
                        return Ok(());
                    }
                };
                let prepared = match prepared {
                    input::PreparedSelection::Unchanged => {
                        if let Err(cause) = startup.request_unchanged(disposition) {
                            *local_cause = Some(cause.into());
                        }
                        return Ok(());
                    }
                    input::PreparedSelection::Prepared(prepared) => prepared,
                };
                #[cfg(test)]
                if cleanup_tests::omit_prepared_disposition() {
                    drop(prepared);
                    return Ok(());
                }
                let mut operation = match startup.attach() {
                    Ok(operation) => operation,
                    Err(_cause) => {
                        drop(prepared);
                        return Ok(());
                    }
                };
                attached.set(true);
                let mut replacements = match crate::operation::runtime::with_execution(
                    &mut operation,
                    keys,
                    |runtime| ScratchVec::new(runtime, keys, prepared.values().len()),
                ) {
                    Ok(replacements) => replacements,
                    Err(cause) => {
                        drop(prepared);
                        *local_cause = Some(cause.into());
                        if let Err(cause) =
                            operation.request_minimal_fallback(disposition, REJECTION_CODE)
                        {
                            *local_cause = Some(cause.into());
                        }
                        return Ok(());
                    }
                };
                let mut evidence_work = SelectionEvidenceWork::default();
                let append_result =
                    crate::operation::runtime::with_execution(&mut operation, keys, |runtime| {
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
                            let appended = crate::operation::runtime::run_unit(runtime, || {
                                let (triangles, face_offsets) = edit
                                    .origins
                                    .map_or((0, 0), |o| (o.triangles.len(), o.face_offsets.len()));
                                evidence_work.include(triangles, face_offsets)?;
                                replacements.values_mut().push(edit);
                                Some(())
                            });
                            let cause = match appended {
                                Ok(Some(())) => continue,
                                Ok(None) => baozi_operation::StoreRuntimeError::Plan(
                                    baozi_operation::StorePlanError::SizeOverflow,
                                ),
                                Err(e) => e,
                            };
                            return Err(cause);
                        }
                        Ok(())
                    });
                if let Err(cause) = append_result {
                    drop(replacements);
                    drop(prepared);
                    *local_cause = Some(cause.into());
                    if let Err(cause) =
                        operation.request_minimal_fallback(disposition, REJECTION_CODE)
                    {
                        *local_cause = Some(cause.into());
                    }
                    return Ok(());
                }
                let qualified = evidence_work
                    .validation_work()
                    .ok_or(baozi_operation::StoreRuntimeError::Plan(
                        baozi_operation::StorePlanError::SizeOverflow,
                    ))
                    .and_then(|work| {
                        operation.qualify_failure_validation_work(
                            keys.work,
                            SceneEditBootstrap::success_evidence_members(),
                            work,
                        )
                    });
                if let Err(cause) = qualified {
                    drop(replacements);
                    drop(prepared);
                    *local_cause = Some(cause.into());
                    if let Err(cause) =
                        operation.request_minimal_fallback(disposition, REJECTION_CODE)
                    {
                        *local_cause = Some(cause.into());
                    }
                    return Ok(());
                }
                let mappings = match crate::operation::runtime::with_execution(
                    &mut operation,
                    keys,
                    |runtime| {
                        baozi_core::__scene_integration::integration::SceneGeometryPlanStorage::try_new(
                        runtime,
                        keys.planning,
                        keys.scratch,
                        replacements.values().len(),
                    )
                    },
                ) {
                    Ok(mappings) => mappings,
                    Err(cause) => {
                        drop(replacements);
                        drop(prepared);
                        *local_cause = Some(cause.into());
                        if let Err(cause) =
                            operation.request_minimal_fallback(disposition, REJECTION_CODE)
                        {
                            *local_cause = Some(cause.into());
                        }
                        return Ok(());
                    }
                };
                let (admission, failure_requirements) = activation
                    .take()
                    .expect("the retained edit body activates at most once");
                let owner = match operation.into_session_outcome_owner(
                    keys.session_policy(),
                    writer_limits,
                    failure_requirements,
                ) {
                    Ok(owner) => owner,
                    Err(cause) => {
                        drop(mappings);
                        drop(replacements);
                        drop(prepared);
                        return Err(cause);
                    }
                };
                #[cfg(test)]
                cleanup_tests::selection_ready(&prepared, replacements.values());
                let requested = validate_changed(
                    source,
                    owner,
                    EditCanonicalSlots {
                        output: parts.output,
                        proof: parts.proof,
                        activation: parts.activation,
                        validation: parts.validation,
                    },
                    admission,
                    PreparedEdit::Selection {
                        replacements: replacements.values(),
                        mappings,
                        digest: options.digest(),
                        limits: baozi_core::SceneValidationLimits::default()
                            .with_max_work(options.budgets.max_work_actions)
                            .with_max_scratch_bytes(options.budgets.storage_bytes)
                            .with_max_canonical_bytes(options.budgets.storage_bytes),
                    },
                    disposition,
                );
                drop(replacements);
                drop(prepared);
                requested
            },
        );
        let mut invocation_error = None;
        let mut result = match body {
            Ok(finish) => crate::scene_edit::finish_bound_edit(
                finish,
                did_attach.get(),
                &mut invocation_error,
            ),
            Err(error) => Err(EditFailure::invocation(error, &mut invocation_error)),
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
                    crate::PostProcessInvocationFailure::new(
                        invocation_error
                            .take()
                            .expect("the entry owns its original invocation error"),
                    )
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
fn reject_canonical_start(
    control: crate::operation::RuntimePostProcessControl,
    resources: PostProcessResourceEvidence,
    invocation: Invocation,
    cause: Option<PreparationCause>,
) -> PostProcessRunError {
    let cause = match control.finish_read_only(None) {
        Err(cause) => Some(baozi_operation::StoreRuntimeError::Control(cause).into()),
        Ok(()) => cause,
    };
    match cause {
        Some(cause) => failure(
            PreparationFailure {
                cause,
                resources: Some(resources),
                owner: FailureOwner::None,
            },
            invocation,
        ),
        None => PostProcessRunError::Preparation {
            failure: PreparationFailure {
                cause: PreparationCause::Initialization,
                resources: Some(resources),
                owner: FailureOwner::None,
            },
        },
    }
}

// Build the public result after materialization releases its nested stack frames.
#[expect(
    clippy::result_large_err,
    reason = "the public error owns its original invocation residue without allocating"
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
    let PreparationFailure {
        cause,
        resources,
        owner,
    } = e;
    match invocation {
        Invocation::Preparation => PostProcessRunError::Preparation {
            failure: PreparationFailure {
                cause,
                resources,
                owner,
            },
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
                PreparationCause::CentralValidation { source } => N::CentralValidation { source },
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
                    Some(r) => crate::NormalFailure::terminal(c, r, owner),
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
                PreparationCause::CentralValidation { source } => T::CentralValidation { source },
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
                    Some(r) => crate::TangentFailure::terminal(c, r, owner),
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
                PreparationCause::CentralValidation { source } => P::CentralValidation { source },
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
                    Some(r) => crate::TriangulationFailure::terminal(c, r, owner),
                    None => crate::TriangulationFailure::new(c),
                },
            }
        }
    }
}

#[cfg(test)]
mod terminal_work_tests {
    use super::*;

    #[test]
    fn selection_counts_include_fixed_records_each_target_header_and_actual_origins() {
        let mut work = SelectionEvidenceWork::default();
        work.include(2, 2).unwrap();
        work.include(0, 0).unwrap();
        work.include(3, 4).unwrap();
        assert_eq!(work.corner_fields, 15);
        assert_eq!(work.target_and_face_fields, 18 * 3 + 2 + 4);
        assert_eq!(
            work.validation_work(),
            Some(SceneEditBootstrap::failure_field_work() + 76)
        );
    }

    #[test]
    fn selection_count_overflow_is_finite_and_preserves_the_prior_prefix() {
        let mut work = SelectionEvidenceWork::default();
        work.include(1, 2).unwrap();
        let before = work.validation_work();
        for (triangles, faces) in [
            (usize::MAX, 0),
            (0, usize::MAX),
            ((u32::MAX / 3) as usize + 1, 0),
        ] {
            assert_eq!(work.include(triangles, faces), None);
            assert_eq!(work.validation_work(), before);
        }
        let mut corners = SelectionEvidenceWork::default();
        corners.include((u32::MAX / 3) as usize, 0).unwrap();
        assert_eq!(corners.corner_fields, u32::MAX);
        let before = corners.validation_work();
        assert_eq!(corners.include(1, 0), None);
        assert_eq!(corners.validation_work(), before);
        let mut faces = SelectionEvidenceWork::default();
        faces.include(0, (u32::MAX - 18) as usize).unwrap();
        assert_eq!(faces.target_and_face_fields, u32::MAX);
        let before = faces.validation_work();
        assert_eq!(faces.include(0, 0), None);
        assert_eq!(faces.validation_work(), before);
    }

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
        let result = prepare_triangles(
            &mut scene,
            &[target],
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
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
            resources.attempted_work_actions() <= PostProcessBudgets::default().max_work_actions
        );
        assert!(resources.consumed_work_actions() <= resources.attempted_work_actions());
        assert!(resources.published_outcome_evidence_bytes() > 0);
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
        let reserve =
            baozi_operation::RetainedStoreFailureTerminalWorkPlan::requirement_for_evidence_work(
                SceneEditBootstrap::failure_evidence_members(),
                SceneEditBootstrap::failure_field_work(),
                SceneEditBootstrap::failure_field_work(),
            )
            .unwrap()
            .attempted_work_limit();
        let options = TrianglePreparationOptions {
            budgets: PostProcessBudgets {
                max_work_actions: reserve + 10,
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
        assert!(value > limit);
        // Lookup and effect discovery completed two actions before this canonical budget.
        assert_eq!(*limit, 8);
        assert_eq!(
            dimension.semantic_id(),
            crate::operation::runtime::dimension_semantic(
                crate::operation::runtime::RuntimeDimension::Work,
            )
        );
        assert!(std::error::Error::source(failure.cause()).is_some());
        let resources = failure
            .resources()
            .expect("startup admitted the minimal terminal guarantee");
        assert!(resources.attempted_work_actions() > 0);
        assert!(resources.consumed_work_actions() > 0);
        assert_eq!(resources.current_live_bytes(), 0);
        assert_eq!(resources.active_reservations(), 0);
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;

    #[test]
    fn initialization_without_detail_keeps_real_changed_preparation_after_input_is_released() {
        let (scene, import) = crate::test_fixtures::canonical_quad_import().into_parts();
        let generation = scene.generation();
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let options = TrianglePreparationOptions::default();
        let mut host = lean::Host::new(
            PostProcessControl::default().into_runtime(),
            options.budgets.max_work_actions,
        );
        assert!(host.inspect(&scene, &[target], options).unwrap());
        let (control, prefix) = host.into_parts();
        assert_eq!(prefix.attempted_work_actions(), 2);
        assert_eq!(prefix.consumed_work_actions(), 2);
        let failure =
            reject_canonical_start(control, prefix, Invocation::Triangulation(target), None);
        let error = failure;
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        drop(scene);
        drop(import);

        let PostProcessRunError::Preparation { failure } = error else {
            panic!("shared preparation initialization retains its own typed cause");
        };
        assert!(matches!(failure.cause(), PreparationCause::Initialization));
        assert!(failure.to_string().contains("detail unavailable"));
        let resources = failure.resources().unwrap();
        assert_eq!(resources.attempted_work_actions(), 2);
        assert_eq!(resources.consumed_work_actions(), 2);
        assert_eq!(resources.current_live_bytes(), 0);
        assert_eq!(resources.peak_staging_bytes(), 0);
        assert_eq!(resources.active_reservations(), 0);
        assert_eq!(resources.committed_canonical_bytes(), 0);
        assert_eq!(resources.published_outcome_evidence_bytes(), 0);
        assert_eq!(resources.published_terminal_evidence_records(), 0);
    }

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
                        owner: FailureOwner::None,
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
            owner: FailureOwner::None,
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
            owner: FailureOwner::None,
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
