use std::fmt::Write;

use baozi::eval::quality::MeshQualityReport as CoreMeshQualityReport;
use baozi::export::ExportDiagnostic;
use baozi::postprocess::PostProcessDiagnostic;
use baozi::{
    AssetObservation, Diagnostic as CoreDiagnostic, ImportLimits, ObservedAsset as CoreObservation,
    Severity,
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

impl From<CoreDiagnostic> for Diagnostic {
    fn from(row: CoreDiagnostic) -> Self {
        Self {
            severity: match row.severity {
                Severity::Info => "info",
                Severity::Warning => "warning",
                _ => "error",
            },
            code: row.code,
            message: row.message,
            location: row.location.map(|location| SourceLocation {
                path: location.path.map(|path| path.to_string()),
                line: location.line,
                column: location.column,
                byte_span: location.byte_span.map(|span| (span.start, span.end)),
            }),
        }
    }
}

impl From<PostProcessDiagnostic> for Diagnostic {
    fn from(row: PostProcessDiagnostic) -> Self {
        Self::warning(row.code, row.message)
    }
}

impl From<ExportDiagnostic> for Diagnostic {
    fn from(row: ExportDiagnostic) -> Self {
        Self::warning(row.code, row.message)
    }
}

impl Diagnostic {
    fn warning(code: &'static str, message: String) -> Self {
        Self {
            severity: "warning",
            code,
            message,
            location: None,
        }
    }
}

pub(crate) fn diagnostics(
    py: Python<'_>,
    rows: Vec<impl Into<Diagnostic>>,
) -> PyResult<Vec<Py<Diagnostic>>> {
    let mut objects = Vec::new();
    extend_diagnostics(py, &mut objects, rows)?;
    Ok(objects)
}

pub(crate) fn extend_diagnostics(
    py: Python<'_>,
    objects: &mut Vec<Py<Diagnostic>>,
    rows: Vec<impl Into<Diagnostic>>,
) -> PyResult<()> {
    objects
        .try_reserve_exact(rows.len())
        .map_err(|_| PyMemoryError::new_err("could not allocate diagnostics"))?;
    for (index, row) in rows.into_iter().enumerate() {
        crate::extract::checkpoint(py, index)?;
        objects.push(Py::new(py, row.into())?);
    }
    Ok(())
}

pub(crate) fn diagnostic_list<'py>(
    py: Python<'py>,
    rows: &[Py<Diagnostic>],
) -> PyResult<Bound<'py, PyList>> {
    let list = py.get_type::<PyList>().call0()?.cast_into::<PyList>()?;
    for (index, row) in rows.iter().enumerate() {
        crate::extract::checkpoint(py, index)?;
        list.append(row.bind(py))?;
    }
    Ok(list)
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
    diagnostics: Vec<Py<Diagnostic>>,
    #[pyo3(get)]
    observed_assets: Vec<ObservedAsset>,
    #[pyo3(get)]
    has_warnings: bool,
    #[pyo3(get)]
    has_errors: bool,
}

