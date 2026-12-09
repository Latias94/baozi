use std::collections::BTreeMap;

use baozi_model::recipe::{InstanceNode, NodeDef};
use baozi_model::socket::SocketRef;
use baozi_model::{ModelBudget, ModelLedger, Recipe};

use crate::SessionError;
use crate::revision::invalid_model;

pub(super) fn validate<'a>(
    recipe: &'a Recipe,
    refs: Vec<(&'a str, &'a SocketRef)>,
    budget: &ModelBudget,
) -> Result<(), SessionError> {
    let mut lookup = SocketLookup {
        recipe,
        ledger: ModelLedger::new(budget),
        memo: BTreeMap::new(),
    };
    for (definition, reference) in refs {
        if let SocketRef::Named(socket) = reference {
            let count = lookup.count(definition, socket, true, 1)?;
            let problem = match count {
                0 => "missing",
                1 => continue,
                _ => "ambiguous",
            };
            return Err(super::invalid(format!(
                "{problem} socket {socket:?} on definition {definition:?}"
            )));
        }
    }
    Ok(())
}

struct SocketLookup<'a> {
    recipe: &'a Recipe,
    ledger: ModelLedger,
    memo: BTreeMap<(&'a str, &'a str, bool), u8>,
}

impl<'a> SocketLookup<'a> {
    fn count(
        &mut self,
        definition: &'a str,
        name: &'a str,
        local: bool,
        depth: usize,
    ) -> Result<u8, SessionError> {
        self.ledger.charge_work(1).map_err(invalid_model)?;
        self.ledger.check_depth(depth).map_err(invalid_model)?;
        if let Some(&count) = self.memo.get(&(definition, name, local)) {
            return Ok(count);
        }
        let count = match &self.recipe.defs[definition] {
            NodeDef::DefineSockets { source, sockets } => {
                if local && sockets.iter().any(|socket| socket.name == name) {
                    1
                } else {
                    self.count(source, name, false, depth + 1)?
                }
            }
            NodeDef::Transform { source, .. }
            | NodeDef::Mirror { source, .. }
            | NodeDef::Align { source, .. }
            | NodeDef::ConditionExternal { source, .. }
            | NodeDef::FitBounds { source, .. } => self.count(source, name, local, depth + 1)?,
            NodeDef::Shell { source, .. }
            | NodeDef::InsetFaces { source, .. }
            | NodeDef::ExtrudeFaces { source, .. }
            | NodeDef::FaceFeature { source, .. }
            | NodeDef::Deform { source, .. }
            | NodeDef::LatticeDeform { source, .. }
            | NodeDef::TransferNormals { source, .. }
            | NodeDef::BevelEdges { source, .. }
            | NodeDef::Subdivide { source, .. }
            | NodeDef::PaintMaterial { source, .. }
            | NodeDef::AutoUv { source, .. }
            | NodeDef::BakeSurfaceMaps { source, .. }
            | NodeDef::ProjectDecal { source, .. }
            | NodeDef::AsOrigin { source, .. }
            | NodeDef::TagFaces { source, .. } => {
                if local {
                    self.count(source, name, true, depth + 1)?
                } else {
                    0
                }
            }
            NodeDef::ArrayLinear { source, count, .. }
            | NodeDef::ArrayRadial { source, count, .. } => {
                if *count == 0 {
                    0
                } else {
                    self.count(source, name, true, depth + 1)? * (*count).min(2) as u8
                }
            }
            NodeDef::Group { children } => self.placements(children, name, depth + 1)?,
            NodeDef::PlaceOnTop { target, child, .. }
            | NodeDef::AttachSocket { target, child, .. } => {
                self.count(target, name, true, depth + 1)?
                    + self.count(child, name, true, depth + 1)?
            }
            // A collision proxy is a fresh mesh with no sockets from its source.
            NodeDef::CollisionProxy { .. }
            | NodeDef::Boolean { .. }
            | NodeDef::Box { .. }
            | NodeDef::ChamferedBox { .. }
            | NodeDef::Cylinder { .. }
            | NodeDef::Cone { .. }
            | NodeDef::Sphere { .. }
            | NodeDef::Capsule { .. }
            | NodeDef::Torus { .. }
            | NodeDef::Extrude { .. }
            | NodeDef::Revolve { .. }
            | NodeDef::Sweep { .. }
            | NodeDef::Loft { .. }
            | NodeDef::SkeletonHull { .. }
            | NodeDef::ExternalPart { .. }
            | NodeDef::ExternalSolid { .. } => 0,
            _ => {
                return Err(super::invalid(format!(
                    "cannot resolve sockets for {definition:?}"
                )));
            }
        }
        .min(2);
        self.ledger
            .charge_buffer(1, size_of::<((&str, &str, bool), u8)>())
            .map_err(invalid_model)?;
        self.memo.insert((definition, name, local), count);
        Ok(count)
    }

    fn placements(
        &mut self,
        nodes: &'a [InstanceNode],
        name: &'a str,
        depth: usize,
    ) -> Result<u8, SessionError> {
        let mut count = 0;
        for node in nodes {
            if let Some(source) = node.source.as_deref() {
                count += self.count(source, name, true, depth)?;
            }
            count += self.placements(&node.children, name, depth + 1)?;
            if count >= 2 {
                return Ok(2);
            }
        }
        Ok(count)
    }
}
