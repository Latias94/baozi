//! Explicit, transactional conversion of Scene coordinate and unit declarations.

mod error;
mod report;
#[cfg(test)]
mod tests;

pub use baozi_core::__scene_integration::integration::SceneSpaceConversionIssue as SpaceConversionIssue;
pub use error::{SpaceConversionCause, SpaceConversionFailure};
pub use report::SpaceConversionReport;

use baozi_core::__scene_integration::integration::{
    SceneEditEvidence, resolve_scene_space_conversion,
};
use baozi_core::{TargetSpace, ValidatedScene};

use crate::operation::runtime::{EditInvocationError, REJECTION_CODE, plan_runtime, run_unit};
use crate::scene_edit::{
    EditCause, EditFailure, EditTerminal, PreparedEdit, build_changed, finish_changed,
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
    let plan = match plan_runtime() {
        Ok(plan) => plan,
        Err(failure) => {
            return Err(PostProcessRunError::Invocation {
                failure: failure.finish_unstarted(control.into_runtime()),
            });
        }
    };
    let source_generation = input.generation();
    let mut invocation_error = None;
    let mut body_cause = None;
    let result = execute_conversion(
        input,
        options,
        control,
        plan,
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
    plan: crate::operation::runtime::RuntimePlan,
    invocation_error: &mut Option<EditInvocationError>,
    body_cause: &mut Option<SpaceConversionCause>,
) -> Result<EditTerminal, EditFailure> {
    let keys = plan.keys();
    let mut operation = match plan.start(source, control.into_runtime()) {
        Ok(operation) => operation,
        Err(cause) => return Err(EditFailure::invocation(cause, invocation_error)),
    };
    let resolved = operation.with_action_execution(|runtime| {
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
            return crate::scene_edit::finish_read_only(operation, requested, invocation_error);
        }
    };
    let candidate = build_changed(
        source,
        &mut operation,
        keys,
        PreparedEdit::Space { resolved },
    );
    finish_changed(candidate, operation, invocation_error)
}

// Build the public result after materialization releases its nested stack frames.
#[expect(
    clippy::result_large_err,
    reason = "the public error owns its original invocation failure without allocating"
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
            failure: invocation_error
                .take()
                .expect("the entry owns its original invocation error"),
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
    } = error;
    let cause = match terminal_cause {
        EditCause::Publication | EditCause::PublicationRejected { .. } => cause,
        EditCause::FinalControl => match cause {
            cause @ SpaceConversionCause::Control { .. } => cause,
            _ => SpaceConversionCause::FinalControl,
        },
        cause => {
            return crate::scene_edit::EditSemanticFailure { cause, resources }.into();
        }
    };
    match resources {
        Some(resources) => SpaceConversionFailure::terminal(cause, resources),
        None => SpaceConversionFailure::new(cause),
    }
}
