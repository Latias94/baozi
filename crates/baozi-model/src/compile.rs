//! Bounded, deterministic evaluation of a procedural recipe.

use std::collections::BTreeMap;
use std::sync::Arc;

use baozi_core::{KinematicJoint, Material, PbrMetallicRoughness, Scene, TextureBinding};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::budget::{ModelBudget, ModelLedger, ModelUsage};
use crate::csg::{CsgControl, CsgEngineKind, ManifoldSolid};
use crate::error::{DiagnosticSeverity, ModelDiagnostic, ModelError, ModelErrorKind};
use crate::external::{ExternalAssetResolver, ExternalCleanupReport};
use crate::lower::{SceneLowerer, scene_error, validate_quantization};
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, invert_affine, mul, trs};
use crate::mating::{MatingPatch, MatingRelation};
use crate::mesh::PolyMesh;
use crate::recipe::{InstanceNode, Recipe, RigidBodyDef, TransformDef, compute_build_key};
use crate::rig::SkinBindDef;
use crate::socket::{Aabb64, Socket};
use crate::texture::baked::GeneratedTextures;

mod boolean;
mod bounds;
mod components;
mod conditioning;
mod convex;
mod evaluate;
mod graph;
mod modifiers;
mod primitive_budget;
mod relational;
mod sockets;
mod support;
mod surface;
mod workplane;

pub(crate) use graph::validate as validate_graph;

/// Weighting used to combine incident faces within a smooth corner fan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum NormalWeighting {
    /// Add the area vector of every incident triangle.
    #[default]
    TriangleArea,
    /// Weight each logical polygon once by the square of its relative area.
    FaceWeighted,
}

/// Options affecting compilation or the resulting asset's cache identity.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct CompileOptions {
    /// Default backend algorithm for operations without an explicit engine.
    pub default_engine: CsgEngineKind,
    /// Reject geometry that cannot be safely quantized to single precision.
    pub validate_f32_export_precision: bool,
    /// Maximum dihedral angle for joining adjacent smooth fans.
    pub smooth_angle_deg: f64,
    /// How each logical face contributes to a smooth corner normal.
    pub normal_weighting: NormalWeighting,
    /// Emit coarse bounding-box overlap warnings for siblings.
    pub check_coarse_overlap: bool,
    /// Serialize the compiled mating declarations into scene metadata.
    pub embed_mating_metadata: bool,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            default_engine: CsgEngineKind::Auto,
            validate_f32_export_precision: false,
            smooth_angle_deg: 45.0,
            normal_weighting: NormalWeighting::TriangleArea,
            check_coarse_overlap: false,
            embed_mating_metadata: false,
        }
    }
}

impl CompileOptions {
    pub(crate) fn normal_shading(&self) -> (f64, NormalWeighting) {
        (self.smooth_angle_deg, self.normal_weighting)
    }

    /// Enables rejection of geometry that loses integrity at single precision.
    #[must_use]
    pub const fn with_f32_export_precision_validation(mut self, enabled: bool) -> Self {
        self.validate_f32_export_precision = enabled;
        self
    }

