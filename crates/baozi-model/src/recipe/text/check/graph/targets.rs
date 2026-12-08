use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use super::{Children, Graph, InstanceNode, PlacementPath};
use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::MotionDef;
use crate::recipe::text::charge_map_entry;
use crate::rig::{SkeletonDef, invalid};

#[derive(Default)]
struct Targets<'recipe> {
    visited: BTreeMap<&'recipe str, bool>,
    placements: BTreeSet<&'recipe str>,
    kinematic_joints: BTreeSet<&'recipe str>,
    named_skins: BTreeMap<&'recipe str, &'recipe SkeletonDef>,
    bare_joints: BTreeMap<&'recipe str, bool>,
}

impl<'recipe> Graph<'recipe, '_, '_> {
    pub(super) fn validate_targets(&mut self) -> Result<(), ModelError> {
        let mut targets = Targets::default();
        self.collect_placements(&self.recipe.roots, None, None, 1, &mut targets)?;
        for track in &self.recipe.animations {
            self.step()?;
            targets.require(&track.target, self.ledger)?;
        }
        for motion in &self.recipe.motions {
            self.step()?;
            let (MotionDef::Spin { target, .. }
            | MotionDef::Oscillate { target, .. }
            | MotionDef::Orbit { target, .. }) = motion;
            targets.require(target, self.ledger)?;
        }
        Ok(())
    }

    fn collect_placements(
        &mut self,
        placements: &'recipe [InstanceNode],
        group: Option<&str>,
        parent: Option<&PlacementPath<'_, 'recipe>>,
        depth: usize,
        targets: &mut Targets<'recipe>,
    ) -> Result<(), ModelError> {
        for (index, instance) in placements.iter().enumerate() {
            self.step()?;
            let path = PlacementPath {
                instance,
                index,
                parent,
            };
            let name = instance.name.as_deref();
            let skeleton = instance
                .skin
                .as_ref()
                .map(|skin| &self.recipe.skeletons[&skin.skeleton]);
            targets
                .placement(name, skeleton, self.ledger)
                .map_err(|error| path.attribute(group, error, self.ledger))?;
            if let Some(joint) = &instance.joint {
                charge_map_entry::<&str, ()>(self.ledger)?;
                if !targets.kinematic_joints.insert(&joint.name) {
                    let error = ModelError::new(
                        ModelErrorKind::DuplicateName,
                        format!("duplicate kinematic joint {:?}", joint.name),
                    );
                    return Err(path.attribute(group, error, self.ledger));
                }
            }
            if let Some(source) = instance.source.as_deref() {
                self.collect_source(source, depth, targets)?;
            }
            self.collect_placements(&instance.children, group, Some(&path), depth + 1, targets)?;
        }
        Ok(())
    }

    fn collect_source(
        &mut self,
        source: &'recipe str,
        depth: usize,
        targets: &mut Targets<'recipe>,
    ) -> Result<(), ModelError> {
        self.step()?;
        self.ledger.check_depth(depth)?;
        let children = self.shape(source).children;
        if matches!(children, Children::None) {
            return Ok(());
        }
        // Target resolution only distinguishes zero, one and multiple occurrences.
        // A third visit cannot change the result, even in a shared definition DAG.
        match targets.visited.entry(source) {
            Entry::Vacant(entry) => {
                charge_map_entry::<&str, bool>(self.ledger)?;
                entry.insert(false);
            }
            Entry::Occupied(mut entry) => {
                if *entry.get() {
                    return Ok(());
                }
                entry.insert(true);
            }
        }
        match children {
            Children::None => Ok(()),
            Children::Group { owner, placements } => {
                self.collect_placements(placements, Some(owner), None, depth + 1, targets)
            }
            Children::Pair {
                owner,
                target,
                child,
                names,
            } => {
                targets
                    .placement(names[0], None, self.ledger)
                    .map_err(|error| error.at_definition(owner))?;
                self.collect_source(target, depth + 1, targets)?;
                targets
                    .placement(names[1], None, self.ledger)
                    .map_err(|error| error.at_definition(owner))?;
                let nested = usize::from(names != [None; 2]);
                self.collect_source(child, depth + 1 + nested, targets)
            }
            Children::Array(source, count) => {
                for _ in 0..count.min(2) {
                    self.collect_source(source, depth + 1, targets)?;
                }
                Ok(())
            }
        }
    }
}

impl<'recipe> Targets<'recipe> {
    fn placement(
        &mut self,
        name: Option<&'recipe str>,
        skeleton: Option<&'recipe SkeletonDef>,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        if let Some(name) = name {
            if self.placements.contains(name) {
                return Err(ModelError::new(
                    ModelErrorKind::DuplicateName,
                    format!("duplicate placement {name:?}"),
                ));
            }
            charge_map_entry::<&str, ()>(ledger)?;
            self.placements.insert(name);
        }
        if let Some(skeleton) = skeleton {
            if let Some(name) = name {
                charge_map_entry::<&str, &SkeletonDef>(ledger)?;
                self.named_skins.insert(name, skeleton);
            }
            ledger.charge_work(skeleton.joints.len())?;
            for joint in &skeleton.joints {
                match self.bare_joints.entry(&joint.name) {
                    Entry::Vacant(entry) => {
                        charge_map_entry::<&str, bool>(ledger)?;
                        entry.insert(false);
                    }
                    Entry::Occupied(mut entry) => {
                        entry.insert(true);
                    }
                }
            }
        }
        Ok(())
    }

    fn require(&self, name: &str, ledger: &mut ModelLedger) -> Result<(), ModelError> {
        if let Some((placement, joint)) = name.split_once('/') {
            if let Some(skeleton) = self.named_skins.get(placement) {
                ledger.charge_work(skeleton.joints.len())?;
                if skeleton.joints.iter().any(|entry| entry.name == joint) {
                    return Ok(());
                }
            }
        } else {
            let placement = self.placements.contains(name);
            match self.bare_joints.get(name) {
                Some(true) => {
                    return Err(invalid(format!(
                        "ambiguous joint target {name:?}; use <instance_name>/<joint_name>"
                    ))
                    .at_node(name));
                }
                Some(false) if placement => {
                    return Err(invalid(format!(
                        "ambiguous animation target {name:?}; use <instance_name>/<joint_name>"
                    )));
                }
                Some(false) => return Ok(()),
                None if placement => return Ok(()),
                None => {}
            }
        }
        Err(ModelError::new(
            ModelErrorKind::UnknownReference,
            format!("unknown animation placement or joint {name:?}"),
        ))
    }
}

pub(super) fn validate_name(name: &str) -> Result<(), ModelError> {
    if name.is_empty() || name.contains('/') || name.starts_with('@') {
        return Err(invalid(
            "placement name must be nonempty, contain no slash, and not start with '@'",
        ));
    }
    Ok(())
}
