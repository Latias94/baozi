use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use baozi::eval::{BakeOptions, SceneEvaluator, ScenePose};
use baozi::scene::AnimationClipId;
use baozi::{
    Aabb, EvalError, Exporter, ImportError, ImportLimits, PassContext, Pipeline, PostProcessError,
    Scene as CoreScene,
};
use pyo3::exceptions::PyOverflowError;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyList};

use crate::mesh::Mesh;
use crate::report::{Diagnostic, ExportBytesResult, ExportReport, diagnostic_list, diagnostics};
use crate::{error, options, repr_option};

/// An owned snapshot of a validated scene. Scene edits return a new snapshot.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct Scene {
    inner: Arc<CoreScene>,
    limits: ImportLimits,
    meshes: PyOnceLock<Vec<Py<Mesh>>>,
    diagnostics: Vec<Py<Diagnostic>>,
}

impl Scene {
    pub fn new(scene: CoreScene, limits: ImportLimits, diagnostics: Vec<Py<Diagnostic>>) -> Self {
        Self::snapshot(Arc::new(scene), limits, diagnostics)
    }

    fn snapshot(
        scene: Arc<CoreScene>,
        limits: ImportLimits,
        diagnostics: Vec<Py<Diagnostic>>,
    ) -> Self {
        Self {
            inner: scene,
            limits,
            meshes: PyOnceLock::new(),
            diagnostics,
        }
    }

    fn unchanged_snapshot(&self) -> Self {
        Self::snapshot(Arc::clone(&self.inner), self.limits, Vec::new())
    }

    fn process(&self, py: Python<'_>, pipeline: Pipeline) -> PyResult<Self> {
        let limits = self.limits;
        let (result, rows) = py.detach(|| {
            let mut scene = self.inner.as_ref().clone();
            let mut context = PassContext::new().with_max_diagnostics(limits.max_diagnostics);
            let result = pipeline
                .run_with(&mut scene, &mut context)
                .map_err(ProcessingFailure::Pass)
                .and_then(|()| {
                    limits
                        .validate_scene(&scene)
                        .map_err(ProcessingFailure::Output)
                })
                .map(|()| scene);
            (result, context.into_diagnostics())
        });
        let rows = diagnostics(py, rows)?;
        match result {
            Ok(scene) => Ok(Self::new(scene, limits, rows)),
            Err(ProcessingFailure::Pass(error)) => Err(error::postprocess(py, error, rows)),
            Err(ProcessingFailure::Output(error)) => Err(error::output(
                py,
                error,
                error::OutputDomain::PostProcess,
                rows,
            )),
        }
    }
}

#[pymethods]
impl Scene {
    fn __repr__(&self) -> String {
        format!(
            "Scene(nodes={}, meshes={}, materials={}, animations={})",
            self.inner.nodes.len(),
            self.inner.meshes.len(),
            self.inner.materials.len(),
            self.inner.animations.len(),
        )
    }

    #[getter]
    fn meshes(&self, py: Python<'_>) -> PyResult<Vec<Py<Mesh>>> {
        let meshes = self.meshes.get_or_try_init(py, || -> PyResult<_> {
            (0..self.inner.meshes.len())
                .map(|index| Py::new(py, Mesh::new(Arc::clone(&self.inner), index)))
                .collect()
        })?;
        Ok(meshes.iter().map(|mesh| mesh.clone_ref(py)).collect())
    }

    #[getter]
    fn nodes(&self) -> Vec<Node> {
        let effective_visibility = self.inner.compute_effective_visibility();
        self.inner
            .nodes_iter()
            .map(|(id, node)| Node {
                id: id.0,
                name: node.name.clone(),
                visible: node.visible,
                effective_visible: effective_visibility[id.index()],
                parent: node.parent.map(|id| id.0),
                children: node.children.iter().map(|id| id.0).collect(),
                meshes: node
                    .mesh_instances
                    .iter()
                    .map(|&id| self.inner[id].mesh.0)
                    .collect(),
                local_transform: node.transform.to_matrix().columns,
            })
            .collect()
    }

