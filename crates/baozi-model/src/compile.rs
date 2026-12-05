//! Bounded, deterministic evaluation of a procedural recipe.

use std::collections::BTreeMap;
use std::sync::Arc;

use baozi_core::{Material, PbrMetallicRoughness, Scene, SceneSpace};
use sha2::{Digest, Sha256};

use crate::budget::{ModelBudget, ModelLedger, ModelUsage};
use crate::csg::{CsgControl, CsgEngineKind, ManifoldSolid};
use crate::error::{DiagnosticSeverity, ModelDiagnostic, ModelError, ModelErrorKind};
use crate::external::ExternalAssetResolver;
use crate::lower::{SceneLowerer, scene_error, validate_quantization};
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, invert_affine, mul, trs};
use crate::mesh::PolyMesh;
use crate::recipe::{InstanceNode, Recipe, TransformDef, compute_build_key};
use crate::socket::{Aabb64, Socket};

mod bounds;
mod evaluate;
mod graph;
mod primitive_budget;
mod sockets;

/// Options affecting compilation or the resulting asset's cache identity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompileOptions {
    /// Default backend algorithm for operations without an explicit engine.
    pub default_engine: CsgEngineKind,
    /// Reject geometry that cannot be safely quantized to single precision.
    pub validate_f32_export_precision: bool,
    /// Maximum dihedral angle for joining adjacent smooth fans.
    pub smooth_angle_deg: f64,
    /// Emit coarse bounding-box overlap warnings for siblings.
    pub check_coarse_overlap: bool,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            default_engine: CsgEngineKind::Auto,
            validate_f32_export_precision: false,
            smooth_angle_deg: 45.0,
            check_coarse_overlap: false,
        }
    }
}

/// Resource usage and output statistics from a completed build.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompileStats {
    /// Cumulative ledger counters, including intermediates.
    pub usage: ModelUsage,
    /// Number of scene nodes emitted.
    pub node_count: usize,
    /// Number of distinct logical meshes emitted.
    pub mesh_count: usize,
    /// Total Boolean seam edges in emitted CSG surfaces.
    pub boolean_seam_edge_count: usize,
}

/// A validated scene and the data needed to identify or diagnose its build.
#[derive(Debug, Clone)]
pub struct CompiledModel {
    /// Validated scene in glTF space with double-precision procedural positions.
    pub scene: Scene,
    /// Non-fatal build observations in evaluation order.
    pub diagnostics: Vec<ModelDiagnostic>,
    /// SHA-256 identity of the canonical recipe, independent of dependencies.
    pub recipe_digest: String,
    /// Identity of the recipe, external dependencies and effective options.
    pub build_key: String,
    /// Resource usage and output statistics.
    pub stats: CompileStats,
    /// World-space sockets keyed by placement path and local socket name.
    pub sockets: BTreeMap<String, Socket>,
}

#[derive(Clone)]
pub(crate) enum Shape {
    Polygon(Arc<PolyMesh>, (usize, usize)),
    Solid(Arc<ManifoldSolid>),
    Group(Arc<[Placement]>),
    External(Arc<Scene>),
}

#[derive(Clone)]
pub(crate) struct Evaluated {
    pub(crate) shape: Shape,
    pub(crate) mat: Mat4D,
    bounds: Option<Aabb64>,
    pub(crate) sockets: Arc<BTreeMap<String, Socket>>,
}

impl Evaluated {
    fn new(shape: Shape, bounds: Option<Aabb64>) -> Self {
        Self {
            shape,
            mat: IDENTITY,
            bounds,
            sockets: Arc::default(),
        }
    }

    fn transformed(mut self, mat: &Mat4D) -> Result<Self, ModelError> {
        self.mat = mul(mat, &self.mat);
        invert_affine(&self.mat)?;
        Ok(self)
    }

    fn bounds(&self) -> Option<Aabb64> {
        self.bounds.map(|bounds| bounds.transform(&self.mat))
    }
}