    fn identity_tag(self) -> String {
        let engine = match self.default_engine {
            CsgEngineKind::Auto => "Auto",
            CsgEngineKind::Exact => "Exact",
            CsgEngineKind::Robust => "Robust",
        };
        let mut tag = format!(
            "CompileOptions {{ default_engine: {engine}, validate_f32_export_precision: {}, smooth_angle_deg: {:?}, check_coarse_overlap: {} }};csg={}",
            self.validate_f32_export_precision,
            self.smooth_angle_deg,
            self.check_coarse_overlap,
            crate::has_csg_backend(),
        );
        if self.embed_mating_metadata {
            tag.push_str(";mating_metadata=v1");
        }
        if self.normal_weighting == NormalWeighting::FaceWeighted {
            tag.push_str(";normal_weighting=face_weighted");
        }
        tag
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
    /// Identity of the recipe, dependencies, effective options, and executed cleanup adapters.
    pub build_key: String,
    /// Resolved logical references and content digests used to build the scene.
    pub external_assets: BTreeMap<String, String>,
    /// Resource usage and output statistics.
    pub stats: CompileStats,
    /// World-space sockets keyed by placement path and local socket name.
    pub sockets: BTreeMap<String, Socket>,
    /// Mating patches tied to the emitted target and child mesh nodes.
    pub mating_relations: Vec<MatingRelation>,
    /// Reports for evaluated external cleanup definitions, in evaluation order.
    pub cleanup_reports: Vec<ExternalCleanupReport>,
}

#[derive(Clone)]
pub(crate) enum Shape {
    Polygon(Arc<PolyMesh>, (usize, usize)),
    Solid(Arc<ManifoldSolid>),
    Group(Arc<[Placement]>),
    External(Arc<ExternalShape>),
}

pub(crate) struct ExternalShape {
    pub(crate) scene: Scene,
    logical_ref: Arc<str>,
}

#[derive(Clone)]
pub(crate) struct Evaluated {
    pub(crate) definition: Option<Arc<str>>,
    pub(crate) shape: Shape,
    pub(crate) mat: Mat4D,
    bounds: Option<Aabb64>,
    pub(crate) sockets: Arc<BTreeMap<String, Socket>>,
    pub(crate) reconcile_mating: bool,
    pub(crate) decal_cards: Arc<[crate::ops::decal::card::PlacedDecalCard]>,
    surface: Option<Arc<surface::SurfaceStack>>,
    packed_uv: bool,
}

impl Evaluated {
    fn new(shape: Shape, bounds: Option<Aabb64>) -> Self {
        Self {
            definition: None,
            shape,
            mat: IDENTITY,
            bounds,
            sockets: Arc::default(),
            reconcile_mating: false,
            decal_cards: Arc::default(),
            surface: None,
            packed_uv: false,
        }
    }

    fn transformed(mut self, mat: &Mat4D) -> Result<Self, ModelError> {
        self.mat = mul(mat, &self.mat);
        invert_affine(&self.mat)?;
        Ok(self)
    }

