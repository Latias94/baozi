use std::fmt::Write;

use baozi::{
    AssetObservation, DiagnosticView, ImportLimits, ObservedAsset as CoreObservation, Severity,
};
use pyo3::exceptions::PyMemoryError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyList, PyString};

use crate::repr_option;
use crate::scene::Scene;

#[derive(Clone)]
#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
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
#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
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
    rows.iter().map(diagnostic).collect()
}

fn diagnostic(row: &impl DiagnosticView) -> Diagnostic {
    Diagnostic {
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
    }
}

#[derive(Clone)]
#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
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
            AssetObservation::Loaded { byte_len, .. } => ("loaded", Some(byte_len)),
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

#[pyclass(frozen, module = "baozi3d._baozi3d")]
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

/// A self-contained encoded asset and its export diagnostics.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct ExportBytesResult {
    bytes: Py<PyBytes>,
    format: Py<PyString>,
    diagnostics: Vec<Py<Diagnostic>>,
    repr: Py<PyString>,
}

impl ExportBytesResult {
    pub(crate) fn new(
        py: Python<'_>,
        name: &str,
        data: &[u8],
        report: baozi::ExportReport,
    ) -> PyResult<Self> {
        let bytes = PyBytes::new_with(py, data.len(), |output| {
            output.copy_from_slice(data);
            Ok(())
        })?
        .unbind();
        let format = if report.format.id == "gltf"
            && name
                .rsplit_once('.')
                .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("glb"))
        {
            "glb"
        } else {
            report.format.id
        };
        let mut diagnostics_objects = Vec::new();
        diagnostics_objects
            .try_reserve_exact(report.diagnostics.len())
            .map_err(|_| PyMemoryError::new_err("could not allocate export diagnostics"))?;
        for row in &report.diagnostics {
            diagnostics_objects.push(Py::new(py, diagnostic(row))?);
        }
        let mut repr = String::new();
        // Format IDs are ASCII identifiers and the diagnostic count fits in 20 decimal digits.
        repr.try_reserve_exact(format.len() + 64)
            .map_err(|_| PyMemoryError::new_err("could not allocate export result repr"))?;
        write!(
            repr,
            "ExportBytesResult(format=\"{format}\", diagnostics={})",
            diagnostics_objects.len()
        )
        .expect("writing to a String succeeds");
        Ok(Self {
            bytes,
            format: PyString::from_bytes(py, format.as_bytes())?.unbind(),
            diagnostics: diagnostics_objects,
            repr: PyString::from_bytes(py, repr.as_bytes())?.unbind(),
        })
    }
}

#[pymethods]
impl ExportBytesResult {
    #[getter]
    fn bytes(&self, py: Python<'_>) -> Py<PyBytes> {
        self.bytes.clone_ref(py)
    }

    #[getter]
    fn format(&self, py: Python<'_>) -> Py<PyString> {
        self.format.clone_ref(py)
    }

    #[getter]
    fn diagnostics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        PyList::new(
            py,
            self.diagnostics
                .iter()
                .map(|diagnostic| diagnostic.bind(py)),
        )
    }

    fn __bytes__(&self, py: Python<'_>) -> Py<PyBytes> {
        self.bytes(py)
    }

    fn __repr__(&self, py: Python<'_>) -> Py<PyString> {
        self.repr.clone_ref(py)
    }
}

#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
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