#[derive(Clone)]
pub(crate) struct Placement {
    pub(crate) value: Arc<Evaluated>,
    pub(crate) mat: Mat4D,
    pub(crate) authored: Option<TransformDef>,
    pub(crate) name: Option<String>,
    pub(crate) material: Option<MaterialSlotId>,
    pub(crate) children: Vec<Placement>,
    bounds: Option<Aabb64>,
}

struct Evaluator<'a, 'control> {
    recipe: &'a Recipe,
    ledger: ModelLedger,
    options: &'a CompileOptions,
    resolver: &'a mut dyn ExternalAssetResolver,
    control: CsgControl<'control>,
    memo: BTreeMap<String, Arc<Evaluated>>,
    socket_memo: BTreeMap<String, BTreeMap<usize, sockets::SocketMemoEntry>>,
    materials: BTreeMap<String, MaterialSlotId>,
    dependencies: BTreeMap<String, String>,
    diagnostics: Vec<ModelDiagnostic>,
    scene: Scene,
}

/// Compiles a v1 recipe into a validated scene, charging shared resource limits.
/// For parameterized JSON, pass the recipe returned by [`Recipe::from_json_with_params`].
pub fn compile_recipe(
    recipe: &Recipe,
    budget: &ModelBudget,
    options: &CompileOptions,
    resolver: &mut dyn ExternalAssetResolver,
    control: CsgControl<'_>,
) -> Result<CompiledModel, ModelError> {
    control.check()?;
    if !(0.0..=180.0).contains(&options.smooth_angle_deg) {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRecipe,
            "smooth angle must be within 0..=180 degrees",
        ));
    }
    let mut ledger = ModelLedger::new(budget);
    crate::recipe::charge_recipe_structure(recipe, &mut ledger)?;
    graph::validate(recipe, &mut ledger, control)?;
    ledger.charge_instances(recipe.roots.len())?;
    ledger.charge_buffer(recipe.roots.len(), size_of::<Placement>())?;
    let digest = {
        let json = recipe.canonical_json_bounded(&mut ledger)?;
        crate::recipe::hex_digest(&Sha256::digest(json.as_bytes()))
    };
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.name.clone_from(&recipe.name);
    scene.materials.push(Material::pbr_metallic_roughness(
        PbrMetallicRoughness::default(),
    ));
    let mut materials = BTreeMap::new();
    ledger.charge_buffer(recipe.materials.len(), size_of::<Material>())?;
    for (name, def) in &recipe.materials {
        def.validate()?;
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
            base_color: def.base_color,
            metallic: def.metallic,
            roughness: def.roughness,
        });
        material.name = Some(name.clone());
        material.emissive = def.emissive;
        material.double_sided = def.double_sided;
        let id = u32::try_from(scene.materials.len()).map_err(|_| crate::budget::overflow())?;
        materials.insert(name.clone(), MaterialSlotId(id));
        scene.materials.push(material);
    }
    let mut eval = Evaluator {
        recipe,
        ledger,
        options,
        resolver,
        control,
        memo: BTreeMap::new(),
        socket_memo: BTreeMap::new(),
        materials,
        dependencies: BTreeMap::new(),
        diagnostics: Vec::new(),
        scene,
    };
    let roots = eval.instances(&recipe.roots, 1)?;
    eval.check_overlap(&roots);
    let Evaluator {
        ledger,
        scene,
        dependencies,
        diagnostics,
        ..
    } = eval;
    let mut lowerer = SceneLowerer::new(scene, ledger, control, options.smooth_angle_deg);
    for (index, root) in roots.iter().enumerate() {
        lowerer.root(root, index)?;
    }
    lowerer.animations(&recipe.animations)?;
    control.check()?;
    if let Some(cancel) = control.cancel {
        lowerer
            .scene
            .validate_with_cancellation(cancel)
            .map_err(|err| control.check().err().unwrap_or_else(|| scene_error(err)))?;
    } else {
        lowerer.scene.validate().map_err(scene_error)?;
    }
    if options.validate_f32_export_precision {
        validate_quantization(&lowerer.scene, control)?;
    }
    control.check()?;
    let build_key = compute_build_key(
        &digest,
        &dependencies,
        &format!("{options:?};csg={}", crate::has_csg_backend()),
    );
    let stats = CompileStats {
        usage: lowerer.ledger.usage(),
        node_count: lowerer.scene.nodes.len(),
        mesh_count: lowerer.scene.meshes.len(),
        boolean_seam_edge_count: lowerer.seams,
    };
    Ok(CompiledModel {
        scene: lowerer.scene,
        diagnostics,
        recipe_digest: digest,
        build_key,
        stats,
        sockets: lowerer.sockets,
    })
}

