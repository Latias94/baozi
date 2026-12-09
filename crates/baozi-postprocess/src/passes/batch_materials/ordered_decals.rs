use baozi_core::{MeshInstanceId, Primitive, Scene};

use super::{
    ExtentLimit, MergeRules, PassContext, Placement, PlacementEdit, PlacementGroup, PlacementScope,
    PositionPrecision, PostProcessError, checkpoint, is_triangle_draw, same_metadata,
};
use crate::passes::{
    pack_decal_atlas::{is_packed_blend, supports_decal_role},
    vertex_map::filled,
};

pub(super) fn materials(
    scene: &Scene,
    context: &PassContext<'_>,
) -> Result<Vec<bool>, PostProcessError> {
    let mut packed = Vec::new();
    for (index, material) in scene.materials.iter().enumerate() {
        checkpoint(Some(context), index)?;
        if is_packed_blend(material) {
            if packed.is_empty() {
                packed = filled(scene.materials.len(), false)?;
            }
            packed[index] = true;
        }
    }
    Ok(packed)
}

pub(super) fn can_append(draw: &Primitive, materials: &[bool]) -> bool {
    draw.material
        .is_some_and(|id| materials.get(id.index()) == Some(&true))
        && draw.material_variants.is_empty()
        && draw.influences.is_none()
        && draw.morph_deltas.is_empty()
}

pub(super) fn stage_placements(
    scene: &Scene,
    rules: &MergeRules<'_>,
    materials: &[bool],
    position_precision: PositionPrecision,
    extent: Option<ExtentLimit<'_>>,
    edits: &mut Vec<PlacementEdit>,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if materials.is_empty() {
        return Ok(());
    }
    // Node attachment lists define order. Moving alpha draws across owners or over another
    // attachment can change compositing even if their atlas materials match.
    for (owner, node) in scene.nodes_iter() {
        context.check_cancelled()?;
        let mut group = PlacementGroup {
            scope: PlacementScope::Static(owner),
            position_precision,
            placements: Vec::new(),
            smoothing_groups: Default::default(),
        };
        for &id in &node.mesh_instances {
            context.check_cancelled()?;
            let eligible = eligible_placement(scene, id, materials);
            let same_group = eligible
                && group.placements.first().is_none_or(|first| {
                    let a = &scene[first.id];
                    let b = &scene[id];
                    a.collision_role == b.collision_role
                        && same_metadata(&a.metadata, &b.metadata)
                        && same_metadata(&scene[a.mesh].metadata, &scene[b.mesh].metadata)
                });
            if !same_group {
                if group.placements.len() > 1 {
                    group.stage(scene, rules, materials, extent, edits, context)?;
                }
                group.placements.clear();
            }
            if eligible {
                group.placements.try_reserve(1)?;
                group.placements.push(Placement { id, bake: None });
            }
        }
        if group.placements.len() > 1 {
            group.stage(scene, rules, materials, extent, edits, context)?;
        }
    }
    Ok(())
}

fn eligible_placement(scene: &Scene, id: MeshInstanceId, materials: &[bool]) -> bool {
    let instance = &scene[id];
    let mesh = &scene[instance.mesh];
    let [draw] = mesh.primitives.as_slice() else {
        return false;
    };
    supports_decal_role(instance.collision_role)
        && instance.skin.is_none()
        && instance.instance_transforms.is_none()
        && instance.morph_weights.is_none()
        && mesh.morph_targets.is_empty()
        && draw.smoothing_groups.is_none()
        && is_triangle_draw(draw)
        && can_append(draw, materials)
}
