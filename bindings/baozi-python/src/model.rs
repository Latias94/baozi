use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::{self, Write};
use std::sync::Arc;

use baozi::model::csg::{CsgControl, CsgEngineKind};
use baozi::model::external::{
    ExternalAssetRequest, ExternalAssetResolver, MemoryAssetResolver, ResolvedExternalAsset,
};
use baozi::model::recipe::params::{ParamValue, TemplateBudget};
use baozi::model::recipe::text::{self, ParsedBziRecipe, RecipeFormat, TextError, TextParseBudget};
use baozi::model::socket::Socket;
use baozi::model::{
    CompileOptions, CompileStats, CompiledModel as CoreModel, DiagnosticSeverity,
    ExternalCleanupControl, ExternalCleanupReport, ExternalCleanupStep, ModelBudget, ModelError,
    ModelErrorKind, ModelLedger, Recipe, compile_recipe,
};
use baozi::{ImportLimits, Scene as CoreScene};
use pyo3::exceptions::{PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyMapping, PySlice, PyString, PyTuple,
};

use crate::audit::{self, AuditOptions, AuditReport, ContactMatingExemption, MatingSource};
use crate::{control::CancellationToken, error, options::limit_value, scene::Scene};

/// A compiled scene and its recipe identity, diagnostics, and resource usage.
#[pyclass(frozen, module = "baozi3d._baozi3d")]
pub(crate) struct CompiledModel {
    scene: Py<Scene>,
    #[pyo3(get)]
    recipe_digest: String,
    #[pyo3(get)]
    build_key: String,
    diagnostics: Vec<Py<ModelDiagnostic>>,
    sockets: BTreeMap<String, Socket>,
    stats: CompileStats,
    mating_relations: Vec<ContactMatingExemption>,
    cleanup_reports: Vec<ExternalCleanupReport>,
}

impl CompiledModel {
    fn new(py: Python<'_>, mut built: CoreModel, control: CsgControl<'_>) -> PyResult<Self> {
        let mating_relations = py
            .detach(|| {
                control.check()?;
                let mut relations = Vec::new();
                relations
                    .try_reserve_exact(built.mating_relations.len())
                    .map_err(|_| {
                        ModelError::new(
                            ModelErrorKind::BudgetExceeded,
                            "could not allocate compiled mating declarations",
                        )
                    })?;
                for relation in std::mem::take(&mut built.mating_relations) {
                    control.check()?;
                    relations.push(relation.into());
                }
                control.check()?;
                Ok::<_, ModelError>(relations)
            })
            .map_err(|err| error::model(py, err))?;
        let diagnostics = built
            .diagnostics
            .into_iter()
            .map(|row| Py::new(py, ModelDiagnostic::from(row)))
            .collect::<PyResult<_>>()?;
        Ok(Self {
            scene: Py::new(
                py,
                Scene::new(built.scene, ImportLimits::default(), Vec::new()),
            )?,
            recipe_digest: built.recipe_digest,
            build_key: built.build_key,
            diagnostics,
            sockets: built.sockets,
            stats: built.stats,
            mating_relations,
            cleanup_reports: built.cleanup_reports,
        })
    }
}

#[pymethods]
impl CompiledModel {
    #[getter]
    fn scene(&self, py: Python<'_>) -> Py<Scene> {
        self.scene.clone_ref(py)
    }

    #[getter]
    fn diagnostics(&self, py: Python<'_>) -> Vec<Py<ModelDiagnostic>> {
        self.diagnostics
            .iter()
            .map(|row| row.clone_ref(py))
            .collect()
    }

