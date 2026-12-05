use baozi_core::{
    FrontFaceWinding, Handedness, MaterialId, MetadataValue, Node, NodeId, Positions, Scene,
};

use super::{SceneLowerer, core_matrix, scene_error};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{
    convert_external_material_uvs, convert_external_primitive_uvs, reverse_external_winding,
    scene_space_matrix,
};
use crate::material::MaterialSlotId;
use crate::math::{Mat4D, mul};

mod accounting;

impl SceneLowerer<'_> {
    pub(super) fn external(
        &mut self,
        source: &Scene,
        parent: NodeId,
        residual: &Mat4D,
        material: Option<MaterialSlotId>,
    ) -> Result<(), ModelError> {
        bill_external(source, &mut self.ledger, self.control)?;
        let mut source = source.clone();
        let mat = mul(residual, &scene_space_matrix(source.space)?);
        let space = source.space;
        // Normalize the mesh's local winding for glTF. The basis conversion stays on
        // the wrapper node, so glTF's mirrored-node rule handles its reflection and
        // any additional reflections in the placement hierarchy.
        let reverse = (space.handedness == Some(Handedness::LeftHanded))
            ^ (space.front_face_winding == Some(FrontFaceWinding::Clockwise));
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
        for mesh in &mut source.meshes {
            for primitive in &mut mesh.primitives {
                self.control.check()?;
                if reverse {
                    reverse_external_winding(primitive, &mut self.ledger, self.control)?;
                }
                convert_external_primitive_uvs(space, primitive, self.control)?;
                if matches!(primitive.positions, Positions::F32(_)) {
                    primitive.positions =
                        Positions::F64(std::mem::take(&mut primitive.positions).into_f64_vec());
                }
            }
        }
        convert_external_material_uvs(space, &mut source.materials, self.control)?;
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
        if let Some(slot) = material {
            let material = MaterialId::new(slot.0);
            let needs_uv0 = !self.scene[material].bindings.is_empty();
            let needs_tangents = self.scene[material]
                .bindings_for(baozi_core::TextureRole::Normal)
                .next()
                .is_some();
            for id in map.meshes {
                for primitive in &mut self.scene[id].primitives {
                    if needs_uv0 && primitive.texcoords.is_empty() {
                        return Err(ModelError::new(
                            ModelErrorKind::InvalidRecipe,
                            "procedural material requires UV set 0 on each external primitive",
                        ));
                    }
                    primitive.material = Some(material);
                    primitive.material_variants.clear();
                    if needs_tangents {
                        super::tangents::generate(primitive, &mut self.ledger, self.control)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn bill_external(
    scene: &Scene,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    accounting::bill_scene_clone(scene, ledger, control)?;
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