    #[getter]
    fn diagnostics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        diagnostic_list(py, &self.diagnostics)
    }

    #[getter]
    fn materials(&self) -> Vec<Material> {
        self.inner
            .materials_iter()
            .map(|(id, material)| Material {
                id: id.0,
                name: material.name.clone(),
                shading_model: format!("{:?}", material.shading_model),
                double_sided: material.double_sided,
                base_color: material.pbr_metallic_roughness.as_ref().map(|factors| {
                    let [r, g, b, a] = factors.base_color;
                    (r, g, b, a)
                }),
                metallic: material
                    .pbr_metallic_roughness
                    .as_ref()
                    .map(|factors| factors.metallic),
                roughness: material
                    .pbr_metallic_roughness
                    .as_ref()
                    .map(|factors| factors.roughness),
            })
            .collect()
    }

    #[getter]
    fn animations(&self) -> Vec<Animation> {
        self.inner
            .animations_iter()
            .map(|(id, clip)| Animation {
                id: id.0,
                name: clip.name.clone(),
                duration_seconds: clip.duration,
                channel_count: clip.channels.len(),
            })
            .collect()
    }

    /// Returns the scene-space bounds of authored geometry in the base pose.
    fn compute_bounds(&self, py: Python<'_>) -> Option<Bounds> {
        let scene = self.inner.as_ref();
        py.detach(|| scene.compute_bounds()).map(Bounds::from)
    }

    /// Checks arena references, topology, and payloads.
    fn validate(&self, py: Python<'_>) -> PyResult<()> {
        let scene = self.inner.as_ref();
        py.detach(|| scene.validate())
            .map_err(|err| error::validation(py, err))
    }

    /// Maps the authored features present in this scene to their owning entities.
    fn inspect_features(&self, py: Python<'_>) -> BTreeMap<String, Vec<String>> {
        let scene = self.inner.as_ref();
        py.detach(|| {
            scene
                .inspect_features()
                .iter()
                .map(|(feature, owners)| {
                    (
                        format!("{feature:?}"),
                        owners.iter().map(ToString::to_string).collect(),
                    )
                })
                .collect()
        })
    }

    /// Returns a new scene with the selected conditioning passes applied.
    #[pyo3(signature = (pipeline=None))]
    fn condition(&self, py: Python<'_>, pipeline: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let flags = options::pipeline_flags(pipeline)?;
        if flags.is_empty() {
            return Ok(self.unchanged_snapshot());
        }
        self.process(py, Pipeline::from_flags(flags))
    }

    /// Returns a new scene with its authored bounds centered, grounded, or scaled.
    #[pyo3(signature = (*, anchor="center", target_extent=None, mode="root_transform"))]
    fn normalize(
        &self,
        py: Python<'_>,
        anchor: &str,
        target_extent: Option<f64>,
        mode: &str,
    ) -> PyResult<Self> {
        let Some(normalize) = options::normalization(py, anchor, target_extent, mode)? else {
            return Ok(self.unchanged_snapshot());
        };
        self.process(py, Pipeline::new().with_normalization(normalize))
    }

    /// Evaluates an animation clip and returns a static scene at the requested time.
    fn bake_frame(
        &self,
        py: Python<'_>,
        #[pyo3(from_py_with = clip_index)] clip: AnimationClipId,
        time_seconds: f64,
    ) -> PyResult<Self> {
        let scene = self.inner.as_ref();
        let limits = self.limits;
        match py.detach(|| {
            let baked = bake(scene, clip, time_seconds, limits).map_err(BakeFailure::Eval)?;
            limits
                .validate_scene(&baked)
                .map_err(BakeFailure::Validate)?;
            Ok(baked)
        }) {
            Ok(baked) => Ok(Self::new(baked, limits, Vec::new())),
            Err(BakeFailure::Eval(error)) => Err(error::eval(py, error)),
            Err(BakeFailure::Validate(error)) => Err(error::output(
                py,
                error,
                error::OutputDomain::Eval,
                Vec::new(),
            )),
        }
    }

    /// Encodes a self-contained file selected by the name's extension and returns its diagnostics.
    #[pyo3(signature = (name, *, mode="lenient"))]
    fn export_bytes(
        &self,
        py: Python<'_>,
        name: String,
        mode: &str,
    ) -> PyResult<ExportBytesResult> {
        let mode = options::export_mode(mode)?;
        let scene = self.inner.as_ref();
        let max_diagnostics = self.limits.max_diagnostics;
        let (bytes, report) = py
            .detach(|| {
                Exporter::default()
                    .with_mode(mode)
                    .with_max_diagnostics(max_diagnostics)
                    .export_to_bytes(&name, scene)
            })
            .map_err(|err| error::export(py, err))?;
        ExportBytesResult::new(py, &name, &bytes, report)
    }

    /// Writes a native file and any sidecars required by its format.
    #[pyo3(signature = (path, *, mode="lenient"))]
    fn export_file(&self, py: Python<'_>, path: PathBuf, mode: &str) -> PyResult<ExportReport> {
        let mode = options::export_mode(mode)?;
        let scene = self.inner.as_ref();
        let max_diagnostics = self.limits.max_diagnostics;
        let report = py
            .detach(move || {
                Exporter::default()
                    .with_mode(mode)
                    .with_max_diagnostics(max_diagnostics)
                    .export_to_file(path, scene)
            })
            .map_err(|err| error::export(py, err))?;
        ExportReport::new(py, report)
    }
}

#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
pub(crate) struct Bounds {
    min: (f32, f32, f32),
    max: (f32, f32, f32),
}