    #[getter]
    fn sockets<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let sockets = PyDict::new(py);
        for (name, socket) in &self.sockets {
            let frame = PyDict::new(py);
            frame.set_item("origin", socket.origin)?;
            frame.set_item("up", socket.up)?;
            frame.set_item("forward", socket.forward)?;
            sockets.set_item(name, frame)?;
        }
        Ok(sockets)
    }

    #[getter]
    fn stats<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let usage = self.stats.usage;
        let stats = PyDict::new(py);
        for (key, value) in [
            ("node_count", self.stats.node_count),
            ("mesh_count", self.stats.mesh_count),
            (
                "boolean_seam_edge_count",
                self.stats.boolean_seam_edge_count,
            ),
            ("vertices", usage.vertices),
            ("triangles", usage.triangles),
            ("instances", usage.instances),
            ("csg_ops", usage.csg_ops),
            ("memory_bytes", usage.memory_bytes),
        ] {
            stats.set_item(key, value)?;
        }
        Ok(stats)
    }

    /// Returns the compiled mating declarations in this scene's node ID space.
    #[getter]
    fn mating_relations<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, self.mating_relations.iter().cloned())
    }

    /// Returns per-step counts and source-geometry diagnostics for external cleanup.
    #[getter]
    fn cleanup_reports<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        if self.cleanup_reports.is_empty() {
            return Ok(PyList::empty(py));
        }
        let json = py
            .detach(|| serde_json::to_string(&self.cleanup_reports))
            .map_err(|err| PyRuntimeError::new_err(err.to_string()))?;
        Ok(py
            .import("json")?
            .call_method1("loads", (json,))?
            .cast_into::<PyList>()?)
    }

    /// Audits the compiled scene, using its compiled relations when checking contacts.
    #[pyo3(signature = (*, target=None, pose_at=None, clip=None, check_contacts=false, contact_tolerance=None, near_gap=None, warn_on_near_gap=false, cancellation=None))]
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
        cancellation: Option<&Bound<'_, CancellationToken>>,
    ) -> PyResult<AuditReport> {
        audit::run(
            py,
            &self.scene.get().shared_core(),
            AuditOptions {
                target,
                pose_at,
                clip,
                check_contacts,
                contact_tolerance,
                near_gap,
                warn_on_near_gap,
                mating_exemptions: Some(MatingSource::Compiled(&self.mating_relations)),
                cancellation,
            },
        )
    }
}

/// One non-fatal observation emitted during model compilation.
#[pyclass(frozen, get_all, module = "baozi3d._baozi3d")]
pub(crate) struct ModelDiagnostic {
    code: String,
    severity: &'static str,
    message: String,
    node: Option<String>,
}

impl From<baozi::model::ModelDiagnostic> for ModelDiagnostic {
    fn from(row: baozi::model::ModelDiagnostic) -> Self {
        Self {
            code: row.code,
            severity: match row.severity {
                DiagnosticSeverity::Info => "info",
                DiagnosticSeverity::Warning => "warning",
            },
            message: row.message,
            node: row.node,
        }
    }
}

fn model_budget(config: Option<&Bound<'_, PyDict>>) -> PyResult<ModelBudget> {
    let mut budget = ModelBudget::default();
    if let Some(config) = config {
        for (key, value) in config.copy()?.iter() {
            let key = key.extract::<Cow<'_, str>>()?;
            match key.as_ref() {
                "max_recipe_bytes" => budget.max_recipe_bytes = limit_value(&key, &value)?,
                "max_nodes" => budget.max_nodes = limit_value(&key, &value)?,
                "max_depth" => budget.max_depth = limit_value(&key, &value)?,
                "max_profile_points" => budget.max_profile_points = limit_value(&key, &value)?,
                "max_segments" => budget.max_segments = limit_value(&key, &value)?,
                "max_instances" => budget.max_instances = limit_value(&key, &value)?,
                "max_vertices" => budget.max_vertices = limit_value(&key, &value)?,
                "max_triangles" => budget.max_triangles = limit_value(&key, &value)?,
                "max_csg_ops" => budget.max_csg_ops = limit_value(&key, &value)?,
                "max_memory_bytes" => budget.max_memory_bytes = limit_value(&key, &value)?,
                "max_procedural_keyframes" => {
                    budget.max_procedural_keyframes = limit_value(&key, &value)?
                }
                "max_textures" => budget.max_textures = limit_value(&key, &value)?,
                "max_texture_dimension" => {
                    budget.max_texture_dimension = limit_value(&key, &value)?
                }
                "max_total_texture_bytes" => {
                    budget.max_total_texture_bytes = limit_value(&key, &value)?
                }
                key => {
                    return Err(PyValueError::new_err(format!(
                        "unknown model budget key {key:?}"
                    )));
                }
            }
        }
    }
    Ok(budget)
}

