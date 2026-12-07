use std::collections::BTreeSet;

use baozi_model::Recipe;
use baozi_model::recipe::{InstanceNode, NodeDef};

/// External definitions in the order the compiler first evaluates them.
pub(crate) fn placed_external_definitions(recipe: &Recipe) -> Vec<&NodeDef> {
    placed_definitions(recipe, |_, def| match def {
        NodeDef::ExternalPart { .. } | NodeDef::ExternalSolid { .. } => Some(def),
        _ => None,
    })
}

/// Selects reachable definitions in the order their operations run, after their inputs.
pub(crate) fn placed_definitions<'a, T>(
    recipe: &'a Recipe,
    select: impl Fn(&'a str, &'a NodeDef) -> Option<T>,
) -> Vec<T> {
    enum Visit<'a, T> {
        Placement(&'a InstanceNode),
        Definition(&'a str),
        Selected(T),
    }

    let mut pending = recipe
        .roots
        .iter()
        .rev()
        .map(Visit::Placement)
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    let mut definitions = Vec::new();
    while let Some(visit) = pending.pop() {
        let name = match visit {
            Visit::Placement(placement) => {
                pending.extend(placement.children.iter().rev().map(Visit::Placement));
                placement.source.as_str()
            }
            Visit::Definition(name) => name,
            Visit::Selected(selected) => {
                definitions.push(selected);
                continue;
            }
        };
        if !seen.insert(name) {
            continue;
        }
        let Some(def) = recipe.defs.get(name) else {
            continue;
        };
        if let Some(selected) = select(name, def) {
            pending.push(Visit::Selected(selected));
        }
        match def {
            NodeDef::Transform { source, .. }
            | NodeDef::Mirror { source, .. }
            | NodeDef::Shell { source, .. }
            | NodeDef::InsetFaces { source, .. }
            | NodeDef::ExtrudeFaces { source, .. }
            | NodeDef::Deform { source, .. }
            | NodeDef::BevelEdges { source, .. }
            | NodeDef::Subdivide { source, .. }
            | NodeDef::PaintMaterial { source, .. }
            | NodeDef::TagFaces { source, .. }
            | NodeDef::AutoUv { source, .. }
            | NodeDef::BakeSurfaceMaps { source, .. }
            | NodeDef::ProjectDecal { source, .. }
            | NodeDef::ArrayLinear { source, .. }
            | NodeDef::ArrayRadial { source, .. }
            | NodeDef::DefineSockets { source, .. }
            | NodeDef::ConditionExternal { source, .. }
            | NodeDef::FitBounds { source, .. }
            | NodeDef::CollisionProxy { source, .. } => pending.push(Visit::Definition(source)),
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
                pending.push(Visit::Definition(right));
                pending.push(Visit::Definition(left));
            }
            NodeDef::Group { children } => {
                pending.extend(children.iter().rev().map(Visit::Placement));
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
            | NodeDef::Extrude { .. }
            | NodeDef::Revolve { .. } => {}
        }
    }
    definitions
}

#[cfg(test)]
mod tests {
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
        let placed = placed_external_definitions(&recipe);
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