    fn coarse_bounds(&self) -> Option<Aabb64> {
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
    // An atlas can bake the placement material into this leaf while its children still inherit it.
    pub(crate) baked_placement_material: bool,
    pub(crate) children: Vec<Placement>,
    pub(crate) pivot: bool,
    pub(crate) mount: Option<Box<Mount>>,
    pub(crate) legacy_mate: Option<Box<MatingPatch>>,
    pub(crate) skin: Option<Arc<SkinBindDef>>,
    pub(crate) morph_weights: Option<Arc<BTreeMap<String, f64>>>,
    pub(crate) link: Option<Arc<Link>>,
    bounds: Option<Aabb64>,
}

pub(crate) struct Link {
    pub(crate) rigid_body: Option<RigidBodyDef>,
    pub(crate) joint: Option<KinematicJoint>,
    pub(crate) collision: Option<Arc<Evaluated>>,
    pub(crate) is_site: bool,
}

#[derive(Clone)]
pub(crate) struct Mount {
    pub(crate) frame: Mat4D,
    pub(crate) child_offset: Mat4D,
    pub(crate) patch: MatingPatch,
}

struct Evaluator<'a, 'control> {
    recipe: &'a Recipe,
    ledger: ModelLedger,
    options: &'a CompileOptions,
    assets: crate::texture::external::BuildAssets<'a>,
    control: CsgControl<'control>,
    memo: BTreeMap<Arc<str>, Arc<Evaluated>>,
    surface_memo: BTreeMap<String, Arc<Evaluated>>,
    socket_memo: BTreeMap<String, BTreeMap<usize, sockets::SocketMemoEntry>>,
    materials: BTreeMap<String, MaterialSlotId>,
    diagnostics: Vec<ModelDiagnostic>,
    cleanup_reports: Vec<ExternalCleanupReport>,
    generated_textures: GeneratedTextures,
    generated_materials: Vec<usize>,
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
        let json = recipe.canonical_json_after_graph_validation(&mut ledger, control)?;
        crate::recipe::hex_digest(&Sha256::digest(json.as_bytes()))
    };
    let skeletons = crate::rig::validate_skeletons(&recipe.skeletons, &mut ledger, control)?;
    let mut scene = Scene::new();
    scene.space = recipe.up_axis.scene_space();
    scene.name.clone_from(&recipe.name);
    scene.materials.push(Material::pbr_metallic_roughness(
        PbrMetallicRoughness::default(),
    ));
    let mut materials = BTreeMap::new();
    let mut assets = crate::texture::external::BuildAssets::new(resolver);
    let (textures, generated_textures) = crate::texture::lower_textures(
        &recipe.textures,
        &mut scene,
        &mut assets,
        &mut ledger,
        control,
    )?;
    ledger.charge_buffer(recipe.materials.len(), size_of::<Material>())?;
    for (name, def) in &recipe.materials {
        control.check()?;
        ledger.charge_buffer(def.binding_count(), size_of::<TextureBinding>())?;
        let material = def
            .lower(name, &textures)
            .map_err(|err| err.at_material(name))?;
        let id = u32::try_from(scene.materials.len()).map_err(|_| crate::budget::overflow())?;
        materials.insert(name.clone(), MaterialSlotId(id));
        scene.materials.push(material);
    }
    let mut eval = Evaluator {
        recipe,
        ledger,
        options,
        assets,
        control,
        memo: BTreeMap::new(),
        surface_memo: BTreeMap::new(),
        socket_memo: BTreeMap::new(),
        materials,
        diagnostics: Vec::new(),
        cleanup_reports: Vec::new(),
        generated_textures,
        generated_materials: Vec::new(),
        scene,
    };
    let roots = eval.instances(&recipe.roots, 1, None, None, None)?;
    eval.check_overlap(&roots);
    eval.suppress_intermediate_island_warnings()?;
    let baked_textures = eval.generated_textures.baked_ids(&mut eval.ledger)?;
    eval.generated_textures.release_pixels(&mut eval.ledger);
    let Evaluator {
        mut ledger,
        scene,
        assets,
        mut diagnostics,
        cleanup_reports,
        generated_materials,
        ..
    } = eval;
    let dependencies = assets.finish(&mut ledger);
    // Generated images precede the imported scenes appended during lowering.
    let generated_images = scene.images.len();
    let mut lowerer = SceneLowerer::new(scene, ledger, control, options.smooth_angle_deg);
    lowerer.normal_weighting = options.normal_weighting;
    lowerer.validate_f32_export_precision = options.validate_f32_export_precision;
    lowerer.skeletons = Arc::new(skeletons);
    lowerer.roots(&roots)?;
    lowerer.validate_joint_bodies()?;
    lowerer.finish_collision_filters()?;
    lowerer.animations(&recipe.animations, &recipe.motions, &mut diagnostics)?;
    lowerer.validate_skin_animation_budget()?;
    lowerer.finish_mating(options.embed_mating_metadata, &mut diagnostics)?;
    lowerer.finish_decal_cards()?;
    surface::disambiguate_material_names(
        &mut lowerer.scene,
        generated_materials,
        &mut lowerer.ledger,
        control,
    )?;
    let image_count = lowerer.scene.images.len();
    surface::retain_live_atlases(
        &mut lowerer.scene,
        baked_textures,
        &mut lowerer.ledger,
        control,
    )?;
    let discarded_atlases = image_count - lowerer.scene.images.len();
    lowerer.prune_appearance(generated_images - discarded_atlases)?;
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
    let mut options_tag = options.identity_tag();
    crate::recipe::tag_surface_build(recipe, &mut options_tag);
    if recipe.defs.values().any(|node| {
        matches!(
            node,
            crate::recipe::NodeDef::AutoUv { .. }
                | crate::recipe::NodeDef::BakeSurfaceMaps { .. }
                | crate::recipe::NodeDef::ProjectDecal { .. }
        )
    }) {
        options_tag.push_str(";surface_stack=v1");
    }
    if !recipe.textures.is_empty() {
        options_tag.push_str(";generated_png=v2");
    }
    let build_key = cleanup_build_key(
        compute_build_key(&digest, &dependencies, &options_tag),
        &cleanup_reports,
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
        external_assets: dependencies,
        stats,
        sockets: lowerer.sockets,
        mating_relations: lowerer.mating_relations,
        cleanup_reports,
    })
}

