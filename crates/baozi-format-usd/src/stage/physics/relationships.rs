use baozi_core::{NodeId, Scene};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    invalid,
    layer::{Prim, Value, push},
    stage::Index,
};

use super::{authored, has_schema, omit};

pub(in crate::stage) fn is_articulation_container(prim: &Prim<'_>) -> bool {
    has_schema(prim, "PhysicsArticulationRootAPI")
        && matches!(
            authored(prim, "baozi:articulationContainer"),
            Some(Value::Bool(true))
        )
}

pub(in crate::stage) fn kinematic_parent(
    index: &Index<'_, '_>,
    row: usize,
    nodes: &[Option<NodeId>],
    ctx: &ImportContext<'_>,
) -> Result<Option<NodeId>, ImportError> {
    let Some(targets) = authored(index.nth(row), "baozi:kinematicParent") else {
        return Ok(None);
    };
    let [target] = relationship_targets(targets) else {
        return Err(invalid("baozi:kinematicParent requires one target"));
    };
    resolve(index, row, target, nodes, ctx)?
        .map(Some)
        .ok_or_else(|| invalid("baozi:kinematicParent must resolve to a previously projected node"))
}

pub(in crate::stage) fn collision_filters(
    index: &Index<'_, '_>,
    nodes: &[Option<NodeId>],
    scene: &mut Scene,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    for (row, &node) in nodes.iter().enumerate() {
        ctx.check_cancelled()?;
        let prim = index.nth(row);
        if !has_schema(prim, "PhysicsFilteredPairsAPI") {
            continue;
        }
        if let Some(a) = node
            && let Some(targets) = authored(prim, "physics:filteredPairs")
        {
            for target in relationship_targets(targets) {
                ctx.check_cancelled()?;
                let b = resolve(index, row, target, nodes, ctx)?;
                if let Some(b) = b.filter(|&b| a != b) {
                    push(
                        &mut scene.collision_filter_pairs,
                        [a.min(b), a.max(b)],
                        budget,
                    )?;
                } else {
                    omit(
                        scene,
                        ctx,
                        index.path(row),
                        "collision filter must resolve to a distinct node",
                    )?;
                }
            }
        }
    }
    scene.collision_filter_pairs.sort_unstable();
    scene.collision_filter_pairs.dedup();
    Ok(())
}

pub(super) fn relationship_targets<'a, 'data>(targets: &'a Value<'data>) -> &'a [Value<'data>] {
    match targets {
        Value::Array(targets) => targets,
        target => std::slice::from_ref(target),
    }
}

fn resolve(
    index: &Index<'_, '_>,
    row: usize,
    target: &Value<'_>,
    nodes: &[Option<NodeId>],
    ctx: &ImportContext<'_>,
) -> Result<Option<NodeId>, ImportError> {
    let Value::Path(path) = target else {
        return Ok(None);
    };
    Ok(index
        .resolve_path(row, path, ctx)?
        .and_then(|row| nodes[row]))
}