fn bounded_recipe_bytes<'py>(
    source: &Bound<'py, PyString>,
    budget: &ModelBudget,
) -> PyResult<Bound<'py, PyBytes>> {
    let py = source.py();
    let mut ledger = ModelLedger::new(budget);
    let mut charge = |bytes| {
        ledger
            .charge_recipe_bytes(bytes)
            .and_then(|()| ledger.charge_memory(bytes))
            .map_err(|err| error::model(py, err))
    };
    // The true code point count is a lower bound on UTF-8 bytes, even for str subclasses.
    let code_points = source.code_point_len()?;
    charge(code_points)?;
    let limit = budget.max_recipe_bytes.min(budget.max_memory_bytes);
    // The core parser bills the encoded input buffer. Borrow immutable Python
    // bytes directly to avoid the extra Rust copy made by abi3-py39 to_cow().
    if code_points <= limit / 4 {
        return source.encode_utf8();
    }

    // A slice and its UTF-8 encoding can each use four bytes per code point.
    let chunk_size = (limit / 8).clamp(1, 16_384);
    let get_slice = py.get_type::<PyString>().getattr("__getitem__")?;
    let slice_type = py.get_type::<PySlice>();
    let encode_chunk = |start, end| {
        let slice = slice_type.call1((start, end, 1))?;
        let chunk = get_slice.call1((source, slice))?.cast_into::<PyString>()?;
        chunk.encode_utf8()
    };
    // Count the actual UTF-8 bytes before allocating the full output.
    for start in (0..code_points).step_by(chunk_size) {
        let end = start.saturating_add(chunk_size).min(code_points);
        let bytes = encode_chunk(start, end)?;
        charge(bytes.as_bytes().len() - (end - start))?;
    }

    // CPython can reserve four bytes per code point when encoding a mixed-width
    // string. Fill the exact-sized buffer by slices after the length check.
    let size = ledger.usage().recipe_bytes;
    let chunk_size = chunk_size.min(((budget.max_memory_bytes - size) / 8).max(1));
    PyBytes::new_with(py, size, |mut output| {
        for start in (0..code_points).step_by(chunk_size) {
            let end = start.saturating_add(chunk_size).min(code_points);
            let encoded = encode_chunk(start, end)?;
            let bytes = encoded.as_bytes();
            let (head, tail) = output.split_at_mut(bytes.len());
            head.copy_from_slice(bytes);
            output = tail;
        }
        Ok(())
    })
}

/// Checks the cumulative work of one Python recipe encoder.
#[pyfunction]
#[pyo3(signature = (nodes, placements, recipe_bytes=0, *, budget=None, placement_depth=0))]
fn _check_model_encoding(
    py: Python<'_>,
    nodes: usize,
    placements: usize,
    recipe_bytes: usize,
    budget: Option<&Bound<'_, PyDict>>,
    placement_depth: usize,
) -> PyResult<()> {
    let mut ledger = ModelLedger::new(&model_budget(budget)?);
    ledger
        .check_depth(placement_depth)
        .and_then(|()| ledger.charge_nodes(nodes))
        .and_then(|()| ledger.charge_instances(placements))
        .and_then(|()| ledger.charge_recipe_bytes(recipe_bytes))
        .map_err(|err| error::model(py, err))
}

fn param_values(params: Option<&Bound<'_, PyMapping>>) -> PyResult<BTreeMap<String, ParamValue>> {
    let mut overrides = BTreeMap::new();
    let Some(params) = params else {
        return Ok(overrides);
    };
    // Bound Python-to-Rust copies before passing the map to the template resolver.
    let limits = TemplateBudget::default();
    let mut remaining = limits.max_override_bytes;
    let limit_error = || {
        error::model(
            params.py(),
            ModelError::new(
                ModelErrorKind::BudgetExceeded,
                "parameter overrides exceed the template budget",
            ),
        )
    };
    let text = |text: &Bound<'_, PyString>, remaining: &mut usize| -> PyResult<String> {
        if text.len()? > *remaining {
            return Err(limit_error());
        }
        let text = text.to_cow()?;
        *remaining = remaining.checked_sub(text.len()).ok_or_else(limit_error)?;
        Ok(text.into_owned())
    };
    for key in params.as_any().try_iter()? {
        if overrides.len() >= limits.max_params {
            return Err(limit_error());
        }
        let key = key?;
        let value = params.get_item(&key)?;
        let key = text(key.cast::<PyString>()?, &mut remaining)?;
        let (value, bytes) = if value.is_instance_of::<PyBool>() {
            (ParamValue::Bool(value.extract()?), 1)
        } else if value.is_instance_of::<PyInt>() {
            // Preserve signed integers and allow the upper half of u64. The recipe resolver
            // normalizes nonnegative Int values for Uint declarations and validates the kind.
            let integer = match value.extract::<i64>() {
                Ok(value) => ParamValue::Int(value),
                Err(error) => match value.extract::<u64>() {
                    Ok(value) => ParamValue::Uint(value),
                    Err(_) => return Err(error),
                },
            };
            (integer, 8)
        } else if value.is_instance_of::<PyFloat>() {
            (ParamValue::Float(value.extract()?), 8)
        } else if let Ok(value) = value.cast::<PyString>() {
            (ParamValue::String(text(value, &mut remaining)?), 0)
        } else {
            return Err(PyTypeError::new_err(format!(
                "parameter {key:?} must be bool, int, float or str"
            )));
        };
        remaining = remaining.checked_sub(bytes).ok_or_else(limit_error)?;
        if overrides.insert(key, value).is_some() {
            return Err(PyValueError::new_err("duplicate parameter override"));
        }
    }
    Ok(overrides)
}