fn cleanup_build_key(base: String, reports: &[ExternalCleanupReport]) -> String {
    if reports.is_empty() {
        return base;
    }
    let mut digest = Sha256::new();
    digest.update(b"baozi-model cleanup build key v1\0");
    digest.update((reports.len() as u64).to_le_bytes());
    let mut field = |value: &str| {
        digest.update((value.len() as u64).to_le_bytes());
        digest.update(value.as_bytes());
    };
    field(&base);
    for report in reports {
        field(&report.def_name);
        field(&report.logical_ref);
        field(&report.adapter_tag);
    }
    crate::recipe::hex_digest(&digest.finalize())
}

struct PlacementPath<'a> {
    group: Option<&'a str>,
    parent: Option<&'a Self>,
    index: usize,
    has_source: bool,
}

impl PlacementPath<'_> {
    fn attribute(&self, instance: &InstanceNode, error: ModelError) -> ModelError {
        if error.node.is_some() {
            return error;
        }
        let mut indices: Vec<_> = std::iter::successors(Some(self), |entry| entry.parent)
            .map(|entry| entry.index)
            .collect();
        indices.reverse();
        error.at_placement(instance.label(), self.group, &indices)
    }
}

impl Evaluator<'_, '_> {
    fn instances(
        &mut self,
        instances: &[InstanceNode],
        depth: usize,
        parent: Option<&Arc<Evaluated>>,
        group: Option<&str>,
        path: Option<&PlacementPath<'_>>,
    ) -> Result<Vec<Placement>, ModelError> {
        self.ledger.check_depth(depth)?;
        self.ledger
            .charge_buffer(instances.len(), size_of::<Placement>())?;
        let mut placements = Vec::with_capacity(instances.len());
        for (index, instance) in instances.iter().enumerate() {
            let path = PlacementPath {
                group,
                parent: path,
                index,
                has_source: instance.source.is_some(),
            };
            placements.push(
                self.instance(instance, depth, parent, &path)
                    .map_err(|error| path.attribute(instance, error))?,
            );
        }
        Ok(placements)
    }

