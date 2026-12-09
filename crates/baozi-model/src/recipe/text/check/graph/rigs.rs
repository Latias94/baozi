use std::collections::{BTreeMap, BTreeSet};

use super::{Children, Graph, InstanceNode, NodeDef, unknown};
use crate::error::ModelError;
use crate::recipe::text::{charge_map_entry, push};
use crate::rig::{
    JointDef, SkinBindDef, SkinDependencies, WeightStrategy, invalid, order_placement_skins,
};

impl<'recipe> Graph<'recipe, '_, '_> {
    pub(super) fn validate_skin(&mut self, skin: &SkinBindDef) -> Result<(), ModelError> {
        let Some(name) = &skin.skeleton else {
            return Ok(());
        };
        let skeleton = self
            .recipe
            .skeletons
            .get(name)
            .ok_or_else(|| unknown("skeleton", name))?;
        let joints = &skeleton.joints;
        match &skin.weights {
            WeightStrategy::Rigid { joint } => self.require_weight_joint(joints, joint),
            WeightStrategy::AxisGradient { stops, .. } => {
                for stop in stops {
                    self.require_weight_joint(joints, &stop.joint)?;
                }
                Ok(())
            }
            WeightStrategy::ByFaceTag {
                rules,
                fallback_joint,
            } => {
                self.require_weight_joint(joints, fallback_joint)?;
                for joint in rules.values() {
                    self.require_weight_joint(joints, joint)?;
                }
                Ok(())
            }
            WeightStrategy::BoneProximity { allowed_bones, .. }
            | WeightStrategy::BoneHeat { allowed_bones, .. } => {
                for name in allowed_bones {
                    self.require_weight_joint(joints, name)?;
                }
                Ok(())
            }
            WeightStrategy::Transfer { .. } => Ok(()),
        }
    }

    fn require_weight_joint(&mut self, joints: &[JointDef], name: &str) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.charge_work(joints.len())?;
        if joints.iter().any(|joint| joint.name == name) {
            Ok(())
        } else {
            Err(invalid(format!("weight references unknown joint {name:?}")))
        }
    }

    pub(super) fn validate_transfer_dependencies(&mut self) -> Result<(), ModelError> {
        let recipe = self.recipe;
        let mut found = self.has_transfer(&recipe.roots)?;
        for definition in recipe.defs.values() {
            if found {
                break;
            }
            self.step()?;
            if let NodeDef::Group { children } = definition {
                found = self.has_transfer(children)?;
            }
        }
        if !found {
            return Ok(());
        }
        let bytes = self.ledger.usage().memory_bytes;
        let mut graph = TransferGraph::default();
        self.transfer_placements(&recipe.roots, None, &mut graph, 1)?;
        let aliases = graph
            .names
            .iter()
            .filter_map(|(&name, &owner)| owner.map(|index| (name, index)));
        order_placement_skins(
            &graph.bindings,
            aliases,
            |name| graph.names.contains_key(name),
            self.ledger,
            self.control,
        )?;
        drop(graph);
        self.ledger
            .release_memory(self.ledger.usage().memory_bytes - bytes);
        Ok(())
    }

    fn has_transfer(&mut self, instances: &[InstanceNode]) -> Result<bool, ModelError> {
        for instance in instances {
            self.step()?;
            if instance
                .skin
                .as_ref()
                .is_some_and(|skin| matches!(skin.weights, WeightStrategy::Transfer { .. }))
                || self.has_transfer(&instance.children)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn transfer_placements(
        &mut self,
        instances: &'recipe [InstanceNode],
        inherited: Option<usize>,
        graph: &mut TransferGraph<'recipe>,
        depth: usize,
    ) -> Result<(), ModelError> {
        for instance in instances {
            self.step()?;
            self.ledger.check_depth(depth)?;
            let name = instance.name.as_deref();
            let owner = if let Some(skin) = &instance.skin {
                let owner = graph.bindings.len();
                push(&mut graph.bindings, skin.dependencies(name), self.ledger)?;
                Some(owner)
            } else if instance.needs_link() {
                None
            } else {
                inherited
            };
            graph.remember(name, owner, self.ledger)?;
            if let Some(source) = instance.source.as_deref() {
                self.transfer_members(source, owner, graph, depth)?;
            }
            self.transfer_placements(&instance.children, owner, graph, depth + 1)?;
        }
        Ok(())
    }

    fn transfer_members(
        &mut self,
        source: &'recipe str,
        owner: Option<usize>,
        graph: &mut TransferGraph<'recipe>,
        depth: usize,
    ) -> Result<(), ModelError> {
        self.step()?;
        self.ledger.check_depth(depth)?;
        let children = self.shape(source).children;
        let key = (source, owner);
        if matches!(children, Children::None) || graph.visited.contains(&key) {
            return Ok(());
        }
        charge_map_entry::<(&str, Option<usize>), ()>(self.ledger)?;
        graph.visited.insert(key);
        match children {
            Children::None => Ok(()),
            Children::Group { placements, .. } => {
                self.transfer_placements(placements, owner, graph, depth + 1)
            }
            Children::Pair {
                target,
                child,
                names,
                ..
            } => {
                for (source, name) in [target, child].into_iter().zip(names) {
                    graph.remember(name, owner, self.ledger)?;
                    self.transfer_members(source, owner, graph, depth + 1)?;
                }
                Ok(())
            }
            Children::Array(source, count) if count != 0 => {
                self.transfer_members(source, owner, graph, depth + 1)
            }
            Children::Array(..) => Ok(()),
        }
    }
}

#[derive(Default)]
struct TransferGraph<'a> {
    bindings: Vec<SkinDependencies<'a>>,
    names: BTreeMap<&'a str, Option<usize>>,
    visited: BTreeSet<(&'a str, Option<usize>)>,
}

impl<'a> TransferGraph<'a> {
    fn remember(
        &mut self,
        name: Option<&'a str>,
        owner: Option<usize>,
        ledger: &mut crate::ModelLedger,
    ) -> Result<(), ModelError> {
        if let Some(name) = name
            && let std::collections::btree_map::Entry::Vacant(entry) = self.names.entry(name)
        {
            charge_map_entry::<&str, Option<usize>>(ledger)?;
            entry.insert(owner);
        }
        Ok(())
    }
}