/// Returns canonical v1 recipe JSON and its SHA-256 digest.
#[pyfunction]
#[pyo3(signature = (recipe_json, *, params=None, budget=None))]
fn canonicalize_recipe_json(
    py: Python<'_>,
    recipe_json: &Bound<'_, PyString>,
    params: Option<&Bound<'_, PyMapping>>,
    budget: Option<&Bound<'_, PyDict>>,
) -> PyResult<(String, String)> {
    let budget = model_budget(budget)?;
    let recipe_json = bounded_recipe_bytes(recipe_json, &budget)?;
    let json = recipe_json.as_bytes();
    let overrides = param_values(params)?;
    py.detach(|| {
        let recipe = Recipe::from_json_with_params(json, &overrides, &budget)?.recipe;
        Ok((recipe.to_canonical_json()?, recipe.digest()?))
    })
    .map_err(|err| error::model(py, err))
}

/// Parses `bzi 1` text and returns the canonical resolved v1 recipe JSON.
#[pyfunction]
#[pyo3(signature = (source, *, params=None, budget=None))]
fn parse_bzi_to_recipe_json(
    py: Python<'_>,
    source: &Bound<'_, PyString>,
    params: Option<&Bound<'_, PyMapping>>,
    budget: Option<&Bound<'_, PyDict>>,
) -> PyResult<String> {
    let budget = model_budget(budget)?;
    let source_bytes = bounded_recipe_bytes(source, &budget)?;
    let source = std::str::from_utf8(source_bytes.as_bytes()).expect("Python encoded UTF-8");
    let overrides = param_values(params)?;
    let recipe = py
        .detach(|| parse_bzi(source, &overrides, &budget).map(|parsed| parsed.resolved.recipe))
        .map_err(|err| error::model(py, err))?;
    // Parsing-only metadata and input buffers can be released before serialization.
    drop(source_bytes);
    drop(overrides);
    py.detach(|| recipe.to_canonical_json_bounded(&budget))
        .map_err(|err| error::model(py, err))
}

/// Formats resolved or editable v1 recipe JSON as `bzi 1` text.
#[pyfunction]
#[pyo3(signature = (recipe_json, *, params=None, template=false, budget=None))]
fn format_recipe_bzi(
    py: Python<'_>,
    recipe_json: &Bound<'_, PyString>,
    params: Option<&Bound<'_, PyMapping>>,
    template: bool,
    budget: Option<&Bound<'_, PyDict>>,
) -> PyResult<String> {
    let budget = model_budget(budget)?;
    let recipe_json = bounded_recipe_bytes(recipe_json, &budget)?;
    let json = recipe_json.as_bytes();
    let overrides = param_values(params)?;
    let limits = TextParseBudget::for_model(&budget);
    if template {
        let json = std::str::from_utf8(json).expect("Python encoded UTF-8");
        return py
            .detach(|| text::format_template_bzi(json, &overrides, &budget, &limits))
            .map_err(|err| error::model(py, err));
    }
    let recipe = py
        .detach(|| {
            Recipe::from_json_with_params(json, &overrides, &budget).map(|resolved| resolved.recipe)
        })
        .map_err(|err| error::model(py, err))?;
    drop(recipe_json);
    drop(overrides);
    py.detach(|| text::format_recipe_bzi(&recipe, &budget, &limits))
        .map_err(|err| error::model(py, err))
}

