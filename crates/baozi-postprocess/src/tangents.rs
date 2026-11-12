//! Triangle UV Derivative v1 tangent generation using the concrete Scene edit transaction.

mod error;
pub(crate) mod input;
pub(crate) mod kernel;
mod options;
mod report;
mod wide;

#[cfg(test)]
mod runtime_tests;

pub use error::{TangentCause, TangentFailure};
pub use kernel::TangentIssue;
pub use options::{ExistingTangents, TangentOptions};
pub use report::TangentGenerationReport;

use crate::{PostProcessControl, PostProcessReport, PostProcessRunError};
use baozi_core::{PrimitiveId, ValidatedScene};

/// Generates Triangle UV Derivative tangents through the shared selected transaction.
/// Success returns owned evidence; any returned error preserves the caller's original Scene.
#[allow(clippy::result_large_err)]
pub fn generate_tangents(
    input: &mut ValidatedScene,
    target: PrimitiveId,
    options: TangentOptions,
    control: PostProcessControl,
) -> Result<PostProcessReport, PostProcessRunError> {
    #[cfg(feature = "tracing")]
    let _span = tracing::info_span!("baozi.postprocess.tangents").entered();
    crate::prepare::run(
        input,
        crate::prepare::Selection::Explicit(&[target]),
        crate::TrianglePreparationOptions {
            lowering: crate::TriangleLowering::Preserve,
            tangents: crate::TangentPolicy::Generate(options),
            ..Default::default()
        },
        control,
        crate::prepare::Invocation::Tangents(target, options),
    )
}
