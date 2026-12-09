//! Deterministic Scene lowering and export precision validation.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use baozi_core::{AuthoredTransform64, MeshId, Node, NodeId, Scene, ValidationError};

use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Mat4D, Vec3D};
use crate::mating::MatingRelation;
use crate::recipe::TransformDef;
use crate::socket::Socket;

mod animation;
mod assembly;
mod geometry;
mod instances;
mod mating;
mod morphs;
mod normals;
mod placement;
mod precision;
mod rig;
mod tangents;

pub(crate) use assembly::{bill_material_clone, bill_scene_clone};
#[cfg(test)]
pub(crate) use normals::smooth_corner_normals;
pub(crate) use normals::{corner_shading, polygon_shading, smooth_corner_normals_weighted};
pub(crate) use precision::polygon as delivery_polygon;
pub(crate) use precision::quantize_and_heal_f32_if_needed;
pub use precision::validate_f32_quantization_safety;
pub(crate) use precision::validate_quantization;

pub(crate) struct SceneLowerer<'control> {
    pub(crate) scene: Scene,
    pub(crate) ledger: ModelLedger,
    pub(crate) sockets: BTreeMap<String, Socket>,
    pub(crate) seams: usize,
    pub(crate) mating_relations: Vec<MatingRelation>,
    pending_mates: Vec<mating::PendingMating>,
    decal_cards: Vec<placement::PendingDecalCard>,
    control: CsgControl<'control>,
    smooth_angle_deg: f64,
    pub(crate) normal_weighting: crate::NormalWeighting,
    pub(crate) validate_f32_export_precision: bool,
    named: BTreeMap<String, NodeId>,
    mass_definitions: BTreeMap<usize, Arc<str>>,
    pending_collision_filters: Vec<(NodeId, String)>,
    folded_link_parts: BTreeMap<String, NodeId>,
    meshes_by_source: instances::MeshCache,
    joint_names: BTreeSet<String>,
    rig_targets: rig::RigTargets,
    pending_skin_bindings: Vec<placement::PendingSkinBinding>,
    pending_rigid_bodies: Vec<placement::PendingRigidBody>,
    mesh_bind_frames: BTreeMap<NodeId, Mat4D>,
    pub(crate) skeletons: Arc<crate::rig::ValidatedSkeletons>,
}

impl<'control> SceneLowerer<'control> {
    pub(crate) fn new(
        scene: Scene,
        ledger: ModelLedger,
        control: CsgControl<'control>,
        smooth_angle_deg: f64,
    ) -> Self {
        Self {
            scene,
            ledger,
            sockets: BTreeMap::new(),
            seams: 0,
            mating_relations: Vec::new(),
            pending_mates: Vec::new(),
            decal_cards: Vec::new(),
            control,
            smooth_angle_deg,
            normal_weighting: crate::NormalWeighting::default(),
            validate_f32_export_precision: false,
            named: BTreeMap::new(),
            mass_definitions: BTreeMap::new(),
            pending_collision_filters: Vec::new(),
            folded_link_parts: BTreeMap::new(),
            meshes_by_source: Default::default(),
            joint_names: BTreeSet::new(),
            rig_targets: rig::RigTargets::default(),
            pending_skin_bindings: Vec::new(),
            pending_rigid_bodies: Vec::new(),
            mesh_bind_frames: BTreeMap::new(),
            skeletons: Default::default(),
        }
    }

    fn add_node(&mut self, parent: Option<NodeId>, node: Node) -> Result<NodeId, ModelError> {
        self.ledger.charge_instances(1)?;
        self.ledger.charge_buffer(1, size_of::<Node>())?;
        if let Some(parent) = parent {
            self.scene.add_child_node(parent, node).map_err(scene_error)
        } else {
            Ok(self.scene.add_root_node(node))
        }
    }

    fn remember_mass_sources(
        &mut self,
        first: usize,
        definition: &Arc<str>,
    ) -> Result<(), ModelError> {
        let indices = first..self.scene.mesh_instances.len();
        self.ledger
            .charge_buffer(indices.len(), size_of::<(usize, Arc<str>)>() + 32)?;
        for index in indices {
            self.control.check()?;
            self.mass_definitions.insert(index, Arc::clone(definition));
        }
        Ok(())
    }

