use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use baozi::eval::{
    BakeOptions, SceneEvaluator, ScenePose, evaluate_joint_pose,
    quality::analyze_scene_quality_with_cancellation,
};
use baozi::postprocess::PostProcessProgress;
use baozi::scene::{AnimationClipId, Axis, FrontFaceWinding, Handedness, UvOrigin};
use baozi::{
    Aabb, CancellationToken as CoreToken, EvalError, ImportError, ImportLimits, PassContext,
    Pipeline, PostProcessError, Scene as CoreScene, SceneSpace as CoreSceneSpace,
};
use pyo3::exceptions::PyOverflowError;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBytes, PyDict, PyList};

use crate::audit::{self, AuditOptions, AuditReport, MatingSource, sweep};
use crate::control::{CancellationToken, OperationControl};
use crate::export::ExportSettings;
use crate::mesh::Mesh;
use crate::preview::{self, PreviewOptions};
use crate::report::{
    Diagnostic, ExportBytesResult, ExportReport, MeshQualityReport, diagnostic_list, diagnostics,
};
use crate::{error, extract, options, repr_option};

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

    pub(crate) fn shared_core(&self) -> Arc<CoreScene> {
        Arc::clone(&self.inner)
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

    fn process(
        &self,
        py: Python<'_>,
        pipeline: Pipeline,
        control: &OperationControl,
    ) -> PyResult<Self> {
        let limits = self.limits;
        let (result, rows) = py.detach(|| {
            let mut context = PassContext::new()
                .with_max_diagnostics(limits.max_diagnostics)
                .with_cancellation(control.cancellation.clone());
            let notify;
            if let Some(progress) = &control.progress {
                notify = |event: PostProcessProgress<'_>| {
                    if event.pass != "complete" {
                        progress.report(event.pass, Some(event.fraction), None);
                    }
                };
                context = context.with_progress(&notify);
            }
            let result = (|| {
                context.check_cancelled().map_err(ProcessingFailure::Pass)?;
                let mut scene = self.inner.as_ref().clone();
                pipeline
                    .run_with(&mut scene, &mut context)
                    .map_err(ProcessingFailure::Pass)?;
                limits
                    .validate_scene_with_cancellation(&scene, &control.cancellation)
                    .map_err(ProcessingFailure::Output)?;
                if let Some(progress) = &control.progress {
                    progress.report("complete", Some(1.0), None);
                    context.check_cancelled().map_err(ProcessingFailure::Pass)?;
                }
                Ok(scene)
            })();
            (result, context.into_diagnostics())
        });
        control.check_callback(py)?;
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

    /// Audits the authored scene or one animation sample. Explicit exemptions replace metadata.
    #[pyo3(signature = (*, target=None, pose_at=None, clip=None, check_contacts=false, contact_tolerance=None, near_gap=None, warn_on_near_gap=false, mating_exemptions=None, cancellation=None))]
    #[allow(clippy::too_many_arguments, reason = "public Python keyword options")]
    fn audit(
        &self,
        py: Python<'_>,
        target: Option<&str>,
        pose_at: Option<f64>,
        clip: Option<&Bound<'_, PyAny>>,
        check_contacts: bool,
        contact_tolerance: Option<f64>,
        near_gap: Option<f64>,
        warn_on_near_gap: bool,
        mating_exemptions: Option<&Bound<'_, PyAny>>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
    ) -> PyResult<AuditReport> {
        audit::run(
            py,
            &self.inner,
            AuditOptions {
                target,
                pose_at,
                clip,
                check_contacts,
                contact_tolerance,
                near_gap,
                warn_on_near_gap,
                mating_exemptions: mating_exemptions.map(MatingSource::Explicit),
                cancellation,
            },
        )
    }

    /// Audits rest and sampled joint poses for collision. Explicit exemptions replace metadata.
    #[pyo3(signature = (*, samples_per_joint=9, check_pairs=true, exempt_direct_joint_neighbors=false, mating_exemptions=None, cancellation=None))]
    fn analyze_kinematic_sweep(
        &self,
        py: Python<'_>,
        samples_per_joint: usize,
        check_pairs: bool,
        exempt_direct_joint_neighbors: bool,
        mating_exemptions: Option<&Bound<'_, PyAny>>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
    ) -> PyResult<sweep::KinematicSweepReport> {
        sweep::run(
            py,
            &self.inner,
            samples_per_joint,
            check_pairs,
            exempt_direct_joint_neighbors,
            mating_exemptions,
            cancellation,
        )
    }

    /// Returns column-major world matrices indexed by node ID, with omitted joints at rest.
    /// Angular values use radians and prismatic values use meters.
    #[pyo3(signature = (joint_values, *, cancellation=None))]
    fn evaluate_joint_pose(
        &self,
        py: Python<'_>,
        joint_values: &Bound<'_, PyAny>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
    ) -> PyResult<Vec<[[f32; 4]; 4]>> {
        let cancellation = cancellation.map(|token| &token.get().0);
        if cancellation.is_some_and(CoreToken::is_cancelled) {
            return Err(error::eval(py, EvalError::Cancelled));
        }
        let mut values = Vec::new();
        let bytes = self
            .limits
            .max_custom_property_bytes
            .min(self.limits.max_total_bytes);
        for pair in extract::mapping(
            joint_values,
            self.limits.max_nodes,
            usize::try_from(bytes).unwrap_or(usize::MAX),
            || error::eval(py, EvalError::LimitExceeded("joint values")),
        )? {
            if cancellation.is_some_and(CoreToken::is_cancelled) {
                return Err(error::eval(py, EvalError::Cancelled));
            }
            let (name, value) = pair?;
            values
                .try_reserve(1)
                .map_err(|err| error::eval(py, err.into()))?;
            values.push((name, value.extract::<f64>()?));
        }
        py.detach(|| {
            let borrowed = values
                .iter()
                .map(|(name, value)| (name.as_str(), *value))
                .collect();
            let worlds = evaluate_joint_pose(&self.inner, &borrowed, cancellation)?.into_worlds();
            Ok(worlds.into_iter().map(|world| world.columns).collect())
        })
        .map_err(|err| error::eval(py, err))
    }

    /// The scene's coordinate, unit, and rendering conventions.
    #[getter]
    fn space(&self) -> SceneSpace {
        SceneSpace(self.inner.space)
    }

    #[getter]
    fn meshes(&self, py: Python<'_>) -> PyResult<Vec<Py<Mesh>>> {
        let meshes = self.meshes.get_or_try_init(py, || -> PyResult<_> {
            (0..self.inner.meshes.len())
                .map(|index| {
                    extract::checkpoint(py, index)?;
                    Py::new(py, Mesh::new(Arc::clone(&self.inner), index))
                })
                .collect()
        })?;
        meshes
            .iter()
            .enumerate()
            .map(|(index, mesh)| {
                extract::checkpoint(py, index)?;
                Ok(mesh.clone_ref(py))
            })
            .collect()
    }

    #[getter]
    fn nodes(&self, py: Python<'_>) -> PyResult<Vec<Node>> {
        let effective_visibility = py.detach(|| self.inner.compute_effective_visibility());
        self.inner
            .nodes_iter()
            .map(|(id, node)| {
                extract::checkpoint(py, id.index())?;
                Ok(Node {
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
            })
            .collect()
    }

    #[getter]
    fn diagnostics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        diagnostic_list(py, &self.diagnostics)
    }

    #[getter]
    fn materials(&self, py: Python<'_>) -> PyResult<Vec<Material>> {
        self.inner
            .materials_iter()
            .map(|(id, material)| {
                extract::checkpoint(py, id.index())?;
                Ok(Material {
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
            })
            .collect()
    }

    #[getter]
    fn animations(&self, py: Python<'_>) -> PyResult<Vec<Animation>> {
        self.inner
            .animations_iter()
            .map(|(id, clip)| {
                extract::checkpoint(py, id.index())?;
                Ok(Animation {
                    id: id.0,
                    name: clip.name.clone(),
                    duration_seconds: clip.duration,
                    channel_count: clip.channels.len(),
                })
            })
            .collect()
    }

    /// Returns the scene-space bounds of authored geometry in the base pose.
    fn compute_bounds(&self, py: Python<'_>) -> Option<Bounds> {
        let scene = self.inner.as_ref();
        py.detach(|| scene.compute_bounds()).map(Bounds::from)
    }

    /// Measures the surface topology, area, and signed volume of base-pose placements.
    #[pyo3(signature = (*, cancellation=None))]
    fn quality(
        &self,
        py: Python<'_>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
    ) -> PyResult<MeshQualityReport> {
        let cancellation = cancellation.map(|token| &token.get().0);
        py.detach(|| analyze_scene_quality_with_cancellation(&self.inner, cancellation))
            .map(MeshQualityReport::from)
            .map_err(|err| error::eval(py, err))
    }

    /// Renders the rest pose as PNG bytes. `orbit=(azimuth_deg, elevation_deg)` selects one view.
    /// `studio_ibl` enables studio lighting in shaded mode. `focus_part` frames an exact
    /// occurrence label and fades surrounding geometry with `ghost_alpha`.
    /// `clip_plane=(normal, offset_m)` keeps points whose world projection along the unit
    /// normal is at most `offset_m` meters.
    #[pyo3(signature = (*, mode="clay", width=1024, height=1024, show_overlay=true, ssao=false, show_dimensions=false, studio_ibl=false, orbit=None, focus_part=None, ghost_alpha=0.18, clip_plane=None, cancellation=None))]
    #[allow(clippy::too_many_arguments, reason = "public Python keyword options")]
    pub(crate) fn preview<'py>(
        &self,
        py: Python<'py>,
        mode: &str,
        width: u32,
        height: u32,
        show_overlay: bool,
        ssao: bool,
        show_dimensions: bool,
        studio_ibl: bool,
        orbit: Option<(f64, f64)>,
        focus_part: Option<&str>,
        ghost_alpha: f64,
        clip_plane: Option<([f64; 3], f64)>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
    ) -> PyResult<Bound<'py, PyBytes>> {
        preview::render_png(
            py,
            &self.inner,
            PreviewOptions {
                mode,
                width,
                height,
                show_overlay,
                ssao,
                show_dimensions,
                studio_ibl,
                orbit,
                focus_part,
                ghost_alpha,
                clip_plane,
            },
            cancellation.map(|token| &token.get().0),
        )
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
    #[pyo3(signature = (pipeline=None, *, pack_uvs=None, cancellation=None, on_progress=None))]
    fn condition(
        &self,
        py: Python<'_>,
        pipeline: Option<&Bound<'_, PyDict>>,
        pack_uvs: Option<&Bound<'_, PyAny>>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
        on_progress: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        let passes = options::PipelineOptions::parse(pipeline, pack_uvs)?;
        let control = OperationControl::new(py, cancellation, on_progress)?;
        let Some(pipeline) = passes.pipeline() else {
            if let Some(progress) = &control.progress {
                py.detach(|| progress.report("complete", Some(1.0), None));
            }
            control.check_callback(py)?;
            PassContext::new()
                .with_cancellation(control.cancellation)
                .check_cancelled()
                .map_err(|err| error::postprocess(py, err, Vec::new()))?;
            return Ok(self.unchanged_snapshot());
        };
        self.process(py, pipeline, &control)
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
        self.process(
            py,
            Pipeline::new().with_normalization(normalize),
            &OperationControl::default(),
        )
    }

    /// Evaluates an animation clip and returns a static scene at the requested time.
    #[pyo3(signature = (clip, time_seconds, *, cancellation=None))]
    fn bake_frame(
        &self,
        py: Python<'_>,
        #[pyo3(from_py_with = clip_index)] clip: AnimationClipId,
        time_seconds: f64,
        cancellation: Option<&Bound<'_, CancellationToken>>,
    ) -> PyResult<Self> {
        let scene = self.inner.as_ref();
        let limits = self.limits;
        let cancellation = cancellation.map(|token| &token.get().0);
        match py.detach(|| {
            let baked =
                bake(scene, clip, time_seconds, limits, cancellation).map_err(BakeFailure::Eval)?;
            match cancellation {
                Some(token) => limits.validate_scene_with_cancellation(&baked, token),
                None => limits.validate_scene(&baked),
            }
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

    /// Encodes a self-contained file selected by the name's extension or the `glb` shorthand.
    #[pyo3(signature = (name, *, mode="lenient", compression=None, max_output_bytes=None, cancellation=None, on_progress=None))]
    #[allow(clippy::too_many_arguments, reason = "public Python keyword options")]
    fn export_bytes(
        &self,
        py: Python<'_>,
        name: String,
        mode: &str,
        compression: Option<&Bound<'_, PyAny>>,
        max_output_bytes: Option<u64>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
        on_progress: Option<Py<PyAny>>,
    ) -> PyResult<ExportBytesResult> {
        let name = if name.eq_ignore_ascii_case("glb") {
            "scene.glb"
        } else {
            &name
        };
        let settings = ExportSettings::parse(
            mode,
            compression,
            self.limits.max_diagnostics,
            max_output_bytes,
        )?;
        let control = OperationControl::new(py, cancellation, on_progress)?;
        let result = py.detach(|| settings.bytes(name, &self.inner, &control));
        control.check_callback(py)?;
        let (bytes, report) = result.map_err(|err| error::export(py, err))?;
        ExportBytesResult::new(py, name, &bytes, report)
    }

    /// Writes a native file and any sidecars required by its format.
    /// Use `.urdf` or `.mjcf` for articulated models with sibling STL meshes.
    #[pyo3(signature = (path, *, mode="lenient", compression=None, max_output_bytes=None, cancellation=None, on_progress=None))]
    #[allow(clippy::too_many_arguments, reason = "public Python keyword options")]
    fn export_file(
        &self,
        py: Python<'_>,
        path: PathBuf,
        mode: &str,
        compression: Option<&Bound<'_, PyAny>>,
        max_output_bytes: Option<u64>,
        cancellation: Option<&Bound<'_, CancellationToken>>,
        on_progress: Option<Py<PyAny>>,
    ) -> PyResult<ExportReport> {
        let settings = ExportSettings::parse(
            mode,
            compression,
            self.limits.max_diagnostics,
            max_output_bytes,
        )?;
        let control = OperationControl::new(py, cancellation, on_progress)?;
        let result = py.detach(|| settings.file(&path, &self.inner, &control));
        control.check_callback(py)?;
        let report = result.map_err(|err| error::export(py, err))?;
        ExportReport::new(py, report)
    }
}

/// Coordinate, unit, and rendering conventions. Unknown fields are None.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct SceneSpace(CoreSceneSpace);

#[pymethods]
impl SceneSpace {
    #[getter]
    fn handedness(&self) -> Option<&'static str> {
        self.0.handedness.map(|handedness| match handedness {
            Handedness::LeftHanded => "left",
            Handedness::RightHanded => "right",
        })
    }

    #[getter]
    fn up_axis(&self) -> Option<&'static str> {
        self.0.up_axis.map(axis_name)
    }

    #[getter]
    fn front_axis(&self) -> Option<&'static str> {
        self.0.front_axis.map(axis_name)
    }

    #[getter]
    fn unit_scale_to_meters(&self) -> Option<f64> {
        self.0.unit_scale_to_meters
    }

    #[getter]
    fn front_face_winding(&self) -> Option<&'static str> {
        self.0.front_face_winding.map(|winding| match winding {
            FrontFaceWinding::Clockwise => "cw",
            FrontFaceWinding::CounterClockwise => "ccw",
        })
    }

    #[getter]
    fn uv_origin(&self) -> Option<&'static str> {
        self.0.uv_origin.map(|origin| match origin {
            UvOrigin::TopLeft => "top_left",
            UvOrigin::BottomLeft => "bottom_left",
        })
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!(
            concat!(
                "SceneSpace(handedness={}, up_axis={}, front_axis={}, ",
                "unit_scale_to_meters={}, front_face_winding={}, uv_origin={})",
            ),
            repr_option(self.handedness()),
            repr_option(self.up_axis()),
            repr_option(self.front_axis()),
            repr_option(self.unit_scale_to_meters()),
            repr_option(self.front_face_winding()),
            repr_option(self.uv_origin()),
        )
    }
}

fn axis_name(axis: Axis) -> &'static str {
    match axis {
        Axis::PosX => "+x",
        Axis::NegX => "-x",
        Axis::PosY => "+y",
        Axis::NegY => "-y",
        Axis::PosZ => "+z",
        Axis::NegZ => "-z",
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
    cancellation: Option<&CoreToken>,
) -> Result<CoreScene, EvalError> {
    if cancellation.is_some_and(CoreToken::is_cancelled) {
        return Err(EvalError::Cancelled);
    }
    let evaluator = SceneEvaluator::with_vrm_constraints(scene)?;
    let mut pose = ScenePose::default();
    evaluator.evaluate_clip(scene, clip, time_seconds, &mut pose)?;
    let mut options = BakeOptions::default();
    options.max_meshes = limits.max_meshes;
    options.max_vertices = limits.max_vertices;
    options.max_indices = limits.max_indices;
    options.cancellation = cancellation.cloned();
    evaluator.bake_pose_with(scene, &pose, &options)
}

#[cfg(test)]
mod tests;