impl From<Aabb> for Bounds {
    fn from(bounds: Aabb) -> Self {
        let [x0, y0, z0] = bounds.min.to_array();
        let [x1, y1, z1] = bounds.max.to_array();
        Self {
            min: (x0, y0, z0),
            max: (x1, y1, z1),
        }
    }
}

#[pymethods]
impl Bounds {
    fn __repr__(&self) -> String {
        format!("Bounds(min={:?}, max={:?})", self.min, self.max)
    }
}

#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
pub(crate) struct Node {
    id: u32,
    name: Option<String>,
    visible: bool,
    effective_visible: bool,
    parent: Option<u32>,
    children: Vec<u32>,
    meshes: Vec<u32>,
    local_transform: [[f32; 4]; 4],
}

#[pymethods]
impl Node {
    fn __repr__(&self) -> String {
        format!(
            "Node(id={}, name={}, parent={})",
            self.id,
            repr_option(self.name.as_deref()),
            repr_option(self.parent),
        )
    }
}

#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
pub(crate) struct Material {
    id: u32,
    name: Option<String>,
    shading_model: String,
    base_color: Option<(f32, f32, f32, f32)>,
    metallic: Option<f32>,
    roughness: Option<f32>,
    double_sided: bool,
}

#[pymethods]
impl Material {
    fn __repr__(&self) -> String {
        format!(
            "Material(id={}, name={}, shading_model={:?})",
            self.id,
            repr_option(self.name.as_deref()),
            self.shading_model,
        )
    }
}

#[pyclass(frozen, module = "baozi3d._baozi3d", get_all)]
pub(crate) struct Animation {
    id: u32,
    name: Option<String>,
    duration_seconds: f64,
    channel_count: usize,
}

#[pymethods]
impl Animation {
    fn __repr__(&self) -> String {
        format!(
            "Animation(id={}, name={}, duration_seconds={:?}, channels={})",
            self.id,
            repr_option(self.name.as_deref()),
            self.duration_seconds,
            self.channel_count,
        )
    }
}

enum ProcessingFailure {
    Pass(PostProcessError),
    Output(ImportError),
}

enum BakeFailure {
    Eval(EvalError),
    Validate(ImportError),
}

fn clip_index(value: &Bound<'_, PyAny>) -> PyResult<AnimationClipId> {
    match value.extract::<u32>() {
        Ok(clip) => Ok(AnimationClipId(clip)),
        Err(err) if err.is_instance_of::<PyOverflowError>(value.py()) => Err(error::eval(
            value.py(),
            EvalError::InvalidData("animation clip index is out of range"),
        )),
        Err(err) => Err(err),
    }
}

fn bake(
    scene: &CoreScene,
    clip: AnimationClipId,
    time_seconds: f64,
    limits: ImportLimits,
) -> Result<CoreScene, EvalError> {
    let evaluator = SceneEvaluator::with_vrm_constraints(scene)?;
    let mut pose = ScenePose::default();
    evaluator.evaluate_clip(scene, clip, time_seconds, &mut pose)?;
    let mut options = BakeOptions::default();
    options.max_meshes = limits.max_meshes;
    options.max_vertices = limits.max_vertices;
    options.max_indices = limits.max_indices;
    evaluator.bake_pose_with(scene, &pose, &options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noop_normalization_shares_core_scene_storage() {
        Python::initialize();
        Python::attach(|py| {
            let scene = Scene::new(CoreScene::default(), ImportLimits::default(), Vec::new());
            let result = scene.normalize(py, "none", None, "root_transform").unwrap();
            assert!(Arc::ptr_eq(&scene.inner, &result.inner));
        });
    }

    #[test]
    fn validation_errors_keep_their_operation_codes() {
        let mut scene = baozi::load_bytes(
            "motion.bvh",
            include_bytes!("../../../fuzz/corpus/bvh_import/motion.bvh"),
        )
        .unwrap()
        .into_scene();
        scene.space.unit_scale_to_meters = Some(0.0);
        let scene = Scene::new(scene, ImportLimits::default(), Vec::new());

        Python::initialize();
        Python::attach(|py| {
            let pipeline = PyDict::new(py);
            pipeline.set_item("generate_bounds", true).unwrap();
            let cases = [
                (scene.validate(py).unwrap_err(), "scene.validation"),
                (
                    scene.condition(py, Some(&pipeline)).err().unwrap(),
                    "postprocess.validation",
                ),
                (
                    scene.bake_frame(py, AnimationClipId(0), 0.0).err().unwrap(),
                    "eval.validation",
                ),
            ];
            for (error, code) in cases {
                assert!(error.is_instance_of::<error::BaoziValidationError>(py));
                assert_eq!(
                    error
                        .value(py)
                        .getattr("code")
                        .unwrap()
                        .extract::<String>()
                        .unwrap(),
                    code
                );
            }
        });
    }
}