fn parse_bzi(
    source: &str,
    overrides: &BTreeMap<String, ParamValue>,
    budget: &ModelBudget,
) -> Result<ParsedBziRecipe, ModelError> {
    text::parse_recipe_bzi_with_params(
        source,
        overrides,
        budget,
        &TextParseBudget::for_model(budget),
        &TemplateBudget::default(),
    )
    .map_err(model_text_error)
}

fn model_text_error(error: TextError) -> ModelError {
    let TextError {
        error,
        position,
        loop_iterations,
        ..
    } = error;
    let mut error = *error;
    if let Some(position) = position {
        error.message = format!("{}:{}: {}", position.line, position.column, error.message);
    }
    if !loop_iterations.is_empty() {
        write!(error.message, " (loop iterations {loop_iterations:?})")
            .expect("writing to String cannot fail");
    }
    error
}

/// Compiles bounded v1 recipe JSON using assets supplied by the caller.
#[pyfunction]
#[pyo3(signature = (recipe_json, *, params=None, budget=None, engine="auto", validate_f32_precision=false, smooth_angle_deg=45.0, check_coarse_overlap=false, embed_mating_metadata=false, assets=None, cancellation=None))]
#[allow(clippy::too_many_arguments, reason = "public Python keyword options")]
fn compile_recipe_json(
    py: Python<'_>,
    recipe_json: &Bound<'_, PyString>,
    params: Option<&Bound<'_, PyMapping>>,
    budget: Option<&Bound<'_, PyDict>>,
    engine: &str,
    validate_f32_precision: bool,
    smooth_angle_deg: f64,
    check_coarse_overlap: bool,
    embed_mating_metadata: bool,
    assets: Option<&Bound<'_, PyDict>>,
    cancellation: Option<&Bound<'_, CancellationToken>>,
) -> PyResult<CompiledModel> {
    compile_source(
        py,
        RecipeSource::Json(recipe_json),
        params,
        budget,
        engine,
        validate_f32_precision,
        smooth_angle_deg,
        check_coarse_overlap,
        embed_mating_metadata,
        assets,
        cancellation,
    )
}

/// Compiles v1 JSON or `bzi 1` text, preserving BZI source locations on errors.
#[pyfunction]
#[pyo3(signature = (source, *, params=None, budget=None, engine="auto", validate_f32_precision=false, smooth_angle_deg=45.0, check_coarse_overlap=false, embed_mating_metadata=false, assets=None, cancellation=None))]
#[allow(clippy::too_many_arguments, reason = "public Python keyword options")]
fn compile_recipe_text(
    py: Python<'_>,
    source: &Bound<'_, PyString>,
    params: Option<&Bound<'_, PyMapping>>,
    budget: Option<&Bound<'_, PyDict>>,
    engine: &str,
    validate_f32_precision: bool,
    smooth_angle_deg: f64,
    check_coarse_overlap: bool,
    embed_mating_metadata: bool,
    assets: Option<&Bound<'_, PyDict>>,
    cancellation: Option<&Bound<'_, CancellationToken>>,
) -> PyResult<CompiledModel> {
    compile_source(
        py,
        RecipeSource::AutoDetect(source),
        params,
        budget,
        engine,
        validate_f32_precision,
        smooth_angle_deg,
        check_coarse_overlap,
        embed_mating_metadata,
        assets,
        cancellation,
    )
}

enum RecipeSource<'a, 'py> {
    Json(&'a Bound<'py, PyString>),
    AutoDetect(&'a Bound<'py, PyString>),
}

