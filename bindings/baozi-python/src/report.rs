use baozi::{
    AssetObservation, DiagnosticView, ImportLimits, ObservedAsset as CoreObservation, Severity,
};
use pyo3::prelude::*;

use crate::repr_option;
use crate::scene::Scene;

#[derive(Clone)]
#[pyclass(frozen, module = "baozi._baozi", get_all)]
pub(crate) struct SourceLocation {
    path: Option<String>,
    line: Option<usize>,
    column: Option<usize>,
    byte_span: Option<(usize, usize)>,
}

#[pymethods]
impl SourceLocation {
    fn __repr__(&self) -> String {
        format!(
            "SourceLocation(path={}, line={}, column={}, byte_span={})",
            repr_option(self.path.as_deref()),
            repr_option(self.line),
            repr_option(self.column),
            repr_option(self.byte_span),
        )
    }
}

#[derive(Clone)]
#[pyclass(frozen, module = "baozi._baozi", get_all)]
pub(crate) struct Diagnostic {
    severity: &'static str,
    code: &'static str,
    message: String,
    location: Option<SourceLocation>,
}

#[pymethods]
impl Diagnostic {
    fn __repr__(&self) -> String {
        format!(
            "Diagnostic(severity={:?}, code={:?})",
            self.severity, self.code
        )
    }
}

pub(crate) fn diagnostics(rows: &[impl DiagnosticView]) -> Vec<Diagnostic> {
    rows.iter()
        .map(|row| Diagnostic {
            severity: match row.severity() {
                Severity::Info => "info",
                Severity::Warning => "warning",
                Severity::Error => "error",
            },
            code: row.code(),
            message: row.message().into(),
            location: row.location().map(|location| SourceLocation {
                path: location.path.as_ref().map(ToString::to_string),
                line: location.line,
                column: location.column,
                byte_span: location
                    .byte_span
                    .as_ref()
                    .map(|span| (span.start, span.end)),
            }),
        })
        .collect()
}

#[derive(Clone)]
#[pyclass(frozen, module = "baozi._baozi", get_all)]
pub(crate) struct ObservedAsset {
    path: String,
    status: &'static str,
    bytes: Option<u64>,
}

#[pymethods]
impl ObservedAsset {
    fn __repr__(&self) -> String {
        format!(
            "ObservedAsset(path={:?}, status={:?}, bytes={})",
            self.path,
            self.status,
            repr_option(self.bytes),
        )
    }
}

impl From<&CoreObservation> for ObservedAsset {
    fn from(asset: &CoreObservation) -> Self {
        let (status, bytes) = match asset.status {
            AssetObservation::Loaded { byte_len } => ("loaded", Some(byte_len)),
            AssetObservation::Missing => ("missing", None),
            _ => ("failed", None),
        };
        Self {
            path: asset.path.to_string(),
            status,
            bytes,
        }
    }
}

#[pyclass(frozen, module = "baozi._baozi")]
pub(crate) struct ImportReport {
    scene: Py<Scene>,
    #[pyo3(get)]
    format: &'static str,
    #[pyo3(get)]
    diagnostics: Vec<Diagnostic>,
    #[pyo3(get)]
    observed_assets: Vec<ObservedAsset>,
}

impl ImportReport {
    pub fn new(
        py: Python<'_>,
        report: baozi::ImportReport,
        limits: ImportLimits,
    ) -> PyResult<Self> {
        let format = report.format.id;
        let diagnostics = diagnostics(&report.diagnostics);
        let observed_assets = report
            .observed_assets
            .iter()
            .map(ObservedAsset::from)
            .collect();
        let scene = Py::new(py, Scene::new(report.into_scene(), limits, Vec::new()))?;
        Ok(Self {
            scene,
            format,
            diagnostics,
            observed_assets,
        })
    }
}

#[pymethods]
impl ImportReport {
    fn __repr__(&self) -> String {
        format!(
            "ImportReport(format={:?}, diagnostics={}, observed_assets={})",
            self.format,
            self.diagnostics.len(),
            self.observed_assets.len(),
        )
    }

    #[getter]
    fn scene(&self, py: Python<'_>) -> Py<Scene> {
        self.scene.clone_ref(py)
    }
}

#[pyclass(frozen, module = "baozi._baozi", get_all)]
pub(crate) struct ExportReport {
    format: &'static str,
    diagnostics: Vec<Diagnostic>,
    written_sidecars: Vec<String>,
}

#[pymethods]
impl ExportReport {
    fn __repr__(&self) -> String {
        format!(
            "ExportReport(format={:?}, diagnostics={}, written_sidecars={})",
            self.format,
            self.diagnostics.len(),
            self.written_sidecars.len(),
        )
    }
}

impl From<baozi::ExportReport> for ExportReport {
    fn from(report: baozi::ExportReport) -> Self {
        Self {
            format: report.format.id,
            diagnostics: diagnostics(&report.diagnostics),
            written_sidecars: report.written_sidecars,
        }
    }
}