impl Evaluator<'_, '_> {
    fn instances(
        &mut self,
        instances: &[InstanceNode],
        depth: usize,
    ) -> Result<Vec<Placement>, ModelError> {
        self.ledger.check_depth(depth)?;
        self.ledger
            .charge_buffer(instances.len(), size_of::<Placement>())?;
        let mut placements = Vec::with_capacity(instances.len());
        for instance in instances {
            let value = self.eval(&instance.source)?;
            let mut authored = instance.transform;
            let mut mat = matrix(authored);
            invert_affine(&mat)
                .map_err(|err| err.at_node(instance.name.as_deref().unwrap_or(&instance.source)))?;
            let children = if instance.children.is_empty() {
                Vec::new()
            } else {
                self.ledger.charge_instances(instance.children.len())?;
                self.instances(&instance.children, depth + 1)?
            };
            let local_bounds = union_bounds(
                value
                    .bounds()
                    .into_iter()
                    .chain(children.iter().filter_map(|child| child.bounds)),
            );
            if instance.ground {
                let bounds = self
                    .placed_bounds(&value, &children, &mat, depth)?
                    .ok_or_else(|| {
                        ModelError::new(
                            ModelErrorKind::InvalidRecipe,
                            "cannot ground a placement without bounds",
                        )
                    })?;
                authored.translate[1] -= bounds.min[1];
                mat = matrix(authored);
            }
            let material = instance
                .material
                .as_deref()
                .map(|name| self.material(name))
                .transpose()?;
            placements.push(Placement {
                value,
                mat,
                authored: Some(authored),
                name: instance.name.clone(),
                material,
                children,
                bounds: local_bounds.map(|bounds| bounds.transform(&mat)),
            });
        }
        Ok(placements)
    }

    fn material(&self, name: &str) -> Result<MaterialSlotId, ModelError> {
        self.materials
            .get(name)
            .copied()
            .ok_or_else(|| unknown("material", name))
    }

    fn check_overlap(&mut self, placements: &[Placement]) {
        if !self.options.check_coarse_overlap {
            return;
        }
        let overlap = placements.iter().enumerate().find_map(|(i, left)| {
            let left = left.bounds?;
            Some((
                i,
                placements[..i].iter().position(|right| {
                    right
                        .bounds
                        .is_some_and(|right| left.overlaps_coarse(&right, 1e-9))
                })?,
            ))
        });
        if let Some((i, j)) = overlap {
            self.diagnostics.push(ModelDiagnostic {
                code: "coarse_aabb_overlap".into(),
                severity: DiagnosticSeverity::Warning,
                message: format!("coarse bounds overlap between sibling placements {j} and {i}"),
                node: placements[i].name.clone(),
            });
        }
    }
}

impl Placement {
    fn implicit(value: Arc<Evaluated>, mat: Mat4D) -> Self {
        let bounds = value.bounds().map(|bounds| bounds.transform(&mat));
        Self {
            value,
            mat,
            authored: None,
            name: None,
            material: None,
            children: Vec::new(),
            bounds,
        }
    }
}

fn matrix(def: TransformDef) -> Mat4D {
    trs(def.translate, def.rotate_deg, def.scale)
}

fn unknown(category: &str, name: &str) -> ModelError {
    ModelError::new(
        ModelErrorKind::UnknownReference,
        format!("unknown {category} {name:?}"),
    )
}

fn union_bounds(bounds: impl IntoIterator<Item = Aabb64>) -> Option<Aabb64> {
    bounds.into_iter().reduce(|left, right| left.union(&right))
}
