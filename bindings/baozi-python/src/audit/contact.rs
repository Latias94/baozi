use std::sync::Arc;

use baozi::eval::{
    ContactAuditConfig, ContactAuditReport as CoreContactReport, ContactBody as CoreBody,
    ContactClassification, ContactDiagnostics as CoreDiagnostics,
    ContactMatingExemption as CoreExemption, ContactPairReport as CorePair,
    ContactStatusCounts as CoreCounts, ContactUnknownReason,
};
use baozi::model::MatingRelation;
use baozi::scene::NodeId;
use baozi::{CancellationToken, EvalError};
use pyo3::prelude::*;
use pyo3::types::{PyString, PyTuple};

use crate::{error, extract};

const METADATA_MATING_BAND_METERS: f64 = 0.0002;

/// A bounded mating declaration in one scene's node ID space.
#[derive(Clone)]
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct ContactMatingExemption(Arc<CoreExemption>);

impl From<MatingRelation> for ContactMatingExemption {
    fn from(relation: MatingRelation) -> Self {
        Self(Arc::new(CoreExemption {
            target_leaf_nodes: relation.target_leaf_nodes,
            child_leaf_nodes: relation.child_leaf_nodes,
            reference_node: relation.reference_node,
            plane_point_local: relation.plane_point_local,
            plane_normal_local: relation.plane_normal_local,
            u_axis_local: relation.u_axis_local,
            v_axis_local: relation.v_axis_local,
            footprint_min_uv: relation.footprint_min_uv,
            footprint_max_uv: relation.footprint_max_uv,
            expected_gap_meters: relation.expected_gap_meters,
            band_tolerance_meters: METADATA_MATING_BAND_METERS,
            label: Some(relation.label),
        }))
    }
}

#[pymethods]
impl ContactMatingExemption {
    #[new]
    #[pyo3(signature = (*, target_leaf_nodes, child_leaf_nodes, reference_node, plane_point_local, plane_normal_local, u_axis_local, v_axis_local, footprint_min_uv, footprint_max_uv, expected_gap_meters, band_tolerance_meters=0.0002, label=None))]
    #[allow(
        clippy::too_many_arguments,
        reason = "public Python declaration fields"
    )]
    fn new(
        target_leaf_nodes: &Bound<'_, PyAny>,
        child_leaf_nodes: &Bound<'_, PyAny>,
        reference_node: u32,
        plane_point_local: [f64; 3],
        plane_normal_local: [f64; 3],
        u_axis_local: [f64; 3],
        v_axis_local: [f64; 3],
        footprint_min_uv: [f64; 2],
        footprint_max_uv: [f64; 2],
        expected_gap_meters: f64,
        band_tolerance_meters: f64,
        label: Option<&Bound<'_, PyString>>,
    ) -> PyResult<Self> {
        let config = ContactAuditConfig::default();
        let mut remaining = config.max_memory_bytes - size_of::<CoreExemption>();
        let py = target_leaf_nodes.py();
        let exceeded = || error::eval(py, EvalError::LimitExceeded("contact mating exemptions"));
        let mut nodes = |input: &Bound<'_, PyAny>| {
            extract::sequence(
                input,
                config.max_bodies,
                &mut remaining,
                exceeded,
                |node, _| node.extract().map(NodeId::new),
            )
        };
        let target_leaf_nodes = nodes(target_leaf_nodes)?;
        let child_leaf_nodes = nodes(child_leaf_nodes)?;
        let label = label
            .map(|text| extract::text(text, &mut remaining, exceeded))
            .transpose()?;
        Ok(Self(Arc::new(CoreExemption {
            target_leaf_nodes,
            child_leaf_nodes,
            reference_node: NodeId::new(reference_node),
            plane_point_local,
            plane_normal_local,
            u_axis_local,
            v_axis_local,
            footprint_min_uv,
            footprint_max_uv,
            expected_gap_meters,
            band_tolerance_meters,
            label,
        })))
    }

    #[getter]
    fn target_leaf_nodes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, self.0.target_leaf_nodes.iter().map(|node| node.0))
    }

    #[getter]
    fn child_leaf_nodes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, self.0.child_leaf_nodes.iter().map(|node| node.0))
    }

    #[getter]
    fn reference_node(&self) -> u32 {
        self.0.reference_node.0
    }

    #[getter]
    fn plane_point_local(&self) -> (f64, f64, f64) {
        self.0.plane_point_local.into()
    }

    #[getter]
    fn plane_normal_local(&self) -> (f64, f64, f64) {
        self.0.plane_normal_local.into()
    }

    #[getter]
    fn u_axis_local(&self) -> (f64, f64, f64) {
        self.0.u_axis_local.into()
    }

    #[getter]
    fn v_axis_local(&self) -> (f64, f64, f64) {
        self.0.v_axis_local.into()
    }

    #[getter]
    fn footprint_min_uv(&self) -> (f64, f64) {
        self.0.footprint_min_uv.into()
    }

    #[getter]
    fn footprint_max_uv(&self) -> (f64, f64) {
        self.0.footprint_max_uv.into()
    }

    #[getter]
    fn expected_gap_meters(&self) -> f64 {
        self.0.expected_gap_meters
    }

    #[getter]
    fn band_tolerance_meters(&self) -> f64 {
        self.0.band_tolerance_meters
    }

    #[getter]
    fn label(&self) -> Option<&str> {
        self.0.label.as_deref()
    }
}

