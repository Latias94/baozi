use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use baozi::eval::{BakeOptions, SceneEvaluator, ScenePose};
use baozi::postprocess::PostProcessDiagnostic;
use baozi::scene::AnimationClipId;
use baozi::{
    Aabb, EvalError, Exporter, ImportError, ImportLimits, PassContext, Pipeline, PostProcessError,
    Scene as CoreScene,
};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBytes, PyDict};

use crate::mesh::Mesh;
use crate::report::{Diagnostic, ExportReport, diagnostics};
use crate::{error, options};

/// An owned snapshot of a validated scene. Scene edits return a new snapshot.
#[pyclass(frozen, module = "baozi._baozi")]
pub(crate) struct Scene {
    inner: Arc<CoreScene>,
    limits: ImportLimits,
    meshes: PyOnceLock<Vec<Py<Mesh>>>,
    #[pyo3(get)]
    diagnostics: Vec<Diagnostic>,
}

impl Scene {
    pub fn new(scene: CoreScene, limits: ImportLimits, diagnostics: Vec<Diagnostic>) -> Self {
        Self::snapshot(Arc::new(scene), limits, diagnostics)
    }

    fn snapshot(scene: Arc<CoreScene>, limits: ImportLimits, diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            inner: scene,
            limits,
            meshes: PyOnceLock::new(),
            diagnostics,
        }
    }

    fn process(&self, py: Python<'_>, pipeline: Pipeline) -> PyResult<Self> {
        let scene = self.inner.as_ref();
        let limits = self.limits;
        match py.detach(|| process(scene, pipeline, limits)) {
            Ok((scene, rows)) => Ok(Self::new(scene, limits, diagnostics(&rows))),
            Err(ProcessingFailure::Pass(error, rows)) => {
                Err(error::postprocess(py, error, diagnostics(&rows)))
            }
            Err(ProcessingFailure::Limit(error)) => Err(error::import(py, error)),
        }
    }
}

#[pymethods]
impl Scene {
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
        self.inner
            .nodes_iter()
            .map(|(id, node)| Node {
                id: id.0,
                name: node.name.clone(),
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
            return Ok(Self::snapshot(
                Arc::clone(&self.inner),
                self.limits,
                Vec::new(),
            ));
        }
        self.process(py, Pipeline::from_flags(flags))
    }

    /// Returns a new scene with its authored bounds centered, grounded, or scaled.
    #[pyo3(signature = (*, anchor="center", target_extent=None, mode="root_transform"))]
    fn normalize(
        &self,
        py: Python<'_>,
        anchor: &str,
        target_extent: Option<f32>,
        mode: &str,
    ) -> PyResult<Self> {
        let normalize = options::normalization(anchor, target_extent, mode)?;
        self.process(py, Pipeline::new().with_normalization(normalize))
    }

    /// Evaluates an animation clip and returns a static scene at the requested time.
    fn bake_frame(&self, py: Python<'_>, clip: i64, time_seconds: f64) -> PyResult<Self> {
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
            Err(BakeFailure::Validate(error)) => Err(error::import(py, error)),
        }
    }

    /// Encodes a single self-contained file in the format selected by the name's extension.
    #[pyo3(signature = (name, *, mode="lenient"))]
    fn export_bytes<'py>(
        &self,
        py: Python<'py>,
        name: String,
        mode: &str,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let mode = options::export_mode(mode)?;
        let scene = self.inner.as_ref();
        let max_diagnostics = self.limits.max_diagnostics;
        let (bytes, _) = py
            .detach(move || {
                Exporter::default()
                    .with_mode(mode)
                    .with_max_diagnostics(max_diagnostics)
                    .export_to_bytes(&name, scene)
            })
            .map_err(|err| error::export(py, err))?;
        Ok(PyBytes::new(py, &bytes))
    }

    /// Writes a native file and any sidecars required by its format.
    #[pyo3(signature = (path, *, mode="lenient"))]
    fn export_file(&self, py: Python<'_>, path: PathBuf, mode: &str) -> PyResult<ExportReport> {
        let mode = options::export_mode(mode)?;
        let scene = self.inner.as_ref();
        let max_diagnostics = self.limits.max_diagnostics;
        py.detach(move || {
            Exporter::default()
                .with_mode(mode)
                .with_max_diagnostics(max_diagnostics)
                .export_to_file(path, scene)
        })
        .map(ExportReport::from)
        .map_err(|err| error::export(py, err))
    }
}

#[pyclass(frozen, module = "baozi._baozi", get_all)]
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

#[pyclass(frozen, module = "baozi._baozi", get_all)]
pub(crate) struct Node {
    id: u32,
    name: Option<String>,
    parent: Option<u32>,
    children: Vec<u32>,
    meshes: Vec<u32>,
    local_transform: [[f32; 4]; 4],
}

#[pyclass(frozen, module = "baozi._baozi", get_all)]
pub(crate) struct Material {
    id: u32,
    name: Option<String>,
    shading_model: String,
    base_color: Option<(f32, f32, f32, f32)>,
    metallic: Option<f32>,
    roughness: Option<f32>,
    double_sided: bool,
}

#[pyclass(frozen, module = "baozi._baozi", get_all)]
pub(crate) struct Animation {
    id: u32,
    name: Option<String>,
    duration_seconds: f64,
    channel_count: usize,
}

enum ProcessingFailure {
    Pass(PostProcessError, Vec<PostProcessDiagnostic>),
    Limit(ImportError),
}

enum BakeFailure {
    Eval(EvalError),
    Validate(ImportError),
}

fn process(
    scene: &CoreScene,
    pipeline: Pipeline,
    limits: ImportLimits,
) -> Result<(CoreScene, Vec<PostProcessDiagnostic>), ProcessingFailure> {
    let mut scene = scene.clone();
    let mut context = PassContext::new().with_max_diagnostics(limits.max_diagnostics);
    let result = pipeline.run_with(&mut scene, &mut context);
    let rows = context.into_diagnostics();
    if let Err(error) = result {
        return Err(ProcessingFailure::Pass(error, rows));
    }
    limits
        .validate_scene(&scene)
        .map_err(ProcessingFailure::Limit)?;
    Ok((scene, rows))
}

fn bake(
    scene: &CoreScene,
    clip: i64,
    time_seconds: f64,
    limits: ImportLimits,
) -> Result<CoreScene, EvalError> {
    let clip = u32::try_from(clip)
        .map(AnimationClipId)
        .map_err(|_| EvalError::InvalidData("animation clip index is out of range"))?;
    let evaluator = SceneEvaluator::with_vrm_constraints(scene)?;
    let mut pose = ScenePose::default();
    evaluator.evaluate_clip(scene, clip, time_seconds, &mut pose)?;
    let mut options = BakeOptions::default();
    options.max_meshes = limits.max_meshes;
    options.max_vertices = limits.max_vertices;
    options.max_indices = limits.max_indices;
    evaluator.bake_pose_with(scene, &pose, &options)
}