impl ImportReport {
    pub fn new(
        py: Python<'_>,
        report: baozi::ImportReport,
        limits: ImportLimits,
    ) -> PyResult<Self> {
        let format = report.format.id;
        let has_warnings = report.has_warnings();
        let has_errors = report.has_errors();
        let diagnostics = diagnostics(py, report.diagnostics)?;
        let observed_assets = py.detach(|| {
            report
                .observed_assets
                .iter()
                .map(ObservedAsset::from)
                .collect()
        });
        let scene = Py::new(py, Scene::new(report.scene, limits, Vec::new()))?;
        Ok(Self {
            scene,
            format,
            diagnostics,
            observed_assets,
            has_warnings,
            has_errors,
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

    #[getter]
    fn diagnostics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        diagnostic_list(py, &self.diagnostics)
    }
}

/// Topology and geometric measurements for a scene's base-pose surfaces.
#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
pub(crate) struct MeshQualityReport {
    vertex_count: usize,
    triangle_count: usize,
    boundary_edges: usize,
    non_manifold_edges: usize,
    non_manifold_vertices: usize,
    inconsistent_winding_edges: usize,
    degenerate_triangles: usize,
    duplicate_triangles: usize,
    is_watertight: bool,
    surface_area: f64,
    signed_volume: f64,
}

impl From<CoreMeshQualityReport> for MeshQualityReport {
    fn from(report: CoreMeshQualityReport) -> Self {
        Self {
            vertex_count: report.vertex_count,
            triangle_count: report.triangle_count,
            boundary_edges: report.boundary_edges,
            non_manifold_edges: report.non_manifold_edges,
            non_manifold_vertices: report.non_manifold_vertices,
            inconsistent_winding_edges: report.inconsistent_winding_edges,
            degenerate_triangles: report.degenerate_triangles,
            duplicate_triangles: report.duplicate_triangles,
            is_watertight: report.is_watertight,
            surface_area: report.surface_area,
            signed_volume: report.signed_volume,
        }
    }
}

#[pymethods]
impl MeshQualityReport {
    fn __repr__(&self) -> String {
        let watertight = if self.is_watertight { "True" } else { "False" };
        format!(
            "MeshQualityReport(vertex_count={}, triangle_count={}, boundary_edges={}, is_watertight={watertight})",
            self.vertex_count, self.triangle_count, self.boundary_edges,
        )
    }
}

/// A self-contained encoded asset and its export diagnostics.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct ExportBytesResult {
    bytes: Py<PyBytes>,
    format: Py<PyString>,
    diagnostics: Vec<Py<Diagnostic>>,
    repr: Py<PyString>,
    #[pyo3(get)]
    loss_occurred: bool,
    #[pyo3(get)]
    diagnostics_truncated: bool,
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
        let loss_occurred = report.loss_occurred();
        let diagnostics_truncated = report.diagnostics_truncated();
        let diagnostics = diagnostics(py, report.diagnostics)?;
        let mut repr = String::new();
        // Format IDs are ASCII identifiers and the diagnostic count fits in 20 decimal digits.
        repr.try_reserve_exact(format.len() + 64)
            .map_err(|_| PyMemoryError::new_err("could not allocate export result repr"))?;
        write!(
            repr,
            "ExportBytesResult(format=\"{format}\", diagnostics={})",
            diagnostics.len()
        )
        .map_err(|_| PyMemoryError::new_err("could not format export result repr"))?;
        Ok(Self {
            bytes,
            format: PyString::from_bytes(py, format.as_bytes())?.unbind(),
            diagnostics,
            repr: PyString::from_bytes(py, repr.as_bytes())?.unbind(),
            loss_occurred,
            diagnostics_truncated,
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
        diagnostic_list(py, &self.diagnostics)
    }

    #[getter]
    fn has_losses(&self) -> bool {
        !self.diagnostics.is_empty()
    }

    #[getter]
    fn is_lossless(&self) -> bool {
        self.diagnostics.is_empty()
    }

    fn __bytes__(&self, py: Python<'_>) -> Py<PyBytes> {
        self.bytes(py)
    }

    fn __repr__(&self, py: Python<'_>) -> Py<PyString> {
        self.repr.clone_ref(py)
    }
}

#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct ExportReport {
    #[pyo3(get)]
    format: &'static str,
    diagnostics: Vec<Py<Diagnostic>>,
    #[pyo3(get)]
    written_sidecars: Vec<String>,
    #[pyo3(get)]
    loss_occurred: bool,
    #[pyo3(get)]
    diagnostics_truncated: bool,
}

#[pymethods]
impl ExportReport {
    #[getter]
    fn diagnostics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        diagnostic_list(py, &self.diagnostics)
    }

    #[getter]
    fn has_losses(&self) -> bool {
        !self.diagnostics.is_empty()
    }

    #[getter]
    fn is_lossless(&self) -> bool {
        self.diagnostics.is_empty()
    }

    fn __repr__(&self) -> String {
        format!(
            "ExportReport(format={:?}, diagnostics={}, written_sidecars={})",
            self.format,
            self.diagnostics.len(),
            self.written_sidecars.len(),
        )
    }
}

impl ExportReport {
    pub(crate) fn new(py: Python<'_>, report: baozi::ExportReport) -> PyResult<Self> {
        Ok(Self {
            format: report.format.id,
            loss_occurred: report.loss_occurred(),
            diagnostics_truncated: report.diagnostics_truncated(),
            diagnostics: diagnostics(py, report.diagnostics)?,
            written_sidecars: report.written_sidecars,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_report_error_flag_matches_diagnostic_severity() {
        let mut report = baozi::load_bytes(
            "triangle.obj",
            include_bytes!("../../../fuzz/corpus/obj_import/triangle.obj"),
        )
        .unwrap();
        report
            .diagnostics
            .push(CoreDiagnostic::error("test.error", "example error"));

        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let report = Bound::new(py, ImportReport::new(py, report, ImportLimits::default())?)?;
            assert!(report.getattr("has_errors")?.extract::<bool>()?);
            assert!(!report.getattr("has_warnings")?.extract::<bool>()?);
            Ok(())
        })
        .unwrap();
    }
}
