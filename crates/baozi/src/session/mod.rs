//! Session APIs with the importers, exporters, and image codecs enabled in Baozi.

mod delivery;
#[cfg(any(
    feature = "export-gltf",
    feature = "export-stl",
    feature = "export-obj",
    feature = "export-ply",
    feature = "export-3mf",
    feature = "export-usd",
    feature = "export-urdf",
    feature = "export-mjcf",
))]
mod export;
mod host;
#[cfg(feature = "image-codec")]
mod images;

use baozi_eval::EvalError;

pub use baozi_session::*;
pub use host::BaoziSessionHost;

fn eval_error(error: EvalError) -> SessionError {
    let kind = match error {
        EvalError::Cancelled => SessionErrorKind::Cancelled,
        EvalError::Allocation | EvalError::LimitExceeded(_) => SessionErrorKind::BudgetExceeded,
        _ => SessionErrorKind::ValidationFailed,
    };
    SessionError::new(kind, error)
}
