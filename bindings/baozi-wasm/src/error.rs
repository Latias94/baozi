use baozi::postprocess::PostProcessDiagnostic;
use baozi::scene::ValidationError;
use baozi::{
    Diagnostic, EvalError, ExportError, ExportErrorKind, ImportError, ImportErrorKind,
    PostProcessError, PostProcessErrorKind,
};
use js_sys::{Array, Error, Reflect};
use serde::Serialize;
use wasm_bindgen::JsValue;

use crate::report::diagnostics;

#[derive(Debug)]
pub(crate) struct Failure {
    kind: &'static str,
    code: &'static str,
    message: String,
    diagnostics: Vec<Diagnostic>,
}

impl Failure {
    pub fn new(kind: &'static str, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            code,
            message: message.into(),
            diagnostics: Vec::new(),
        }
    }

    pub fn index(label: &str, index: f64) -> Self {
        Self::new(
            "index",
            "scene.index_out_of_range",
            format!("{label} index {index} is out of range"),
        )
    }

    pub fn options(message: impl Into<String>) -> Self {
        Self::new("options", "options.invalid", message)
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn limit_exceeded(limit: usize, actual: usize) -> Self {
        Self::new(
            "limitExceeded",
            "export.limit_exceeded",
            format!("output bytes exceed the limit of {limit} (at least {actual} bytes required)"),
        )
    }

    pub fn for_export(mut self) -> Self {
        if self.code == "import.limit_exceeded" {
            self.code = "export.limit_exceeded";
        }
        self
    }

    pub fn with_postprocess_diagnostics(mut self, rows: Vec<PostProcessDiagnostic>) -> Self {
        self.diagnostics.extend(
            rows.into_iter()
                .map(|row| Diagnostic::warning(row.code, row.message)),
        );
        self
    }
}

impl From<ImportError> for Failure {
    fn from(error: ImportError) -> Self {
        let code = error.code();
        let kind = match (code, error.kind()) {
            ("import.limit_exceeded", _) => "limitExceeded",
            ("import.cancelled", _) => "cancelled",
            (_, ImportErrorKind::Validation(_)) => "validation",
            (_, ImportErrorKind::Processing(source)) => {
                if let Some(source) = source.downcast_ref::<PostProcessError>() {
                    let mut failure = Self::from(source);
                    failure.diagnostics = error.diagnostics().to_vec();
                    return failure;
                }
                "postprocess"
            }
            _ => "import",
        };
        Self {
            kind,
            code,
            message: error.to_string(),
            diagnostics: error.diagnostics().to_vec(),
        }
    }
}

impl From<&PostProcessError> for Failure {
    fn from(error: &PostProcessError) -> Self {
        let kind = match error.kind() {
            PostProcessErrorKind::Cancelled => "cancelled",
            PostProcessErrorKind::Validation(_) => "validation",
            _ => "postprocess",
        };
        Self::new(kind, error.code(), error.to_string())
    }
}

impl From<PostProcessError> for Failure {
    fn from(error: PostProcessError) -> Self {
        Self::from(&error)
    }
}

impl From<EvalError> for Failure {
    fn from(error: EvalError) -> Self {
        let kind = match error {
            EvalError::Cancelled => "cancelled",
            EvalError::LimitExceeded(_) => "limitExceeded",
            EvalError::Validation(_) => "validation",
            _ => "eval",
        };
        Self::new(kind, error.code(), error.to_string())
    }
}

impl From<ExportError> for Failure {
    fn from(error: ExportError) -> Self {
        let kind = match error.kind() {
            ExportErrorKind::Cancelled => "cancelled",
            ExportErrorKind::Validation(_) => "validation",
            _ => "export",
        };
        Self::new(kind, error.code(), error.to_string())
    }
}

impl From<ValidationError> for Failure {
    fn from(error: ValidationError) -> Self {
        Self::new("validation", "scene.validation", error.to_string())
    }
}

impl From<Failure> for JsValue {
    fn from(error: Failure) -> Self {
        let value = Error::new(&error.message);
        value.set_name("BaoziError");
        let rows =
            serialize(&diagnostics(&error.diagnostics)).unwrap_or_else(|_| Array::new().into());
        for (key, field) in [
            ("kind", JsValue::from_str(error.kind)),
            ("code", JsValue::from_str(error.code)),
            ("diagnostics", rows),
        ] {
            let _ = Reflect::set(value.as_ref(), &JsValue::from_str(key), &field);
        }
        value.into()
    }
}

pub(crate) fn serialize(
    value: &(impl Serialize + ?Sized),
) -> Result<JsValue, serde_wasm_bindgen::Error> {
    value.serialize(
        &serde_wasm_bindgen::Serializer::new()
            .serialize_missing_as_null(true)
            .serialize_maps_as_objects(true),
    )
}

pub(crate) fn encode(value: &(impl Serialize + ?Sized)) -> Result<JsValue, JsValue> {
    Ok(serialize(value)
        .map_err(|error| Failure::new("internal", "binding.serialization", error.to_string()))?)
}

#[cfg(test)]
mod tests {
    use baozi::postprocess::PostProcessPass;
    use baozi::{ImportLimits, PassContext, Pipeline, Scene};

    use super::*;
    use crate::scene::SceneState;

    struct WarnThenFail;

    impl PostProcessPass for WarnThenFail {
        fn name(&self) -> &'static str {
            "test.warn_then_fail"
        }

        fn run(
            &self,
            _: &mut Scene,
            context: &mut PassContext<'_>,
        ) -> Result<(), PostProcessError> {
            context.warn(self.name(), "recorded before failure");
            Err(PostProcessError::invalid("processing failed"))
        }
    }

    #[test]
    fn conditioning_error_includes_diagnostics_emitted_before_failure() {
        let mut state = SceneState {
            scene: Scene::default(),
            limits: ImportLimits::default(),
        };
        let error = state
            .condition(Pipeline::new().with(WarnThenFail))
            .unwrap_err();

        assert_eq!(error.kind, "postprocess");
        assert_eq!(error.diagnostics.len(), 1);
        assert_eq!(error.diagnostics[0].code, "test.warn_then_fail");
        assert_eq!(error.diagnostics[0].location, None);
    }
}
