use std::collections::BTreeSet;

use baozi_model::recipe::{InstanceNode, NodeDef};
use baozi_model::{ModelLedger, Recipe};

use crate::revision::invalid_model;
use crate::{SessionError, SessionErrorKind};

/// External definitions in the order the compiler first evaluates them.
pub(super) fn placed_external_definitions<'a>(
    recipe: &'a Recipe,
    ledger: &mut ModelLedger,
    check: impl FnMut() -> Result<(), SessionError>,
) -> Result<Vec<&'a NodeDef>, SessionError> {
    placed_definitions(recipe, ledger, check, |_, def, _| {
        Ok(match def {
            NodeDef::ExternalPart { .. } | NodeDef::ExternalSolid { .. } => Some(def),
            _ => None,
        })
    })
}

/// Selects reachable definitions in the order their operations run, after their inputs.
pub(crate) fn placed_definitions<'a, T>(
    recipe: &'a Recipe,
    ledger: &mut ModelLedger,
    mut check: impl FnMut() -> Result<(), SessionError>,
    mut select: impl FnMut(&'a str, &'a NodeDef, &mut ModelLedger) -> Result<Option<T>, SessionError>,
) -> Result<Vec<T>, SessionError> {
    enum Visit<'a, T> {
        Placements(&'a [InstanceNode]),
        Definition(&'a str),
        Selected(T),
    }

    check()?;
    let mut pending = Vec::new();
    if !recipe.roots.is_empty() {
        push(&mut pending, Visit::Placements(&recipe.roots), ledger)?;
    }
    let mut seen = BTreeSet::new();
    let mut definitions = Vec::new();
    while let Some(visit) = pending.pop() {
        check()?;
        ledger.charge_work(1).map_err(invalid_model)?;
        let name = match visit {
            Visit::Placements(placements) => {
                let Some((placement, siblings)) = placements.split_first() else {
                    continue;
                };
                if !siblings.is_empty() {
                    push(&mut pending, Visit::Placements(siblings), ledger)?;
                }
                if !placement.children.is_empty() {
                    push(&mut pending, Visit::Placements(&placement.children), ledger)?;
                }
                if let Some(collision) = &placement.collision {
                    push(&mut pending, Visit::Definition(collision), ledger)?;
                }
                let Some(source) = placement.source.as_deref() else {
                    continue;
                };
                source
            }
            Visit::Definition(name) => name,
            Visit::Selected(selected) => {
                push(&mut definitions, selected, ledger)?;
                continue;
            }
        };
        if seen.contains(name) {
            continue;
        }
        let Some(def) = recipe.defs.get(name) else {
            continue;
        };
        // Estimate a borrowed key and its B-tree bookkeeping.
        ledger
            .charge_memory(size_of::<&str>() + 2 * size_of::<usize>())
            .map_err(invalid_model)?;
        seen.insert(name);
        if let Some(selected) = select(name, def, ledger)? {
            push(&mut pending, Visit::Selected(selected), ledger)?;
        }
        match def {
            NodeDef::Transform { source, .. }
            | NodeDef::Mirror { source, .. }
            | NodeDef::Shell { source, .. }
            | NodeDef::InsetFaces { source, .. }
            | NodeDef::ExtrudeFaces { source, .. }
            | NodeDef::FaceFeature { source, .. }
            | NodeDef::Deform { source, .. }
            | NodeDef::LatticeDeform { source, .. }
            | NodeDef::BevelEdges { source, .. }
            | NodeDef::Subdivide { source, .. }
            | NodeDef::PaintMaterial { source, .. }
            | NodeDef::TagFaces { source, .. }
            | NodeDef::AsOrigin { source, .. }
            | NodeDef::AutoUv { source, .. }
            | NodeDef::BakeSurfaceMaps { source, .. }
            | NodeDef::ProjectDecal { source, .. }
            | NodeDef::ArrayLinear { source, .. }
            | NodeDef::ArrayRadial { source, .. }
            | NodeDef::DefineSockets { source, .. }
            | NodeDef::ConditionExternal { source, .. }
            | NodeDef::FitBounds { source, .. }
            | NodeDef::CollisionProxy { source, .. } => {
                push(&mut pending, Visit::Definition(source), ledger)?;
            }
            NodeDef::TransferNormals { source, mode, .. } => {
                if let baozi_model::NormalTransferMode::FromSurface { proxy } = mode {
                    push(&mut pending, Visit::Definition(proxy), ledger)?;
                }
                push(&mut pending, Visit::Definition(source), ledger)?;
            }
            NodeDef::Boolean { left, right, .. }
            | NodeDef::Align {
                source: left,
                target: right,
                ..
            }
            | NodeDef::PlaceOnTop {
                target: left,
                child: right,
                ..
            }
            | NodeDef::AttachSocket {
                target: left,
                child: right,
                ..
            } => {
                push(&mut pending, Visit::Definition(right), ledger)?;
                push(&mut pending, Visit::Definition(left), ledger)?;
            }
            NodeDef::Group { children } => {
                push(&mut pending, Visit::Placements(children), ledger)?;
            }
            NodeDef::Box { .. }
            | NodeDef::ExternalPart { .. }
            | NodeDef::ExternalSolid { .. }
            | NodeDef::ChamferedBox { .. }
            | NodeDef::Cylinder { .. }
            | NodeDef::Cone { .. }
            | NodeDef::Sphere { .. }
            | NodeDef::Capsule { .. }
            | NodeDef::Torus { .. }
            | NodeDef::Sweep { .. }
            | NodeDef::Loft { .. }
            | NodeDef::SkeletonHull { .. }
            | NodeDef::Extrude { .. }
            | NodeDef::Revolve { .. } => {}
            _ => {
                return Err(SessionError::new(
                    SessionErrorKind::UnsupportedFeature,
                    format!("unsupported operation in definition {name:?}"),
                ));
            }
        }
    }
    Ok(definitions)
}

fn push<T>(rows: &mut Vec<T>, value: T, ledger: &mut ModelLedger) -> Result<(), SessionError> {
    if rows.len() == rows.capacity() {
        let additional = rows.capacity().max(1);
        ledger
            .charge_buffer(additional, size_of::<T>())
            .map_err(invalid_model)?;
        rows.try_reserve_exact(additional)
            .map_err(|error| SessionError::new(SessionErrorKind::BudgetExceeded, error))?;
    }
    rows.push(value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use baozi_model::ModelBudget;
    use serde_json::json;

    use super::*;

    #[test]
    fn placed_kitbash_nodes_retain_external_sources_in_first_visit_order() {
        let recipe = serde_json::from_value(json!({
            "schema_version": 1,
            "defs": {
                "part": {"op": "external_part", "logical_ref": "part.glb"},
                "cleanup": {"op": "condition_external", "source": "part", "steps": [{"step": "remove_degenerates"}]},
                "fitted": {"op": "fit_bounds", "source": "cleanup", "target_extent_m": 1.0},
                "proxy": {"op": "collision_proxy", "source": "fitted"},
                "detail": {"op": "external_solid", "logical_ref": "detail.glb"},
                "inset": {"op": "inset_faces", "source": "detail", "selector": "top", "distance": 0.01},
                "extruded": {"op": "extrude_faces", "source": "inset", "selector": "top", "distance": 0.01},
                "uv": {"op": "auto_uv", "source": "extruded"},
                "baked": {"op": "bake_surface_maps", "source": "uv"},
                "marked": {
                    "op": "project_decal", "source": "baked", "face_selector": "all",
                    "projection": {"kind":"planar", "origin":[0,0,0], "u_axis":[1,0,0], "v_axis":[0,1,0],
                        "width_m":1, "height_m":1, "max_depth_m":1, "front_facing_only":true},
                    "pattern": {"kind":"text", "text":"M10", "color":[1,1,1,1], "stroke_width":0.04}
                },
                "aligned": {"op": "align", "source": "proxy", "target": "marked", "y": {"source": "min", "target": "max"}},
                "unused": {"op": "external_part", "logical_ref": "unused.glb"}
            },
            "roots": [{"source": "aligned"}, {"source": "fitted"}]
        }))
        .unwrap();
        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let placed = placed_external_definitions(&recipe, &mut ledger, || Ok(())).unwrap();
        let logical_refs = placed
            .into_iter()
            .map(|def| match def {
                NodeDef::ExternalPart { logical_ref }
                | NodeDef::ExternalSolid { logical_ref, .. } => logical_ref.as_str(),
                other => panic!("unexpected external definition {other:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(logical_refs, ["part.glb", "detail.glb"]);
    }
}
