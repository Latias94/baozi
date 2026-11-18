//! Direct triangulation; postprocess owns the runtime, core owns the Scene edit and publication.

pub(crate) mod input;

use crate::{PostProcessControl, PostProcessOperation, PostProcessReport, PostProcessRunError};
use baozi_core::{PrimitiveId, ValidatedScene};

/// Lowers one polygon, strip, or fan through the shared selected transaction, preserving exact
/// source assembly and all retained attribute domains. Triangle lists are an exact no-op.
/// Success returns owned evidence; any returned error preserves the caller's original Scene.
#[allow(clippy::result_large_err)]
pub fn triangulate_primitive(
    input: &mut ValidatedScene,
    target: PrimitiveId,
    control: PostProcessControl,
) -> Result<PostProcessReport, PostProcessRunError> {
    #[cfg(feature = "tracing")]
    let _span = tracing::info_span!("baozi.postprocess.triangulate").entered();
    crate::prepare::run(
        input,
        crate::prepare::Selection::Explicit(&[target]),
        crate::TrianglePreparationOptions::default(),
        control,
        PostProcessOperation::Triangulate { target },
    )
}
