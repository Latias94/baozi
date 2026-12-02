use std::collections::HashMap;

use baozi_core::{AuthoredTransform, NodeId};
use baozi_import::{ImportContext, ImportError};

use crate::{
    invalid,
    layer::{Value, paths},
    mesh::reserve_map_entry,
    xform,
};

use self::prototype::{Cycles, LOSS, mesh_leaves, prototype_paths, target};
use super::{Index, MeshScope, Projection, add_instance};

mod placements;
mod prototype;

pub(super) use prototype::supported_host;

impl Projection<'_> {
    pub(super) fn project_instancers<'layer>(
        &mut self,
        index: &Index<'layer, '_>,
        instancers: Vec<(usize, NodeId)>,
        scope: &mut MeshScope<'_, 'layer>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if instancers.is_empty() {
            return Ok(());
        }
        let budget = self.budget;
        let range = 0..scope.nodes.len();
        let mut cycles = Cycles::new(index, range.clone(), budget, ctx)?;
        let mut leaves_by_root = budget.array(range.len(), "OpenUSD point prototype cache")?;
        leaves_by_root.resize_with(range.len(), || None);
        let mut meshes_by_display = HashMap::new();
        'instancer: for (row, node) in instancers {
            ctx.check_cancelled()?;
            let paths = prototype_paths(index, row)?;
            if cycles.contains(index, row, budget, ctx)? {
                ctx.recover(
                    "usd.point_instancer_cycle",
                    format!("PointInstancer prototype cycle at {}", index.path(row)),
                    None,
                )?;
                continue;
            }
            let groups = placements::decode(index.nth(row), paths.len(), budget, ctx)?;
            let mut roots = budget.array(paths.len(), "OpenUSD point prototype roots")?;
            let (mut unique, _unique) = paths::lookup(paths.len(), ctx)?;
            let mut transform_count = 0usize;
            // Validate the whole batch before adding any of its geometry or attachments.
            for (slot, (path, group)) in paths.iter().zip(&groups).enumerate() {
                xform::checkpoint(slot, ctx)?;
                let Value::Path(path) = path else {
                    return Err(invalid("prototypes must target prim paths"));
                };
                let Some(root) = target(index, row, path, ctx)?.filter(|n| range.contains(n))
                else {
                    ctx.recover(
                        LOSS,
                        format!(
                            "{}: cannot resolve prototype <{path}> in its layer scope",
                            index.path(row)
                        ),
                        None,
                    )?;
                    continue 'instancer;
                };
                if unique.insert(root, ()).is_some() {
                    return Err(invalid(format_args!(
                        "{}: duplicate prototypes target <{path}>",
                        index.path(row)
                    )));
                }
                let entry = &mut leaves_by_root[root - range.start];
                let leaves = match &*entry {
                    Some(leaves) => leaves,
                    None => {
                        let Some(leaves) = mesh_leaves(index, root, range.start, budget, ctx)?
                        else {
                            continue 'instancer;
                        };
                        entry.insert(leaves)
                    }
                };
                transform_count = group
                    .len()
                    .checked_mul(leaves.len())
                    .and_then(|count| transform_count.checked_add(count))
                    .ok_or_else(|| invalid("point instance transform count overflows"))?;
                roots.push(root - range.start);
            }
            budget.check_array::<AuthoredTransform>(transform_count)?;
            if transform_count == 0 {
                continue;
            }
            let display = scope
                .display_ancestors
                .for_instancer(index, row, budget, ctx)?;
            let display_key = display.key();

            for (root, group) in roots.into_iter().zip(groups).filter(|(_, g)| !g.is_empty()) {
                for &(mesh_row, local) in leaves_by_root[root].iter().flatten() {
                    ctx.check_cancelled()?;
                    let key = (mesh_row, display_key);
                    let mesh = if let Some(&mesh) = meshes_by_display.get(&key) {
                        mesh
                    } else {
                        let ordinary = if display_key.is_none() {
                            scope.nodes[mesh_row - range.start].and_then(|node| {
                                self.scene[node]
                                    .mesh_instances
                                    .first()
                                    .map(|&id| self.scene[id].mesh)
                            })
                        } else {
                            None
                        };
                        let mesh = match ordinary {
                            Some(mesh) => mesh,
                            None => {
                                let mut geometry = self.mesh_geometry(
                                    index,
                                    mesh_row,
                                    false,
                                    &mut scope.display_ancestors,
                                    ctx,
                                )?;
                                display.apply(&mut geometry.mesh.primitives, budget, ctx)?;
                                self.store_mesh(
                                    index,
                                    mesh_row,
                                    scope.files,
                                    &mut scope.material_ancestors,
                                    geometry,
                                    ctx,
                                )?
                            }
                        };
                        reserve_map_entry(
                            &mut meshes_by_display,
                            budget,
                            "OpenUSD point prototype meshes",
                        )?;
                        meshes_by_display.insert(key, mesh);
                        mesh
                    };
                    let mut transforms =
                        budget.array(group.len(), "OpenUSD point instance transforms")?;
                    for (instance, &placement) in group.iter().enumerate() {
                        xform::checkpoint(instance, ctx)?;
                        transforms.push(placements::scene_transform(placement * local)?);
                    }
                    let id = add_instance(&mut self.scene, node, mesh, budget)?;
                    self.scene[id].instance_transforms = Some(transforms);
                }
            }
        }
        Ok(())
    }
}
