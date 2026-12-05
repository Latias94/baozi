use baozi::eval::audit::{
    AuditFinding as CoreFinding, AuditMetrics as CoreMetrics, AuditReport as CoreReport,
    ImageAuditEntry as CoreImage,
};
use pyo3::prelude::*;
use pyo3::types::PyTuple;

use super::contact::ContactAuditReport;

/// Delivery findings and physical measurements for the requested scene pose.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct AuditReport {
    report: CoreReport,
    contacts: Option<Py<ContactAuditReport>>,
    #[pyo3(get)]
    pose_at: Option<f64>,
    #[pyo3(get)]
    clip_index: Option<u32>,
    #[pyo3(get)]
    clip_name: Option<String>,
}

impl AuditReport {
    pub(super) fn new(
        py: Python<'_>,
        mut report: CoreReport,
        pose_at: Option<f64>,
        clip_index: Option<u32>,
        clip_name: Option<String>,
    ) -> PyResult<Self> {
        let contacts = report
            .contacts
            .take()
            .map(|contacts| Py::new(py, ContactAuditReport(contacts)))
            .transpose()?;
        Ok(Self {
            report,
            contacts,
            pose_at,
            clip_index,
            clip_name,
        })
    }
}

#[pymethods]
impl AuditReport {
    #[getter]
    fn target(&self) -> &'static str {
        self.report.target.as_str()
    }

    #[getter]
    fn metrics(&self) -> AuditMetrics {
        (&self.report.metrics).into()
    }

    #[getter]
    fn findings<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, self.report.findings.iter().map(AuditFinding::from))
    }

    #[getter]
    fn images<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(
            py,
            self.report
                .images
                .iter()
                .map(|image| ImageAuditEntry::new(py, image).and_then(|entry| Py::new(py, entry)))
                .collect::<PyResult<Vec<_>>>()?,
        )
    }

    #[getter]
    fn contacts(&self, py: Python<'_>) -> Option<Py<ContactAuditReport>> {
        self.contacts
            .as_ref()
            .map(|contacts| contacts.clone_ref(py))
    }

    #[getter]
    fn has_errors(&self) -> bool {
        self.report.has_errors()
    }

    #[getter]
    fn has_warnings(&self) -> bool {
        self.report.has_warnings()
    }

    #[getter]
    fn error_count(&self) -> usize {
        self.report.error_count()
    }

    #[getter]
    fn warning_count(&self) -> usize {
        self.report.warning_count()
    }

    #[getter]
    fn info_count(&self) -> usize {
        self.report.info_count()
    }
}

/// One delivery or contact finding with a stable code and optional measured value.
#[pyclass(frozen, get_all, module = "baozi3d._baozi3d")]
struct AuditFinding {
    severity: &'static str,
    code: &'static str,
    message: String,
    metric: Option<f64>,
    hint: Option<String>,
}

impl From<&CoreFinding> for AuditFinding {
    fn from(finding: &CoreFinding) -> Self {
        Self {
            severity: finding.severity.as_str(),
            code: finding.code,
            message: finding.message.clone(),
            metric: finding.metric,
            hint: finding.hint.clone(),
        }
    }
}

/// Base topology counts and world bounds in meters at the audited pose.
#[pyclass(frozen, get_all, module = "baozi3d._baozi3d")]
struct AuditMetrics {
    stored_vertices: usize,
    stored_triangles: usize,
    evaluated_vertices: usize,
    evaluated_triangles: usize,
    mesh_count: usize,
    instance_count: usize,
    material_count: usize,
    image_count: usize,
    total_image_bytes: usize,
    is_watertight: bool,
    boundary_edges: usize,
    non_manifold_edges: usize,
    non_manifold_vertices: usize,
    inconsistent_winding_edges: usize,
    degenerate_triangles: usize,
    duplicate_triangles: usize,
    surface_area: f64,
    signed_volume: f64,
    unit_scale_to_meters: f64,
    bounds_min_meters: Option<(f64, f64, f64)>,
    bounds_max_meters: Option<(f64, f64, f64)>,
    extents_meters: Option<(f64, f64, f64)>,
    min_up_meters: Option<f64>,
    max_extent_meters: Option<f64>,
}

impl From<&CoreMetrics> for AuditMetrics {
    fn from(metrics: &CoreMetrics) -> Self {
        Self {
            stored_vertices: metrics.stored_vertices,
            stored_triangles: metrics.stored_triangles,
            evaluated_vertices: metrics.evaluated_vertices,
            evaluated_triangles: metrics.evaluated_triangles,
            mesh_count: metrics.mesh_count,
            instance_count: metrics.instance_count,
            material_count: metrics.material_count,
            image_count: metrics.image_count,
            total_image_bytes: metrics.total_image_bytes,
            is_watertight: metrics.is_watertight,
            boundary_edges: metrics.boundary_edges,
            non_manifold_edges: metrics.non_manifold_edges,
            non_manifold_vertices: metrics.non_manifold_vertices,
            inconsistent_winding_edges: metrics.inconsistent_winding_edges,
            degenerate_triangles: metrics.degenerate_triangles,
            duplicate_triangles: metrics.duplicate_triangles,
            surface_area: metrics.surface_area,
            signed_volume: metrics.signed_volume,
            unit_scale_to_meters: metrics.unit_scale_to_meters,
            bounds_min_meters: metrics.bounds_min_meters.map(Into::into),
            bounds_max_meters: metrics.bounds_max_meters.map(Into::into),
            extents_meters: metrics.extents_meters.map(Into::into),
            min_up_meters: metrics.min_up_meters,
            max_extent_meters: metrics.max_extent_meters,
        }
    }
}

/// Image header and delivery properties, without decoding image pixels.
#[pyclass(frozen, get_all, module = "baozi3d._baozi3d")]
struct ImageAuditEntry {
    index: usize,
    name: Option<String>,
    format: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    encoded_bytes: usize,
    is_external_uri: bool,
    is_ktx2: bool,
    is_power_of_two: Option<bool>,
    usages: Py<PyTuple>,
}

impl ImageAuditEntry {
    fn new(py: Python<'_>, image: &CoreImage) -> PyResult<Self> {
        Ok(Self {
            index: image.index,
            name: image.name.clone(),
            format: image.format.clone(),
            width: image.width,
            height: image.height,
            encoded_bytes: image.encoded_bytes,
            is_external_uri: image.is_external_uri,
            is_ktx2: image.is_ktx2,
            is_power_of_two: image.is_power_of_two,
            usages: PyTuple::new(py, image.usages.iter().copied())?.unbind(),
        })
    }
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<AuditReport>()?;
    module.add_class::<AuditMetrics>()?;
    module.add_class::<AuditFinding>()?;
    module.add_class::<ImageAuditEntry>()
}
