use std::collections::BTreeMap;

use baozi::Scene;
use baozi::eval::audit::{
    KinematicSweepCollision as CoreCollision, KinematicSweepConfig,
    KinematicSweepReport as CoreReport, analyze_kinematic_sweep,
};
use pyo3::prelude::*;
use pyo3::types::PyTuple;

use crate::{control::CancellationToken, error};

pub(crate) fn run(
    py: Python<'_>,
    scene: &Scene,
    samples_per_joint: usize,
    check_pairs: bool,
    exempt_direct_joint_neighbors: bool,
    mating_exemptions: Option<&Bound<'_, PyAny>>,
    cancellation: Option<&Bound<'_, CancellationToken>>,
) -> PyResult<KinematicSweepReport> {
    let cancellation = cancellation.map(|token| &token.get().0);
    let mut config = KinematicSweepConfig::default().with_samples_per_joint(samples_per_joint);
    config.check_pairs = check_pairs;
    config.exempt_direct_joint_neighbors = exempt_direct_joint_neighbors;
    let memory = config.contacts.max_memory_bytes;
    let exemptions = mating_exemptions
        .map(|items| super::collect_handles(py, items, memory, cancellation))
        .transpose()?;
    py.detach(|| {
        if let Some(items) = exemptions {
            config.contacts.read_scene_metadata_exemptions = false;
            config.contacts.mating_exemptions =
                super::contact::copy_exemptions(&items, memory, cancellation)?;
        }
        analyze_kinematic_sweep(scene, &config, cancellation)
    })
    .map(KinematicSweepReport)
    .map_err(|err| error::eval(py, err))
}

/// Coverage and intersections from discrete samples of an articulated scene.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct KinematicSweepReport(CoreReport);

#[pymethods]
impl KinematicSweepReport {
    #[getter]
    fn coverage(&self) -> &'static str {
        match self.0.coverage {
            baozi::eval::audit::SweepCoverage::Sampled => "sampled",
            _ => "unknown",
        }
    }

    #[getter]
    fn passed(&self) -> bool {
        self.0.passed
    }

    #[getter]
    fn incomplete(&self) -> bool {
        self.0.incomplete
    }

    #[getter]
    fn incomplete_reason(&self) -> Option<&str> {
        self.0.incomplete_reason.as_deref()
    }

    #[getter]
    fn movable_joints(&self) -> Vec<String> {
        self.0.movable_joints.clone()
    }

    #[getter]
    fn samples_per_joint(&self) -> usize {
        self.0.samples_per_joint
    }

    #[getter]
    fn pose_evaluations(&self) -> usize {
        self.0.pose_evaluations
    }

    #[getter]
    fn max_step_rad(&self) -> Option<f64> {
        self.0.max_step_rad
    }

    #[getter]
    fn max_step_m(&self) -> Option<f64> {
        self.0.max_step_m
    }

    #[getter]
    fn collisions<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(
            py,
            self.0.collisions.iter().map(KinematicSweepCollision::from),
        )
    }
}

/// One intersection at a sampled joint pose.
#[pyclass(frozen, get_all, module = "baozi3d._baozi3d")]
struct KinematicSweepCollision {
    pose_label: String,
    joint_values: BTreeMap<String, f64>,
    body_a: usize,
    body_b: usize,
    node_a: u32,
    node_b: u32,
    label_a: Option<String>,
    label_b: Option<String>,
    is_direct_joint_neighbor: bool,
    min_surface_distance_m: f64,
    classification: &'static str,
}

impl From<&CoreCollision> for KinematicSweepCollision {
    fn from(collision: &CoreCollision) -> Self {
        Self {
            pose_label: collision.pose_label.clone(),
            joint_values: collision.joint_values.clone(),
            body_a: collision.body_a,
            body_b: collision.body_b,
            node_a: collision.node_a.0,
            node_b: collision.node_b.0,
            label_a: collision.label_a.clone(),
            label_b: collision.label_b.clone(),
            is_direct_joint_neighbor: collision.is_direct_joint_neighbor,
            min_surface_distance_m: collision.min_surface_distance_m,
            classification: "intersecting",
        }
    }
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<KinematicSweepReport>()?;
    module.add_class::<KinematicSweepCollision>()
}
