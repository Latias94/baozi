use std::collections::BTreeSet;

use baozi_model::Recipe;
use baozi_model::recipe::{InstanceNode, NodeDef};

/// External definitions in the order the compiler first evaluates them.
pub(crate) fn placed_external_definitions(recipe: &Recipe) -> Vec<&NodeDef> {
    enum Visit<'a> {
        Placement(&'a InstanceNode),
        Definition(&'a str),
    }

    let mut pending = recipe
        .roots
        .iter()
        .rev()
        .map(Visit::Placement)
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    let mut external = Vec::new();
    while let Some(visit) = pending.pop() {
        let name = match visit {
            Visit::Placement(placement) => {
                pending.extend(placement.children.iter().rev().map(Visit::Placement));
                placement.source.as_str()
            }
            Visit::Definition(name) => name,
        };
        if !seen.insert(name) {
            continue;
        }
        let Some(def) = recipe.defs.get(name) else {
            continue;
        };
        match def {
            NodeDef::ExternalPart { .. } | NodeDef::ExternalSolid { .. } => external.push(def),
            NodeDef::Transform { source, .. }
            | NodeDef::Mirror { source, .. }
            | NodeDef::Shell { source, .. }
            | NodeDef::Deform { source, .. }
            | NodeDef::BevelEdges { source, .. }
            | NodeDef::Subdivide { source, .. }
            | NodeDef::PaintMaterial { source, .. }
            | NodeDef::TagFaces { source, .. }
            | NodeDef::ArrayLinear { source, .. }
            | NodeDef::ArrayRadial { source, .. }
            | NodeDef::DefineSockets { source, .. } => pending.push(Visit::Definition(source)),
            NodeDef::Boolean { left, right, .. }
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
    external
}
