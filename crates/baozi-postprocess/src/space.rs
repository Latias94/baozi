//! Explicit, transactional conversion of Scene coordinate and unit declarations.

mod report;
#[cfg(test)]
mod tests;

pub use baozi_core::__scene_integration::integration::SceneSpaceConversionIssue as SpaceConversionIssue;
pub use report::SpaceConversionReport;

use baozi_core::__scene_integration::integration::SceneSpaceConversionEvidence;
use baozi_core::{LengthRounding, TargetSpace, ValidatedScene};

use crate::operation::runtime::{EditInvocationError, final_progress, plan_runtime};
use crate::scene_edit::{EditFailure, EditTerminal, finish_edit, finish_no_output};
use crate::{PostProcessControl, PostProcessOperation, PostProcessReport, PostProcessRunError};

/// Spatial conventions requested for the complete Scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpaceConversionOptions {
    /// Complete spatial target. UV origin and tangent-generation conventions are preserved.
    pub target: TargetSpace,
    /// Explicit source facts used only where the Scene declares an unknown value. Conflicting
    /// known facts reject the operation. The report records which fields were actually filled.
    pub source_assumptions: Option<TargetSpace>,
    /// Requires exact scaled lengths by default. Allow rounding explicitly when the application
    /// accepts placement and shape changes caused by independently rounding stored components.
    pub length_rounding: LengthRounding,
}

impl Default for SpaceConversionOptions {
    fn default() -> Self {
        Self {
            target: TargetSpace::STANDARD,
            source_assumptions: None,
            length_rounding: LengthRounding::Exact,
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
/// Exact length conversion checks representability against the resolved F64 unit ratio. An inexact
/// component returns a typed numeric error under the corresponding source field or entity.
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
    let operation = PostProcessOperation::ConvertSpace {
        input_generation: input.generation(),
        options,
    };
    let plan = match plan_runtime() {
        Ok(plan) => plan,
        Err(failure) => {
            return Err(PostProcessRunError::Invocation {
                operation,
                failure: failure.finish_unstarted(control.into_runtime()),
            });
        }
    };
    let mut invocation_error = None;
    let result = execute_conversion(input, options, control, plan, &mut invocation_error);
    finish_conversion(input.generation(), operation, result, invocation_error)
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
    match transaction.build_space(
        options.target,
        options.source_assumptions,
        options.length_rounding,
    ) {
        Ok(Some(candidate)) => finish_edit(
            transaction.complete_space(candidate, final_progress()),
            None,
            invocation_error,
        ),
        Ok(None) => finish_no_output(transaction, None, invocation_error),
        Err(rejection) => finish_no_output(
            transaction,
            Some((rejection.stable_code(), rejection.into())),
            invocation_error,
        ),
    }
}

// Build the public result after materialization releases its nested stack frames.
#[expect(
    clippy::result_large_err,
    reason = "the public error owns its original invocation failure without allocating"
)]
fn finish_conversion(
    output_generation: baozi_core::SceneGenerationId,
    operation: PostProcessOperation,
    result: Result<EditTerminal<SceneSpaceConversionEvidence>, EditFailure>,
    invocation_error: Option<EditInvocationError>,
) -> Result<PostProcessReport, PostProcessRunError> {
    match result {
        Ok(EditTerminal::Unchanged { resources }) => {
            let report =
                PostProcessReport::space_conversion(operation, output_generation, resources, None);
            Ok(report)
        }
        Ok(EditTerminal::Changed {
            evidence,
            resources,
        }) => {
            let effects = SpaceConversionReport::new(evidence);
            let report = PostProcessReport::space_conversion(
                operation,
                output_generation,
                resources,
                Some(effects),
            );
            Ok(report)
        }
        Err(error) => Err(error.into_error(operation, invocation_error)),
    }
}
