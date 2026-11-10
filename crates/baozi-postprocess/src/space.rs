//! Explicit, transactional conversion of Scene coordinate and unit declarations.

mod error;
mod report;
#[cfg(test)]
mod tests;

pub use baozi_core::__scene_integration::integration::SceneSpaceConversionIssue as SpaceConversionIssue;
pub use error::{SpaceConversionCause, SpaceConversionFailure};
pub use report::SpaceConversionReport;

use baozi_core::__scene_integration::integration::{
    SceneEditEvidence, resolve_scene_space_conversion, scene_output_lineage,
};
use baozi_core::{TargetSpace, ValidatedScene};
use baozi_operation::__retained_store_integration::authority::{
    FiniteRetainedStoreStartPlan, FiniteStoreEntry, FiniteStoreLedgerPlan,
};

use crate::operation::runtime::{EditInvocationError, REJECTION_CODE, plan_runtime, run_unit};
use crate::scene_edit::{
    EditCause, EditFailure, EditTerminal, PreparedEdit, build_changed, finish_changed, finish_step,
    reject_operation,
};
use crate::{PostProcessControl, PostProcessReport, PostProcessRunError};

/// Spatial conventions requested for the complete Scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpaceConversionOptions {
    /// Complete spatial target. UV origin and tangent-generation conventions are preserved.
    pub target: TargetSpace,
    /// Explicit source facts used only where the Scene declares an unknown value. Conflicting
    /// known facts reject the operation. The report records which fields were actually filled.
    pub source_assumptions: Option<TargetSpace>,
}

impl Default for SpaceConversionOptions {
    fn default() -> Self {
        Self {
            target: TargetSpace::STANDARD,
            source_assumptions: None,
        }
    }
}

/// Converts a Scene with explicit source facts and replaces its root only on changed success.
/// Any returned error preserves the caller's original Scene; reports and errors own their evidence.
///
/// Positions use a signed-axis permutation and a positive uniform unit ratio. Nodes retain their
/// authored Matrix/TRS form. Existing normals retain their physical direction, tangents transport
/// their direction and handedness, and triangle winding changes together with Corner attributes.
/// Skin matrices use conjugation; morph deltas and animation values and cubic derivatives follow
/// their Position, direction, scale, or quaternion semantics without normalization.
/// Unhandled present spatial semantics return a typed capability error before publication.
/// This operation does not change UV origin, generate tangents, or infer missing source units.
#[allow(
    clippy::result_large_err,
    reason = "the error retains the original invocation residue and terminal evidence"
)]
pub fn convert_scene_space(
    input: &mut ValidatedScene,
    options: SpaceConversionOptions,
    control: PostProcessControl,
) -> Result<PostProcessReport, PostProcessRunError> {
    #[cfg(feature = "tracing")]
    let _span = tracing::info_span!("baozi.postprocess.convert_space").entered();
    let writer_limits = crate::operation::runtime::writer_limits()
        .map_err(|_| PostProcessRunError::ResourcePolicyInitialization)?;
    let Some((keys, ledger, start)) = plan_runtime(writer_limits) else {
        return Err(PostProcessRunError::ResourcePolicyInitialization);
    };
    let source_generation = input.generation();
    let mut invocation_error = None;
    let mut body_cause = None;
    let result = execute_conversion(
        input,
        options,
        control,
        keys,
        ledger,
        start,
        &mut invocation_error,
        &mut body_cause,
    );
    finish_conversion(
        input,
        options,
        source_generation,
        result,
        &mut invocation_error,
        body_cause,
    )
}

