use baozi_core::{
    AuthoredTransform, FrontFaceWinding, Handedness, MaterialId, MetadataValue, Node, NodeId,
    Positions, Scene,
};

use super::placement::LinkGeometryRole;
use super::{SceneLowerer, core_matrix, scene_error};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{
    convert_external_material_uvs, convert_external_primitive_uvs, orient_external_primitive,
    scene_space_matrix, visit_instances,
};
use crate::material::MaterialSlotId;
use crate::math::{Mat4D, mul};

mod accounting;

pub(crate) use accounting::{bill_material_clone, bill_scene_clone};

impl SceneLowerer<'_> {
    pub(super) fn external(
        &mut self,
        source: &Scene,
        parent: NodeId,
        residual: &Mat4D,
        material: Option<MaterialSlotId>,
    ) -> Result<(), ModelError> {
        let mut source = prepare_external(source, &mut self.ledger, self.control)?;
        let mat = mul(residual, &scene_space_matrix(source.space)?);
        let mut placement = Node::new();
        placement.name = source.name.take();
        placement.transform = core_matrix(&mat)?;
        let authored_metadata = std::mem::take(&mut source.metadata);
        if !authored_metadata.is_empty() {
            placement.metadata.insert(
                "baozi_model_external_metadata".into(),
                MetadataValue::Map(authored_metadata),
            );
        }
        source.space = self.scene.space;
        let roots = source.roots.clone();
        let placement_id = self
            .scene
            .add_child_node(parent, placement)
            .map_err(scene_error)?;
        let map = self.scene.append(source).map_err(scene_error)?;
        for root in roots {
            let id = map[root];
            self.scene[id].parent = Some(placement_id);
            self.scene[placement_id].children.push(id);
        }
        self.scene
            .roots
            .truncate(self.scene.roots.len() - self.scene[placement_id].children.len());
        let materials = &self.scene.materials;
        let material = material.map(|slot| MaterialId::new(slot.0));
        for id in map.meshes {
            for primitive in &mut self.scene.meshes[id.index()].primitives {
                super::tangents::prepare(
                    primitive,
                    materials,
                    material,
                    &mut self.ledger,
                    self.control,
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn external_on_link(
        &mut self,
        source: &Scene,
        node: NodeId,
        residual: &Mat4D,
        material: Option<MaterialSlotId>,
        role: LinkGeometryRole,
    ) -> Result<(), ModelError> {
        let basis = mul(residual, &scene_space_matrix(source.space)?);
        let mut staged = prepare_external(source, &mut self.ledger, self.control)?;
        staged.space = self.scene.space;
        let mut instances = std::mem::take(&mut staged.mesh_instances);
        self.ledger
            .charge_buffer(instances.len(), size_of::<bool>())?;
        let mut attached = vec![false; instances.len()];
        visit_instances(
            source,
            None,
            &mut self.ledger,
            self.control,
            |placed, ledger| {
                let Some(role) = role.map_role(placed.instance.collision_role) else {
                    return Ok(());
                };
                if placed.instance.skin.is_some() {
                    return Err(ModelError::new(
                        ModelErrorKind::InvalidRecipe,
                        "an external link mesh requires a static placement without skinning",
                    ));
                }
                let instance = &mut instances[placed.id.index()];
                attached[placed.id.index()] = true;
                ledger.charge_buffer(placed.placements().len(), size_of::<AuthoredTransform>())?;
                let mut transforms = Vec::with_capacity(placed.placements().len());
                for local in placed.placements() {
                    self.control.check()?;
                    transforms.push(core_matrix(&mul(&basis, &local))?);
                }
                instance.collision_role = role;
                instance.instance_transforms = Some(transforms);
                Ok(())
            },
        )?;
        // Imported node placement is folded into each mesh occurrence at the
        // rest pose. Append only the arenas needed by those mesh occurrences.
        staged.name = None;
        staged.metadata.clear();
        staged.roots.clear();
        staged.nodes.clear();
        staged.cameras.clear();
        staged.lights.clear();
        staged.skins.clear();
        staged.animations.clear();
        staged.vrm = None;
        let map = self.scene.append(staged).map_err(scene_error)?;
        let material = material.map(|slot| MaterialId::new(slot.0));
        for mesh in map.meshes.iter().copied() {
            for primitive in &mut self.scene.meshes[mesh.index()].primitives {
                self.control.check()?;
                if let Some(material) = material {
                    primitive.material = Some(material);
                    primitive.material_variants.clear();
                }
                super::tangents::prepare(
                    primitive,
                    &self.scene.materials,
                    material,
                    &mut self.ledger,
                    self.control,
                )?;
            }
        }
        for (active, mut instance) in attached.into_iter().zip(instances) {
            self.control.check()?;
            if active {
                instance.node = node;
                instance.mesh = map[instance.mesh];
                let id = self
                    .scene
                    .add_mesh_instance(node, instance.mesh)
                    .map_err(scene_error)?;
                self.scene[id] = instance;
            }
        }
        Ok(())
    }
}

fn prepare_external(
    scene: &Scene,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Scene, ModelError> {
    bill_external(scene, ledger, control)?;
    let mut source = scene.clone();
    let space = source.space;
    // A mirrored occurrence carries the basis reflection in its transform.
    let reverse = (space.handedness == Some(Handedness::LeftHanded))
        ^ (space.front_face_winding == Some(FrontFaceWinding::Clockwise));
    for mesh in &mut source.meshes {
        for primitive in &mut mesh.primitives {
            control.check()?;
            if reverse {
                orient_external_primitive(primitive, true, ledger, control)?;
            }
            convert_external_primitive_uvs(space, primitive, control)?;
            if matches!(primitive.positions, Positions::F32(_)) {
                primitive.positions =
                    Positions::F64(std::mem::take(&mut primitive.positions).into_f64_vec());
            }
        }
    }
    convert_external_material_uvs(space, &mut source.materials, control)?;
    Ok(source)
}

fn bill_external(
    scene: &Scene,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    bill_scene_clone(scene, ledger, control)?;
    ledger.charge_instances(scene.nodes.len().checked_add(1).ok_or_else(overflow)?)?;
    ledger.charge_buffer(1, size_of::<Node>())?;
    ledger.charge_buffer(scene.roots.len(), size_of::<NodeId>())?;
    for mesh in &scene.meshes {
        control.check()?;
        for primitive in &mesh.primitives {
            ledger.charge_geometry(primitive.positions.len(), primitive.face_count())?;
            if let Positions::F32(positions) = &primitive.positions {
                ledger.charge_buffer(positions.len(), size_of::<[f64; 3]>())?;
            }
        }
    }
    for instance in &scene.mesh_instances {
        let count = instance.instance_transforms.as_ref().map_or(1, Vec::len);
        ledger.charge_instances(count)?;
        for primitive in &scene[instance.mesh].primitives {
            ledger.charge_geometry(
                product(count, primitive.positions.len())?,
                product(count, primitive.face_count())?,
            )?;
        }
    }
    Ok(())
}