    fn instance(
        &mut self,
        instance: &InstanceNode,
        depth: usize,
        parent: Option<&Arc<Evaluated>>,
        path: &PlacementPath<'_>,
    ) -> Result<Placement, ModelError> {
        let value = if let Some(source) = &instance.source {
            self.eval(source)?
        } else {
            self.ledger.charge_buffer(1, size_of::<Evaluated>())?;
            Arc::new(Evaluated::new(Shape::Group(Arc::from([])), None))
        };
        if !instance.morph_weights.is_empty() && !matches!(value.shape, Shape::External(_)) {
            return Err(crate::rig::invalid(
                "placement has no morph targets; available targets: none",
            ));
        }
        let mut authored = instance.transform;
        let link = self.link(instance)?;
        let mut mat = matrix(authored);
        invert_affine(&mat)?;
        let mount = if let Some(attach) = &instance.attach {
            let parent = parent.filter(|_| !instance.ground).ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    "attachment requires a parent placement and cannot be combined with ground",
                )
            })?;
            self.ledger.charge_buffer(1, size_of::<Mount>())?;
            Some(Box::new(self.mount(parent, &value, attach, true)?))
        } else {
            None
        };
        let skin = match &instance.skin {
            Some(skin)
                if matches!(
                    value.shape,
                    Shape::Polygon(..) | Shape::Solid(_) | Shape::Group(_)
                ) =>
            {
                self.ledger.charge_buffer(1, size_of::<SkinBindDef>())?;
                Some(Arc::new(skin.clone()))
            }
            Some(_) => {
                return Err(ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    "skin binding requires compiled mesh geometry or a group of meshes",
                ));
            }
            None => None,
        };
        let children = if instance.children.is_empty() {
            Vec::new()
        } else {
            self.ledger.charge_instances(instance.children.len())?;
            self.instances(
                &instance.children,
                depth + 1,
                Some(&value),
                path.group,
                Some(path),
            )?
        };
        let local_bounds = union_bounds(
            value
                .coarse_bounds()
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
            let up = self.recipe.up_axis.index();
            authored.translate[up] -= bounds.min[up];
            mat = matrix(authored);
        }
        if let Some(mount) = &mount {
            mat = mul(&mul(&mount.frame, &mat), &mount.child_offset);
            invert_affine(&mat)?;
        }
        let material = instance
            .material
            .as_deref()
            .map(|name| self.material(name))
            .transpose()?;
        let morph_weights = if instance.morph_weights.is_empty() {
            None
        } else {
            self.ledger.charge_buffer(
                instance.morph_weights.len(),
                size_of::<(String, f64)>() + 24,
            )?;
            for name in instance.morph_weights.keys() {
                self.control.check()?;
                self.ledger.charge_memory(name.len())?;
            }
            Some(Arc::new(instance.morph_weights.clone()))
        };
        Ok(Placement {
            value,
            mat,
            authored: Some(authored),
            name: instance.name.clone(),
            material,
            baked_placement_material: false,
            children,
            pivot: instance.source.is_none(),
            mount,
            legacy_mate: None,
            skin,
            morph_weights,
            link,
            bounds: local_bounds.map(|bounds| bounds.transform(&mat)),
        })
    }

    fn link(&mut self, instance: &InstanceNode) -> Result<Option<Arc<Link>>, ModelError> {
        if !instance.needs_link() {
            return Ok(None);
        }
        let rigid_body = instance.rigid_body.as_ref();
        let joint = instance.joint.as_ref();
        let collision = instance.collision.as_deref();
        if let Some(body) = rigid_body {
            body.validate()?;
            crate::recipe::validate_rigid_body_scale(instance.transform.scale)?;
            self.ledger
                .charge_buffer(body.disable_collision_with.len(), size_of::<String>())?;
            for name in &body.disable_collision_with {
                self.control.check()?;
                self.ledger.charge_memory(name.len())?;
            }
        }
        self.ledger.charge_buffer(1, size_of::<Link>())?;
        if let Some(joint) = joint {
            self.ledger.charge_memory(joint.name.len())?;
        }
        Ok(Some(Arc::new(Link {
            rigid_body: rigid_body.cloned(),
            joint: joint.map(|joint| joint.lower()).transpose()?,
            collision: collision.map(|source| self.eval(source)).transpose()?,
            is_site: instance.site,
        })))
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
    pub(crate) fn implicit(value: Arc<Evaluated>, mat: Mat4D) -> Self {
        let bounds = value.coarse_bounds().map(|bounds| bounds.transform(&mat));
        Self {
            value,
            mat,
            authored: None,
            name: None,
            material: None,
            baked_placement_material: false,
            children: Vec::new(),
            pivot: false,
            mount: None,
            legacy_mate: None,
            skin: None,
            morph_weights: None,
            link: None,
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