#[allow(clippy::too_many_arguments, clippy::result_large_err)]
fn execute_conversion(
    source: &ValidatedScene,
    options: SpaceConversionOptions,
    control: PostProcessControl,
    keys: crate::operation::runtime::RuntimeKeys,
    ledger: FiniteStoreLedgerPlan,
    start: FiniteRetainedStoreStartPlan,
    invocation_error: &mut Option<EditInvocationError>,
    body_cause: &mut Option<SpaceConversionCause>,
) -> Result<EditTerminal, EditFailure> {
    let mut root = crate::operation::runtime::EditRoot::new();
    let mut entry = FiniteStoreEntry::new(scene_output_lineage(source).account());
    let mut startup = match root.bind_output(&mut entry, control.into_runtime(), ledger, start) {
        Ok(startup) => startup,
        Err(cause) => {
            return Err(EditFailure::invocation(
                root.capture_start_error(cause),
                invocation_error,
            ));
        }
    };
    let resolved = startup.with_action_execution(keys.work, |runtime| {
        run_unit(runtime, || {
            resolve_scene_space_conversion(source, options.target, options.source_assumptions)
        })
    });
    let resolved = match resolved {
        Ok(Ok(resolved)) if !resolved.is_unchanged() => resolved,
        result => {
            let requested = match result {
                Ok(Ok(_)) => None,
                Ok(Err(source)) => {
                    *body_cause = Some(SpaceConversionCause::Source { source });
                    Some(REJECTION_CODE)
                }
                Err(source) => {
                    *body_cause = Some(source.into());
                    Some(REJECTION_CODE)
                }
            };
            let pending = startup.defer_until_body_cleanup(requested);
            let facts = finish_step(
                || crate::operation::runtime::finish_unattached(&mut root, &mut entry, pending),
                invocation_error,
            )?;
            return crate::scene_edit::finish_read_only(facts);
        }
    };
    let operation = match startup.attach() {
        Ok(operation) => operation,
        Err(cause) => {
            return Err(EditFailure::invocation(
                root.capture_start_error(cause),
                invocation_error,
            ));
        }
    };
    let evidence_plan = match keys.evidence_plan() {
        Ok(plan) => plan,
        Err(cause) => {
            *body_cause = Some(baozi_operation::StoreRuntimeError::Plan(cause).into());
            return reject_operation(operation, invocation_error);
        }
    };
    let mut assembly = finish_step(
        || operation.try_output_assembly(keys.output_policy(), Some(evidence_plan)),
        invocation_error,
    )?;
    let candidate = build_changed(
        source,
        &mut assembly,
        keys,
        PreparedEdit::Space { resolved },
    );
    finish_changed(candidate, assembly, invocation_error)
}

// Build the public result after materialization releases its nested stack frames.
#[expect(
    clippy::result_large_err,
    reason = "the public error owns its original invocation residue without allocating"
)]
fn finish_conversion(
    input: &mut ValidatedScene,
    options: SpaceConversionOptions,
    source_generation: baozi_core::SceneGenerationId,
    result: Result<EditTerminal, EditFailure>,
    invocation_error: &mut Option<EditInvocationError>,
    body_cause: Option<SpaceConversionCause>,
) -> Result<PostProcessReport, PostProcessRunError> {
    match result {
        Ok(EditTerminal::Unchanged { resources }) => {
            let report = PostProcessReport::space_conversion(
                source_generation,
                options,
                input.generation(),
                resources,
                None,
            );
            Ok(report)
        }
        Ok(EditTerminal::Changed {
            mut scene,
            evidence: SceneEditEvidence::SpaceConversion(evidence),
            resources,
        }) => {
            let effects = SpaceConversionReport::new(evidence);
            let report = PostProcessReport::space_conversion(
                source_generation,
                options,
                scene.generation(),
                resources,
                Some(effects),
            );
            std::mem::swap(input, &mut scene);
            drop(scene);
            Ok(report)
        }
        Ok(_) => Err(failure(SpaceConversionFailure::new(
            SpaceConversionCause::Publication,
        ))),
        Err(EditFailure::Invocation) => Err(PostProcessRunError::Invocation {
            failure: crate::PostProcessInvocationFailure::new(
                invocation_error
                    .take()
                    .expect("the entry owns its original invocation error"),
            ),
        }),
        Err(EditFailure::Semantic(error)) => {
            let error = match body_cause {
                Some(cause) => local_failure(cause, error),
                None => error.into(),
            };
            Err(failure(error))
        }
    }
}

fn failure(failure: SpaceConversionFailure) -> PostProcessRunError {
    PostProcessRunError::SpaceConversion { failure }
}

fn local_failure(
    cause: SpaceConversionCause,
    error: crate::scene_edit::EditSemanticFailure,
) -> SpaceConversionFailure {
    let crate::scene_edit::EditSemanticFailure {
        cause: terminal_cause,
        resources,
        owner,
    } = error;
    let cause = match terminal_cause {
        EditCause::Publication | EditCause::PublicationRejected { .. } => cause,
        EditCause::FinalControl => match cause {
            cause @ SpaceConversionCause::Control { .. } => cause,
            _ => SpaceConversionCause::FinalControl,
        },
        cause => {
            return crate::scene_edit::EditSemanticFailure {
                cause,
                resources,
                owner,
            }
            .into();
        }
    };
    match resources {
        Some(resources) => SpaceConversionFailure::terminal(cause, resources, owner),
        None => SpaceConversionFailure::new(cause),
    }
}
