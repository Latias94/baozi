use std::collections::BTreeMap;

use baozi_core::{KinematicJointKind, NodeId, Scene};
use baozi_export::{ExportContext, ExportError};

use crate::layer::{Layer, Value};

pub(crate) fn roots(scene: &Scene, ctx: &ExportContext<'_>) -> Result<Vec<bool>, ExportError> {
    let mut grouped = vec![false; scene.nodes.len()];
    let mut pending: Vec<_> = scene.roots.iter().map(|&id| (id, None::<NodeId>)).collect();
    while let Some((id, first_body)) = pending.pop() {
        ctx.check_cancelled()?;
        let node = &scene[id];
        let has_body = node.rigid_body.is_some_and(|body| body.is_valid());
        // Intervening Xforms are folded into the joint frame. The resolved
        // endpoints must both carry rigid body schemas for movable joints.
        if let Some(joint) = &node.joint
            && joint.kind != KinematicJointKind::Fixed
            && (first_body.is_none() || !has_body)
        {
            let side = if has_body { "parent" } else { "child" };
            return Err(ExportError::unsupported(
                "physics.joint_on_non_rigid_pivot",
                format!(
                    "OpenUSD movable joint {:?} requires a valid rigid body on its {side} link. Set virtual_inertia for a massless pivot",
                    joint.name
                ),
            ));
        }
        if let Some(root) = first_body
            && has_body
            && node.joint.is_some()
        {
            grouped[root.index()] = true;
        }
        let first_body = first_body.or(has_body.then_some(id));
        pending.extend(node.children.iter().map(|&child| (child, first_body)));
    }
    Ok(grouped)
}

#[derive(Clone, Copy)]
pub(crate) struct Articulation {
    pub(crate) prim: usize,
    pub(crate) relative_to: Option<NodeId>,
}

impl Articulation {
    pub(crate) fn add(scene: &Scene, layer: &mut Layer, id: NodeId, parent: usize) -> Self {
        let prim = layer.add_prim(Some(parent), format!("Articulation{}", id.index()), "Xform");
        let xform = &mut layer.prims[prim];
        xform.apply_schema("PhysicsArticulationRootAPI");
        xform.custom_attribute("baozi:articulationContainer", "bool", Value::Bool(true));
        Self {
            prim,
            relative_to: scene[id].parent,
        }
    }
}

pub(crate) fn filtered_pairs(
    layer: &mut Layer,
    scene: &Scene,
    nodes: &[usize],
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    let mut targets = BTreeMap::<_, Vec<_>>::new();
    for &[a, b] in &scene.collision_filter_pairs {
        ctx.check_cancelled()?;
        for (owner, target) in [(a, b), (b, a)] {
            targets.entry(owner).or_default().push(target);
        }
    }
    for (owner, mut node_ids) in targets {
        ctx.check_cancelled()?;
        node_ids.sort_unstable();
        node_ids.dedup();
        let paths = node_ids
            .into_iter()
            .map(|id| layer.path(nodes[id.index()]))
            .collect();
        let prim = &mut layer.prims[nodes[owner.index()]];
        prim.apply_schema("PhysicsFilteredPairsAPI");
        prim.relationship("physics:filteredPairs", paths);
    }
    Ok(())
}
