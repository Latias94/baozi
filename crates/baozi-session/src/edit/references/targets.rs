use std::collections::BTreeMap;

use baozi_model::recipe::{InstanceNode, MotionDef, NodeDef};
use baozi_model::{ModelBudget, ModelLedger, Recipe};

use crate::SessionError;
use crate::revision::invalid_model;

pub(super) fn validate(recipe: &Recipe, budget: &ModelBudget) -> Result<(), SessionError> {
    let names = recipe
        .animations
        .iter()
        .map(|track| track.target.as_str())
        .chain(recipe.motions.iter().filter_map(|motion| match motion {
            MotionDef::Spin { target, .. }
            | MotionDef::Oscillate { target, .. }
            | MotionDef::Orbit { target, .. } => Some(target.as_str()),
            _ => None,
        }));
    let mut targets = Targets {
        recipe,
        ledger: ModelLedger::new(budget),
        counts: names.map(|name| (name, 0)).collect(),
    };
    if targets.counts.is_empty() {
        return Ok(());
    }
    targets.placements(&recipe.roots, 1)?;
    for (name, count) in targets.counts {
        let problem = match count {
            0 => "unknown",
            1 => continue,
            _ => "ambiguous",
        };
        return Err(super::invalid(format!(
            "{problem} animation or motion target {name:?}"
        )));
    }
    Ok(())
}

struct Targets<'a> {
    recipe: &'a Recipe,
    ledger: ModelLedger,
    counts: BTreeMap<&'a str, u8>,
}

impl<'a> Targets<'a> {
    fn see(&mut self, name: &str) {
        if let Some(count) = self.counts.get_mut(name) {
            *count = (*count + 1).min(2);
        }
    }

    fn placements(&mut self, nodes: &'a [InstanceNode], depth: usize) -> Result<(), SessionError> {
        self.ledger
            .charge_instances(nodes.len())
            .map_err(invalid_model)?;
        for node in nodes {
            if let Some(name) = node.name.as_deref() {
                self.see(name);
            }
            if let Some(skeleton) = node.skin.as_ref().and_then(|skin| skin.skeleton.as_deref()) {
                let skeleton = &self.recipe.skeletons[skeleton];
                self.ledger
                    .charge_work(skeleton.joints.len())
                    .map_err(invalid_model)?;
                for joint in &skeleton.joints {
                    self.see(&joint.name);
                    if let Some(instance) = node.name.as_deref() {
                        self.see(&format!("{instance}/{}", joint.name));
                    }
                }
            }
            if let Some(source) = node.source.as_deref() {
                self.shape(source, depth)?;
            }
            self.placements(&node.children, depth + 1)?;
        }
        Ok(())
    }

    fn shape(&mut self, source: &'a str, depth: usize) -> Result<(), SessionError> {
        self.ledger.charge_work(1).map_err(invalid_model)?;
        self.ledger.check_depth(depth).map_err(invalid_model)?;
        let def = &self.recipe.defs[source];
        match def {
            NodeDef::Transform { source, .. }
            | NodeDef::Mirror { source, .. }
            | NodeDef::Align { source, .. }
            | NodeDef::AsOrigin { source, .. }
            | NodeDef::DefineSockets { source, .. }
            | NodeDef::ConditionExternal { source, .. }
            | NodeDef::FitBounds { source, .. } => self.shape(source, depth),
            NodeDef::Group { children } => self.placements(children, depth + 1),
            NodeDef::ArrayLinear { source, count, .. }
            | NodeDef::ArrayRadial { source, count, .. } => {
                self.ledger
                    .charge_instances(*count)
                    .map_err(invalid_model)?;
                for _ in 0..*count {
                    self.shape(source, depth + 1)?;
                }
                Ok(())
            }
            NodeDef::PlaceOnTop { target, child, .. }
            | NodeDef::AttachSocket { target, child, .. } => {
                let [target_name, child_name] = super::generated_names(def);
                self.ledger.charge_instances(2).map_err(invalid_model)?;
                for name in [target_name, child_name].into_iter().flatten() {
                    self.see(name);
                }
                self.shape(target, depth + 1)?;
                self.shape(
                    child,
                    depth
                        + if target_name.is_some() || child_name.is_some() {
                            2
                        } else {
                            1
                        },
                )
            }
            // A collision proxy drops the source's internal placements.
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
            | NodeDef::Shell { .. }
            | NodeDef::InsetFaces { .. }
            | NodeDef::ExtrudeFaces { .. }
            | NodeDef::FaceFeature { .. }
            | NodeDef::Deform { .. }
            | NodeDef::LatticeDeform { .. }
            | NodeDef::TransferNormals { .. }
            | NodeDef::BevelEdges { .. }
            | NodeDef::Subdivide { .. }
            | NodeDef::PaintMaterial { .. }
            | NodeDef::TagFaces { .. }
            | NodeDef::AutoUv { .. }
            | NodeDef::BakeSurfaceMaps { .. }
            | NodeDef::ProjectDecal { .. }
            | NodeDef::ExternalPart { .. }
            | NodeDef::ExternalSolid { .. } => Ok(()),
            _ => Err(super::invalid(format!(
                "cannot resolve animation targets for {source:?}"
            ))),
        }
    }
}
