use baozi::eval::preview::PreviewError;
use baozi::model::{ModelError, ModelErrorKind};
use baozi::scene::ValidationError;
use baozi::session::{SessionError, SessionErrorKind};
use baozi::{
    EvalError, ExportError, ExportErrorKind, ImportError, ImportErrorKind, PostProcessError,
    PostProcessErrorKind,
};
use pyo3::create_exception;
use pyo3::exceptions::{PyException, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::report::{Diagnostic, diagnostic_list, diagnostics, extend_diagnostics};

create_exception!(
    baozi3d,
    BaoziError,
    PyException,
    "Base error raised by Baozi operations."
);
create_exception!(
    baozi3d,
    BaoziImportError,
    BaoziError,
    "The asset could not be imported."
);
create_exception!(
    baozi3d,
    BaoziValidationError,
    BaoziError,
    "A scene invariant was violated."
);
create_exception!(
    baozi3d,
    BaoziPostProcessError,
    BaoziError,
    "A conditioning or normalization pass failed."
);
create_exception!(
    baozi3d,
    BaoziEvalError,
    BaoziError,
    "A scene pose could not be evaluated."
);
create_exception!(
    baozi3d,
    BaoziExportError,
    BaoziError,
    "The asset could not be exported."
);
create_exception!(
    baozi3d,
    BaoziModelError,
    BaoziError,
    "A procedural modeling operation failed."
);
create_exception!(
    baozi3d,
    BaoziLimitExceededError,
    BaoziError,
    "A configured resource limit was exceeded."
);
create_exception!(
    baozi3d,
    BaoziCancelledError,
    BaoziError,
    "The operation was cancelled."
);
create_exception!(
    baozi3d,
    BaoziSessionError,
    BaoziError,
    "A session operation failed."
);
create_exception!(
    baozi3d,
    BaoziInvalidInputError,
    BaoziSessionError,
    "A session request had invalid input."
);

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = module.py();
    let base = py.get_type::<BaoziError>();
    let scope = PyDict::new(py);
    py.run(
        cr"def __init__(self, /, *args):
    Exception.__init__(self, *args)
    self.code = ''
    self.diagnostics = []
    self.message = str(self)
    self.node = None
    self.original_commit_seq = None
    self.original_commit_id = None
",
        Some(&scope),
        None,
    )?;
    base.setattr("__init__", scope.as_any().get_item("__init__")?)?;
    module.add("BaoziError", base)?;
    module.add("BaoziImportError", py.get_type::<BaoziImportError>())?;
    module.add(
        "BaoziValidationError",
        py.get_type::<BaoziValidationError>(),
    )?;
    module.add(
        "BaoziPostProcessError",
        py.get_type::<BaoziPostProcessError>(),
    )?;
    module.add("BaoziEvalError", py.get_type::<BaoziEvalError>())?;
    module.add("BaoziExportError", py.get_type::<BaoziExportError>())?;
    module.add("BaoziModelError", py.get_type::<BaoziModelError>())?;
    module.add(
        "BaoziLimitExceededError",
        py.get_type::<BaoziLimitExceededError>(),
    )?;
    module.add("BaoziCancelledError", py.get_type::<BaoziCancelledError>())?;
    module.add("BaoziSessionError", py.get_type::<BaoziSessionError>())?;
    module.add(
        "BaoziInvalidInputError",
        py.get_type::<BaoziInvalidInputError>(),
    )?;
    Ok(())
}

fn details(py: Python<'_>, error: PyErr, code: &str, rows: Vec<Py<Diagnostic>>) -> PyErr {
    let value = error.value(py);
    match value
        .setattr("code", code)
        .and_then(|()| value.setattr("diagnostics", diagnostic_list(py, &rows)?))
    {
        Ok(()) => error,
        Err(error) => error,
    }
}

pub(crate) fn session(py: Python<'_>, error: SessionError) -> PyErr {
    let code = format!("session.{}", error.code());
    let message = error.to_string();
    let exception = match error.kind {
        SessionErrorKind::Cancelled => BaoziCancelledError::new_err(message),
        SessionErrorKind::BudgetExceeded => BaoziLimitExceededError::new_err(message),
        SessionErrorKind::InvalidRequest | SessionErrorKind::ValidationFailed => {
            BaoziInvalidInputError::new_err(message)
        }
        _ => BaoziSessionError::new_err(message),
    };
    let value = exception.value(py);
    if let Err(err) = value
        .setattr("original_commit_seq", error.original_commit_seq)
        .and_then(|()| value.setattr("original_commit_id", error.original_commit_id))
    {
        return err;
    }
    details(py, exception, &code, Vec::new())
}

pub(crate) fn model(py: Python<'_>, error: ModelError) -> PyErr {
    use ModelErrorKind::*;
    let code = match error.kind {
        InvalidRecipe => "model.invalid_recipe",
        UnsupportedSchemaVersion => "model.unsupported_schema_version",
        CycleDetected => "model.cycle_detected",
        DuplicateName => "model.duplicate_name",
        UnknownReference => "model.unknown_reference",
        BudgetExceeded => "model.budget_exceeded",
        NonManifoldInput => "model.non_manifold_input",
        InvalidProfile => "model.invalid_profile",
        InvalidBevel => "model.invalid_bevel",
        SingularTransform => "model.singular_transform",
        UnknownProvenance => "model.unknown_provenance",
        SelectorMismatch => "model.selector_mismatch",
        InvalidSocket => "model.invalid_socket",
        MissingSocket => "model.missing_socket",
        ExternalAssetError => "model.external_asset_error",
        PrecisionCollapse => "model.precision_collapse",
        CsgError => "model.csg_error",
        CsgBackendUnavailable => "model.csg_backend_unavailable",
        Cancelled => "model.cancelled",
        DeadlineExceeded => "model.deadline_exceeded",
        SceneValidation => "model.scene_validation",
        _ => "model.failed",
    };
    let display = error.to_string();
    let exception = match error.kind {
        BudgetExceeded => BaoziLimitExceededError::new_err(display),
        Cancelled => BaoziCancelledError::new_err(display),
        _ => BaoziModelError::new_err(display),
    };
    let value = exception.value(py);
    match value
        .setattr("code", code)
        .and_then(|()| value.setattr("message", error.message))
        .and_then(|()| value.setattr("node", error.node))
    {
        Ok(()) => exception,
        Err(error) => error,
    }
}

