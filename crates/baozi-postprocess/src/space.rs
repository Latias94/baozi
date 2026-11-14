//! Explicit, transactional conversion of Scene coordinate and unit declarations.

mod error;
mod report;
#[cfg(test)]
mod tests;

pub use baozi_core::__scene_integration::integration::SceneSpaceConversionIssue as SpaceConversionIssue;
pub use error::{SpaceConversionCause, SpaceConversionFailure};
pub use report::SpaceConversionReport;

use baozi_core::__scene_integration::integration::SceneSpaceConversionEvidence;
use baozi_core::{SceneValidationLimits, TargetSpace, ValidatedScene};

use crate::operation::runtime::{EditInvocationError, final_progress, plan_runtime};
use crate::scene_edit::{EditFailure, EditTerminal, finish_changed, finish_read_only};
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

/// Converts a Scene with explicit source facts and commits changed domains only on success.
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
    let result = execute_conversion(input, options, control, plan, &mut invocation_error);
    finish_conversion(
        input,
        options,
        source_generation,
        result,
        &mut invocation_error,
    )
}

#[allow(clippy::result_large_err)]
fn execute_conversion(
    source: &mut ValidatedScene,
    options: SpaceConversionOptions,
    control: PostProcessControl,
    plan: crate::operation::runtime::RuntimePlan,
    invocation_error: &mut Option<EditInvocationError>,
) -> Result<EditTerminal<SceneSpaceConversionEvidence>, EditFailure> {
    let mut transaction = match plan.start(source, control.into_runtime()) {
        Ok(transaction) => transaction,
        Err(cause) => return Err(EditFailure::invocation(cause, invocation_error)),
    };
    #[cfg(test)]
    crate::prepare::cleanup_tests::record(crate::prepare::cleanup_tests::Event::BuildStarted);
    let candidate = match transaction.build_space(
        options.target,
        options.source_assumptions,
        SceneValidationLimits::default(),
    ) {
        Ok(Some(candidate)) => Ok(candidate),
        Ok(None) => return finish_read_only(transaction, None, invocation_error),
        Err(rejection) => Err(rejection),
    };
    finish_changed(
        candidate,
        transaction,
        invocation_error,
        |transaction, candidate| transaction.complete_space(candidate, final_progress()),
    )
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
    result: Result<EditTerminal<SceneSpaceConversionEvidence>, EditFailure>,
    invocation_error: &mut Option<EditInvocationError>,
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
            evidence,
            resources,
        }) => {
            let effects = SpaceConversionReport::new(evidence);
            let report = PostProcessReport::space_conversion(
                source_generation,
                options,
                input.generation(),
                resources,
                Some(effects),
            );
            Ok(report)
        }
        Err(EditFailure::Invocation) => Err(PostProcessRunError::Invocation {
            failure: invocation_error
                .take()
                .expect("the entry owns its original invocation error"),
        }),
        Err(EditFailure::Semantic(error)) => Err(failure(error.into())),
    }
}

fn failure(failure: SpaceConversionFailure) -> PostProcessRunError {
    PostProcessRunError::SpaceConversion { failure }
}