/// Charges the full owned byte footprint of a contact mating exemption against `remaining`.
pub(super) fn charge_exemption_bytes(
    remaining: &mut usize,
    item: &ContactMatingExemption,
) -> Result<(), EvalError> {
    let source = item.0.as_ref();
    charge(remaining, 1, size_of::<CoreExemption>())?;
    charge(
        remaining,
        source.target_leaf_nodes.len(),
        size_of::<baozi::scene::NodeId>(),
    )?;
    charge(
        remaining,
        source.child_leaf_nodes.len(),
        size_of::<baozi::scene::NodeId>(),
    )?;
    if let Some(label) = &source.label {
        charge(remaining, label.len(), 1)?;
    }
    Ok(())
}

/// Copies borrowed declarations only after detaching, within the contact memory allowance.
pub(super) fn copy_exemptions(
    items: &[ContactMatingExemption],
    max_memory_bytes: usize,
    cancellation: Option<&CancellationToken>,
) -> Result<Vec<CoreExemption>, EvalError> {
    super::check_cancelled(cancellation)?;
    let mut remaining = max_memory_bytes;
    charge(&mut remaining, items.len(), size_of::<CoreExemption>())?;
    let mut exemptions = Vec::new();
    exemptions.try_reserve_exact(items.len())?;
    for item in items {
        super::check_cancelled(cancellation)?;
        let source = item.0.as_ref();
        let target_leaf_nodes =
            copy_nodes(&source.target_leaf_nodes, &mut remaining, cancellation)?;
        let child_leaf_nodes = copy_nodes(&source.child_leaf_nodes, &mut remaining, cancellation)?;
        let label = source
            .label
            .as_ref()
            .map(|label| {
                charge(&mut remaining, label.len(), 1)?;
                let mut copied = String::new();
                copied.try_reserve_exact(label.len())?;
                copied.push_str(label);
                Ok::<_, EvalError>(copied)
            })
            .transpose()?;
        exemptions.push(CoreExemption {
            target_leaf_nodes,
            child_leaf_nodes,
            reference_node: source.reference_node,
            plane_point_local: source.plane_point_local,
            plane_normal_local: source.plane_normal_local,
            u_axis_local: source.u_axis_local,
            v_axis_local: source.v_axis_local,
            footprint_min_uv: source.footprint_min_uv,
            footprint_max_uv: source.footprint_max_uv,
            expected_gap_meters: source.expected_gap_meters,
            band_tolerance_meters: source.band_tolerance_meters,
            label,
        });
    }
    super::check_cancelled(cancellation)?;
    Ok(exemptions)
}

fn charge(remaining: &mut usize, count: usize, bytes_per_item: usize) -> Result<(), EvalError> {
    *remaining = count
        .checked_mul(bytes_per_item)
        .and_then(|bytes| remaining.checked_sub(bytes))
        .ok_or(EvalError::LimitExceeded("contact mating exemptions"))?;
    Ok(())
}

fn copy_nodes(
    source: &[NodeId],
    remaining: &mut usize,
    cancellation: Option<&CancellationToken>,
) -> Result<Vec<NodeId>, EvalError> {
    charge(remaining, source.len(), size_of::<NodeId>())?;
    let mut nodes = Vec::new();
    nodes.try_reserve_exact(source.len())?;
    for chunk in source.chunks(1024) {
        super::check_cancelled(cancellation)?;
        nodes.extend_from_slice(chunk);
    }
    Ok(nodes)
}

/// Physical contact classifications and bounded evidence from one audit.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct ContactAuditReport(pub(super) CoreContactReport);

#[pymethods]
impl ContactAuditReport {
    #[getter]
    fn body_count(&self) -> usize {
        self.0.body_count
    }