pub(crate) fn import(py: Python<'_>, mut error: ImportError) -> PyErr {
    let rows = match diagnostics(py, error.take_diagnostics()) {
        Ok(rows) => rows,
        Err(error) => return error,
    };
    let code = error.code();
    let message = error.to_string();
    let exception = match (code, error.kind()) {
        ("import.limit_exceeded", _) => BaoziLimitExceededError::new_err(message),
        ("import.cancelled", _) => BaoziCancelledError::new_err(message),
        (_, ImportErrorKind::Validation(_)) => BaoziValidationError::new_err(message),
        (_, ImportErrorKind::Processing(source)) => {
            if let Some(source) = source.downcast_ref::<PostProcessError>() {
                return details(py, postprocess_exception(source), source.code(), rows);
            }
            BaoziPostProcessError::new_err(message)
        }
        _ => BaoziImportError::new_err(message),
    };
    details(py, exception, code, rows)
}

pub(crate) fn validation(py: Python<'_>, error: ValidationError) -> PyErr {
    details(
        py,
        BaoziValidationError::new_err(error.to_string()),
        "scene.validation",
        Vec::new(),
    )
}

fn postprocess_exception(error: &PostProcessError) -> PyErr {
    let message = error.to_string();
    match error.kind() {
        PostProcessErrorKind::Cancelled => BaoziCancelledError::new_err(message),
        PostProcessErrorKind::Validation(_) => BaoziValidationError::new_err(message),
        _ => BaoziPostProcessError::new_err(message),
    }
}

pub(crate) fn postprocess(
    py: Python<'_>,
    error: PostProcessError,
    rows: Vec<Py<Diagnostic>>,
) -> PyErr {
    details(py, postprocess_exception(&error), error.code(), rows)
}

pub(crate) fn eval(py: Python<'_>, error: EvalError) -> PyErr {
    let message = error.to_string();
    let exception = match error {
        EvalError::Cancelled => BaoziCancelledError::new_err(message),
        EvalError::LimitExceeded(_) => BaoziLimitExceededError::new_err(message),
        EvalError::Validation(_) => BaoziValidationError::new_err(message),
        _ => BaoziEvalError::new_err(message),
    };
    details(py, exception, error.code(), Vec::new())
}

pub(crate) fn preview(py: Python<'_>, error: PreviewError) -> PyErr {
    let message = error.to_string();
    let (exception, code) = match error {
        PreviewError::Eval(error) => return eval(py, error),
        PreviewError::InvalidConfig(_) => return PyValueError::new_err(message),
        PreviewError::BudgetExceeded { .. } => (
            BaoziLimitExceededError::new_err(message),
            "eval.limit_exceeded",
        ),
        PreviewError::Cancelled => (BaoziCancelledError::new_err(message), "eval.cancelled"),
        _ => (BaoziEvalError::new_err(message), "eval.invalid_data"),
    };
    details(py, exception, code, Vec::new())
}

pub(crate) enum OutputDomain {
    PostProcess,
    Eval,
}

/// Reports final scene checks in the domain of the operation that produced the scene.
pub(crate) fn output(
    py: Python<'_>,
    mut error: ImportError,
    domain: OutputDomain,
    mut rows: Vec<Py<Diagnostic>>,
) -> PyErr {
    if let Err(error) = extend_diagnostics(py, &mut rows, error.take_diagnostics()) {
        return error;
    }
    let message = error.to_string();
    let (prefix, operation_error): (_, fn(String) -> PyErr) = match domain {
        OutputDomain::PostProcess => ("postprocess", BaoziPostProcessError::new_err),
        OutputDomain::Eval => ("eval", BaoziEvalError::new_err),
    };
    let (suffix, exception) = match error.kind() {
        ImportErrorKind::LimitExceeded { .. } => {
            ("limit_exceeded", BaoziLimitExceededError::new_err(message))
        }
        ImportErrorKind::Validation(_) => ("validation", BaoziValidationError::new_err(message)),
        ImportErrorKind::Cancelled => ("cancelled", BaoziCancelledError::new_err(message)),
        ImportErrorKind::Allocation { .. } => ("allocation", operation_error(message)),
        _ => ("invalid_data", operation_error(message)),
    };
    details(py, exception, &format!("{prefix}.{suffix}"), rows)
}

pub(crate) fn export(py: Python<'_>, error: ExportError) -> PyErr {
    let message = error.to_string();
    let exception = match (error.code(), error.kind()) {
        ("export.limit_exceeded", _) => BaoziLimitExceededError::new_err(message),
        (_, ExportErrorKind::Validation(_)) => BaoziValidationError::new_err(message),
        (_, ExportErrorKind::Cancelled) => BaoziCancelledError::new_err(message),
        _ => BaoziExportError::new_err(message),
    };
    details(py, exception, error.code(), Vec::new())
}
