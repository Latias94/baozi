use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::{self, Write};
use std::sync::Arc;

use baozi::model::csg::{CsgControl, CsgEngineKind};
use baozi::model::external::{
    ExternalAssetRequest, ExternalAssetResolver, MemoryAssetResolver, ResolvedExternalAsset,
};
use baozi::model::recipe::params::{ParamValue, TemplateBudget};
use baozi::model::socket::Socket;
use baozi::model::{
    CompileOptions, CompileStats, CompiledModel as CoreModel, DiagnosticSeverity, ModelBudget,
    ModelError, ModelErrorKind, ModelLedger, Recipe, compile_recipe,
};
use baozi::{ImportLimits, Scene as CoreScene};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyMapping, PyString, PyTuple};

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
    recipe_json: &str,
    params: Option<&Bound<'_, PyMapping>>,
    budget: Option<&Bound<'_, PyDict>>,
) -> PyResult<(String, String)> {
    let budget = model_budget(budget)?;
    let overrides = param_values(params)?;
    py.detach(|| {
        let recipe =
            Recipe::from_json_with_params(recipe_json.as_bytes(), &overrides, &budget)?.recipe;
        Ok((recipe.to_canonical_json()?, recipe.digest()?))
    })
    .map_err(|err| error::model(py, err))
}

/// Compiles bounded v1 recipe JSON using assets supplied by the caller.
#[pyfunction]
#[pyo3(signature = (recipe_json, *, params=None, budget=None, engine="auto", validate_f32_precision=false, smooth_angle_deg=45.0, check_coarse_overlap=false, embed_mating_metadata=false, assets=None, cancellation=None))]
#[allow(clippy::too_many_arguments, reason = "public Python keyword options")]
fn compile_recipe_json(
    py: Python<'_>,
    recipe_json: &str,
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
            let recipe =
                Recipe::from_json_with_params(recipe_json.as_bytes(), &overrides, &budget)?.recipe;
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
    module.add_function(wrap_pyfunction!(_check_model_encoding, module)?)?;
    Ok(())
}