    fn animation_target(&mut self, name: &str) -> Result<NodeId, ModelError> {
        let joint = self
            .rig_targets
            .resolve(name, &self.scene, &mut self.ledger, self.control)?;
        let placement = self.named.get(name).copied();
        if joint.is_some() && placement.is_some() {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                format!("ambiguous animation target {name:?}; use <instance_name>/<joint_name>"),
            ));
        }
        if let Some(target) = joint.or(placement) {
            return Ok(target);
        }
        if let Some(&owner) = self.folded_link_parts.get(name) {
            let node = &self.scene[owner];
            let label = node.name.clone().unwrap_or_else(|| format!("node {owner}"));
            let kind = if node.rigid_body.is_some() {
                "rigid_body"
            } else {
                "physics"
            };
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                format!(
                    "animation target {name:?} is folded into {kind} link {label:?}. Independent sub-part animation is unsupported"
                ),
            )
            .at_node(name));
        }
        Err(ModelError::new(
            ModelErrorKind::UnknownReference,
            format!("unknown animation placement or joint {name:?}"),
        ))
    }

    fn bill_surface(&mut self, (vertices, triangles): (usize, usize)) -> Result<(), ModelError> {
        self.ledger.charge_geometry(vertices, triangles)?;
        self.ledger.charge_buffer(vertices, 72)?;
        self.ledger.charge_buffer(triangles, 256)
    }

    fn add_mesh(
        &mut self,
        node: NodeId,
        mut mesh: baozi_core::LogicalMesh,
        animated_overrides: bool,
    ) -> Result<baozi_core::MeshInstanceId, ModelError> {
        if mesh.name.is_none() {
            mesh.name.clone_from(&self.scene[node].name);
        }
        for primitive in &mut mesh.primitives {
            tangents::prepare(
                primitive,
                &self.scene.materials,
                None,
                &mut self.ledger,
                self.control,
            )?;
            if animated_overrides || !primitive.morph_deltas.is_empty() {
                tangents::promote_animated_frames(primitive, &mut self.ledger, self.control)?;
            }
        }
        let id = MeshId::new(u32::try_from(self.scene.meshes.len()).map_err(|_| overflow())?);
        self.scene.meshes.push(mesh);
        self.scene.add_mesh_instance(node, id).map_err(scene_error)
    }
}

pub(crate) fn scene_error(err: ValidationError) -> ModelError {
    ModelError::new(ModelErrorKind::SceneValidation, err.to_string())
}

fn core_trs(def: TransformDef) -> Result<AuthoredTransform64, ModelError> {
    if def == TransformDef::default() {
        return Ok(AuthoredTransform64::IDENTITY);
    }
    let [(sx, cx), (sy, cy), (sz, cz)] = def
        .rotate_deg
        .map(|angle| (angle.to_radians() * 0.5).sin_cos());
    let transform = AuthoredTransform64::Trs {
        translation: def.translate,
        rotation: [
            sx * cy * cz - cx * sy * sz,
            cx * sy * cz + sx * cy * sz,
            cx * cy * sz - sx * sy * cz,
            cx * cy * cz + sx * sy * sz,
        ],
        scale: def.scale,
    };
    if !transform.is_valid() || !transform.to_f32().is_valid() {
        return Err(ModelError::singular_transform(
            "scene node TRS is not representable in core",
        ));
    }
    Ok(transform)
}

fn core_matrix(mat: &Mat4D) -> Result<AuthoredTransform64, ModelError> {
    let transform = AuthoredTransform64::Matrix(transpose(mat));
    if !transform.is_valid() || !transform.to_f32().is_valid() {
        return Err(ModelError::singular_transform(
            "scene node matrix is not representable in core",
        ));
    }
    Ok(transform)
}

pub(crate) fn transpose(matrix: &Mat4D) -> Mat4D {
    std::array::from_fn(|row| std::array::from_fn(|column| matrix[column][row]))
}

fn node_matrix(node: &Node) -> Mat4D {
    transpose(&node.local_transform_f64().to_matrix_f64())
}

fn narrow(value: Vec3D) -> [f32; 3] {
    value.map(|v| v as f32)
}
