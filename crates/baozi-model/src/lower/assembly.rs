use baozi_core::{MaterialId, MetadataValue, Node, NodeId, Positions, Scene};

use super::{SceneLowerer, core_matrix, scene_error};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::external::scene_space_matrix;
use crate::material::MaterialSlotId;
use crate::math::{Mat4D, mul};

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
        source.space = self.scene.space;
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
                if matches!(primitive.positions, Positions::F32(_)) {
                    primitive.positions =
                        Positions::F64(std::mem::take(&mut primitive.positions).into_f64_vec());
                }
            }
        }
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
            for id in map.meshes {
                for primitive in &mut self.scene[id].primitives {
                    primitive.material = Some(MaterialId::new(slot.0));
                    primitive.material_variants.clear();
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
    ledger.charge_instances(scene.nodes.len().checked_add(1).ok_or_else(overflow)?)?;
    ledger.charge_buffer(scene.nodes.len(), size_of::<Node>())?;
    for mesh in &scene.meshes {
        control.check()?;
        for primitive in &mesh.primitives {
            ledger.charge_geometry(primitive.positions.len(), primitive.face_count())?;
            ledger.charge_buffer(primitive.positions.len(), 96)?;
            ledger.charge_buffer(primitive.corner_count(), 96)?;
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