    #[getter]
    fn bodies<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, self.0.bodies.iter().copied().map(ContactBody::from))
    }

    #[getter]
    fn pairs<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, self.0.pairs.iter().map(ContactPairReport::from))
    }

    #[getter]
    fn status_counts(&self) -> ContactStatusCounts {
        self.0.status_counts.into()
    }

    #[getter]
    fn non_exempted_near_gaps(&self) -> u64 {
        self.0.non_exempted_near_gaps
    }

    #[getter]
    fn unexamined_pairs(&self) -> u64 {
        self.0.unexamined_pairs
    }

    #[getter]
    fn candidate_pairs(&self) -> usize {
        self.0.candidate_pairs
    }

    #[getter]
    fn triangle_checks(&self) -> usize {
        self.0.triangle_checks
    }

    #[getter]
    fn incomplete(&self) -> bool {
        self.0.incomplete
    }

    #[getter]
    fn diagnostics(&self) -> ContactDiagnostics {
        self.0.diagnostics.into()
    }
}

/// One visible mesh occurrence in contact analysis.
#[pyclass(frozen, get_all, module = "baozi3d._baozi3d")]
struct ContactBody {
    mesh: u32,
    instance: Option<u32>,
    node: Option<u32>,
    placement_index: usize,
    deformed: bool,
}

impl From<CoreBody> for ContactBody {
    fn from(body: CoreBody) -> Self {
        Self {
            mesh: body.mesh.0,
            instance: body.instance.map(|id| id.0),
            node: body.node.map(|id| id.0),
            placement_index: body.placement_index,
            deformed: body.deformed,
        }
    }
}

/// Physical classification and any witnesses retained for a pair of bodies.
#[pyclass(frozen, get_all, module = "baozi3d._baozi3d")]
struct ContactPairReport {
    body_a: usize,
    body_b: usize,
    classification: &'static str,
    min_surface_distance_m: Option<f64>,
    containment_clearance_m: Option<f64>,
    witness_a: Option<(f64, f64, f64)>,
    witness_b: Option<(f64, f64, f64)>,
    exempted_mating: bool,
    unknown_reason: Option<&'static str>,
    error_bound_m: f64,
}

impl From<&CorePair> for ContactPairReport {
    fn from(pair: &CorePair) -> Self {
        Self {
            body_a: pair.body_a,
            body_b: pair.body_b,
            classification: match pair.classification {
                ContactClassification::Disjoint => "disjoint",
                ContactClassification::Contact => "contact",
                ContactClassification::NearGap => "near_gap",
                ContactClassification::Intersecting => "intersecting",
                _ => "unknown",
            },
            min_surface_distance_m: pair.min_surface_distance_m,
            containment_clearance_m: pair.containment_clearance_m,
            witness_a: pair.witness_a.map(Into::into),
            witness_b: pair.witness_b.map(Into::into),
            exempted_mating: pair.exempted_mating,
            unknown_reason: pair.unknown_reason.map(|reason| match reason {
                ContactUnknownReason::BudgetExceeded => "budget_exceeded",
                ContactUnknownReason::DegenerateGeometry => "degenerate_geometry",
                ContactUnknownReason::NumericIndeterminate => "numeric_indeterminate",
                ContactUnknownReason::UnsupportedPrimitive => "unsupported_primitive",
                _ => "unknown",
            }),
            error_bound_m: pair.error_bound_m,
        }
    }
}

/// Counts for all body pairs, independent of the retained example limit.
#[pyclass(frozen, get_all, module = "baozi3d._baozi3d")]
struct ContactStatusCounts {
    intersecting: u64,
    unknown: u64,
    near_gap: u64,
    contact: u64,
    disjoint: u64,
}

impl From<CoreCounts> for ContactStatusCounts {
    fn from(counts: CoreCounts) -> Self {
        Self {
            intersecting: counts.intersecting,
            unknown: counts.unknown,
            near_gap: counts.near_gap,
            contact: counts.contact,
            disjoint: counts.disjoint,
        }
    }
}

/// Counts of mating declarations or pairs that could not be exempted.
#[pyclass(frozen, get_all, module = "baozi3d._baozi3d")]
struct ContactDiagnostics {
    invalid_mating_exemptions: usize,
    deformed_mating_pairs: usize,
}

impl From<CoreDiagnostics> for ContactDiagnostics {
    fn from(diagnostics: CoreDiagnostics) -> Self {
        Self {
            invalid_mating_exemptions: diagnostics.invalid_mating_exemptions,
            deformed_mating_pairs: diagnostics.deformed_mating_pairs,
        }
    }
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<ContactMatingExemption>()?;
    module.add_class::<ContactAuditReport>()?;
    module.add_class::<ContactBody>()?;
    module.add_class::<ContactPairReport>()?;
    module.add_class::<ContactStatusCounts>()?;
    module.add_class::<ContactDiagnostics>()
}