#[allow(clippy::too_many_arguments, reason = "shared Python compile options")]
fn compile_source(
    py: Python<'_>,
    source: RecipeSource<'_, '_>,
    params: Option<&Bound<'_, PyMapping>>,
    budget: Option<&Bound<'_, PyDict>>,
    engine: &str,
    validate_f32_precision: bool,
    smooth_angle_deg: f64,
    check_coarse_overlap: bool,
    embed_mating_metadata: bool,
    assets: Option<&Bound<'_, PyDict>>,
    cancellation: Option<&Bound<'_, CancellationToken>>,
) -> PyResult<CompiledModel> {
    let cancellation = cancellation.map(|token| token.get().0.clone());
    let control = CsgControl {
        cancel: cancellation.as_ref(),
        deadline: None,
    };
    control.check().map_err(|err| error::model(py, err))?;
    let budget = model_budget(budget)?;
    let (source, auto_detect) = match source {
        RecipeSource::Json(source) => (source, false),
        RecipeSource::AutoDetect(source) => (source, true),
    };
    let source = bounded_recipe_bytes(source, &budget)?;
    let bytes = source.as_bytes();
    let overrides = param_values(params)?;
    let default_engine = match engine {
        "auto" => CsgEngineKind::Auto,
        "exact" => CsgEngineKind::Exact,
        "robust" => CsgEngineKind::Robust,
        _ => {
            return Err(PyValueError::new_err(
                "engine must be 'auto', 'exact', or 'robust'",
            ));
        }
    };
    let options = CompileOptions {
        default_engine,
        validate_f32_export_precision: validate_f32_precision,
        smooth_angle_deg,
        check_coarse_overlap,
        embed_mating_metadata,
    };
    let mut resolver = PythonAssets::new(assets)?;
    let built = py
        .detach(|| {
            control.check()?;
            let json = if auto_detect {
                match text::detect_recipe_format(bytes) {
                    RecipeFormat::Json => text::recipe_source_payload(bytes),
                    RecipeFormat::BziText => {
                        let source = std::str::from_utf8(bytes).expect("Python encoded UTF-8");
                        return parse_bzi(source, &overrides, &budget)?
                            .compile(source, &budget, &options, &mut resolver, control)
                            .map_err(model_text_error);
                    }
                }
            } else {
                bytes
            };
            // The trimmed prefix is still part of the live encoded input buffer.
            let parse_budget = ModelBudget {
                max_memory_bytes: budget.max_memory_bytes - (bytes.len() - json.len()),
                ..budget.clone()
            };
            let recipe = Recipe::from_json_with_params(json, &overrides, &parse_budget)?.recipe;
            compile_recipe(&recipe, &budget, &options, &mut resolver, control)
        })
        .map_err(|err| error::model(py, err))?;
    CompiledModel::new(py, built, control)
}

/// Shares caller snapshots until the compiler actually references an asset.
#[derive(Default)]
struct PythonAssets {
    pending: BTreeMap<String, Arc<CoreScene>>,
    resolved: MemoryAssetResolver,
}

impl PythonAssets {
    fn new(assets: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let mut resolver = Self::default();
        if let Some(assets) = assets {
            for (name, scene) in assets.copy()?.iter() {
                let scene = scene.cast::<Scene>()?;
                resolver
                    .pending
                    .insert(name.extract()?, scene.get().shared_core());
            }
        }
        Ok(resolver)
    }
}

impl ExternalAssetResolver for PythonAssets {
    fn resolve(
        &mut self,
        request: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError> {
        if let Some(scene) = self.pending.remove(&request.logical_ref) {
            // Use the same streaming size estimate as MemoryAssetResolver before cloning
            // into its owned cache. The resolver bills copies returned to the compiler.
            let mut writer = AssetCharge {
                ledger,
                error: None,
            };
            if write!(writer, "{scene:?}").is_err() {
                return Err(writer.error.expect("asset charge failed"));
            }
            self.resolved
                .insert(request.logical_ref.clone(), Arc::unwrap_or_clone(scene));
        }
        self.resolved.resolve(request, ledger)
    }

    fn condition_external(
        &self,
        scene: &mut CoreScene,
        steps: &[ExternalCleanupStep],
        def_name: &str,
        logical_ref: &str,
        ledger: &mut ModelLedger,
        control: &ExternalCleanupControl<'_>,
    ) -> Result<ExternalCleanupReport, ModelError> {
        baozi::model_cleanup::condition_external_scene(
            scene,
            steps,
            def_name,
            logical_ref,
            ledger,
            control,
        )
    }
}

struct AssetCharge<'a> {
    ledger: &'a mut ModelLedger,
    error: Option<ModelError>,
}

impl Write for AssetCharge<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.ledger.charge_memory(text.len()).map_err(|err| {
            self.error = Some(err);
            fmt::Error
        })
    }
}

pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<CompiledModel>()?;
    module.add_class::<ModelDiagnostic>()?;
    module.add_function(wrap_pyfunction!(canonicalize_recipe_json, module)?)?;
    module.add_function(wrap_pyfunction!(compile_recipe_json, module)?)?;
    module.add_function(wrap_pyfunction!(parse_bzi_to_recipe_json, module)?)?;
    module.add_function(wrap_pyfunction!(format_recipe_bzi, module)?)?;
    module.add_function(wrap_pyfunction!(compile_recipe_text, module)?)?;
    module.add_function(wrap_pyfunction!(_check_model_encoding, module)?)?;
    Ok(())
}
