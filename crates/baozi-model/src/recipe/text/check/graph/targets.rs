use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use super::{Children, Graph, InstanceNode, PlacementPath, ShapeKind};
use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind, PLACEMENT_NAME_HINT};
use crate::recipe::text::charge_map_entry;
use crate::recipe::{KinematicJointKind, MotionDef, TrackValues};
use crate::rig::{SkeletonDef, invalid, order_skin_bindings};

#[derive(Default)]
struct Targets<'recipe> {
    visited: BTreeMap<(&'recipe str, bool, bool), Visits>,
    placements: BTreeSet<&'recipe str>,
    kinematic_joints: BTreeSet<&'recipe str>,
    named_skins: BTreeMap<&'recipe str, &'recipe SkeletonDef>,
    live_skins: BTreeSet<&'recipe str>,
    skin_dependencies: Vec<(Option<&'recipe str>, &'recipe str)>,
    has_external: bool,
    bare_joints: BTreeMap<&'recipe str, bool>,
    next_scope: usize,
}

struct Scope<'recipe> {
    id: usize,
    parent: Option<&'recipe InstanceNode>,
    folded: bool,
    siblings: BTreeSet<&'recipe str>,
    link: BTreeSet<&'recipe str>,
}

impl<'recipe> Scope<'recipe> {
    fn remember(
        &mut self,
        skeleton: &'recipe str,
        folded: bool,
        ledger: &mut ModelLedger,
    ) -> Result<bool, ModelError> {
        let rigs = if folded {
            &mut self.link
        } else {
            &mut self.siblings
        };
        if rigs.contains(skeleton) {
            return Ok(false);
        }
        charge_map_entry::<&str, ()>(ledger)?;
        rigs.insert(skeleton);
        Ok(true)
    }

    fn release(self, ledger: &mut ModelLedger) {
        ledger.release_memory(
            (self.siblings.len() + self.link.len()) * 12 * size_of::<(&str, (), usize)>(),
        );
    }
}

struct Visits {
    first_scope: usize,
    repeated: bool,
    multiple_scopes: bool,
}

impl<'recipe> Graph<'recipe, '_, '_> {
    pub(super) fn validate_targets(&mut self) -> Result<(), ModelError> {
        let mut targets = Targets::default();
        let mut scope = targets.scope(None);
        self.collect_placements(&self.recipe.roots, None, None, 1, &mut targets, &mut scope)?;
        scope.release(self.ledger);
        order_skin_bindings(
            &targets.skin_dependencies,
            |source| targets.placements.contains(source),
            self.ledger,
            self.control,
        )?;
        for track in &self.recipe.animations {
            self.step()?;
            if matches!(track.values, TrackValues::MorphWeight { .. }) {
                track.validate_morph()?;
                let placement = track
                    .target
                    .split_once('/')
                    .map_or(track.target.as_str(), |(placement, _)| placement);
                if track.target.ends_with('/') || !targets.placements.contains(placement) {
                    return Err(ModelError::new(
                        ModelErrorKind::UnknownReference,
                        format!(
                            "unknown morph placement or invalid mesh selector {:?}",
                            track.target
                        ),
                    )
                    .at_node(&track.target));
                }
            } else {
                targets.require(&track.target, self.ledger)?;
            }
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
        scope: &mut Scope<'recipe>,
    ) -> Result<(), ModelError> {
        for (index, instance) in placements.iter().enumerate() {
            self.step()?;
            self.ledger.check_depth(depth)?;
            let path = PlacementPath {
                instance,
                index,
                parent,
            };
            let name = instance.name.as_deref();
            let source = instance.source.as_deref();
            // Source members of a link are folded into the link unless lowering
            // emits a separate link, pivot, or skinned group node.
            let folded = scope.folded
                && !instance.needs_link()
                && source.is_some_and(|source| {
                    instance.skin.is_none() || self.shape(source).kind != ShapeKind::Assembly
                });
            let skeleton = if let Some(skeleton) = instance
                .skin
                .as_ref()
                .and_then(|skin| skin.skeleton.as_deref())
            {
                let shared = folded || (!instance.needs_link() && instance.attach.is_none());
                let new = !shared || scope.remember(skeleton, folded, self.ledger)?;
                Some((&self.recipe.skeletons[skeleton], new))
            } else {
                None
            };
            targets
                .placement(name, skeleton, self.ledger)
                .map_err(|error| path.attribute(group, error, self.ledger))?;
            if let Some(from) = instance
                .skin
                .as_ref()
                .and_then(|skin| skin.from_placement.as_deref())
            {
                self.ledger
                    .charge_buffer(1, size_of::<(Option<&str>, &str)>())?;
                targets.skin_dependencies.push((name, from));
                targets.live_skin(name, self.ledger)?;
            } else if !folded
                && !instance.needs_link()
                && source.is_some_and(|source| self.shape(source).kind == ShapeKind::External)
            {
                targets.live_skin(name, self.ledger)?;
            }
            if let Some(joint) = &instance.joint {
                validate_joint_bodies(instance, joint, scope.parent)
                    .map_err(|error| path.attribute(group, error, self.ledger))?;
                charge_map_entry::<&str, ()>(self.ledger)?;
                if !targets.kinematic_joints.insert(&joint.name) {
                    let error = ModelError::new(
                        ModelErrorKind::DuplicateName,
                        format!("duplicate kinematic joint {:?}", joint.name),
                    );
                    return Err(path.attribute(group, error, self.ledger));
                }
            }
            if folded {
                if let Some(source) = source {
                    self.collect_source(source, depth, targets, scope)?;
                }
                self.collect_placements(
                    &instance.children,
                    group,
                    Some(&path),
                    depth + 1,
                    targets,
                    scope,
                )?;
                continue;
            }
            let mut children = targets.scope(Some(instance));
            if let Some(source) = source {
                if children.folded
                    && let Some(skeleton) = instance
                        .skin
                        .as_ref()
                        .and_then(|skin| skin.skeleton.as_deref())
                {
                    children.remember(skeleton, true, self.ledger)?;
                }
                self.collect_source(source, depth, targets, &mut children)?;
            }
            // Authored children always use the sibling scope, including on a link.
            children.folded = false;
            self.collect_placements(
                &instance.children,
                group,
                Some(&path),
                depth + 1,
                targets,
                &mut children,
            )?;
            children.release(self.ledger);
        }
        Ok(())
    }

    fn collect_source(
        &mut self,
        source: &'recipe str,
        depth: usize,
        targets: &mut Targets<'recipe>,
        scope: &mut Scope<'recipe>,
    ) -> Result<(), ModelError> {
        self.step()?;
        self.ledger.check_depth(depth)?;
        let shape = self.shape(source);
        if shape.kind == ShapeKind::External && !scope.folded {
            targets.has_external = true;
        }
        let children = shape.children;
        if matches!(children, Children::None) {
            return Ok(());
        }
        // Two occurrences suffice for names and joints, but folded parts in the
        // same link can share a rig. Also visit a second distinct parent scope.
        let rigid_parent = scope
            .parent
            .is_some_and(|parent| parent.rigid_body.is_some());
        let key = (source, scope.folded, rigid_parent);
        match targets.visited.entry(key) {
            Entry::Vacant(entry) => {
                charge_map_entry::<(&str, bool, bool), Visits>(self.ledger)?;
                entry.insert(Visits {
                    first_scope: scope.id,
                    repeated: false,
                    multiple_scopes: false,
                });
            }
            Entry::Occupied(mut entry) => {
                let visits = entry.get_mut();
                if visits.multiple_scopes {
                    return Ok(());
                }
                if visits.first_scope != scope.id {
                    visits.multiple_scopes = true;
                } else if std::mem::replace(&mut visits.repeated, true) {
                    return Ok(());
                }
            }
        }
        match children {
            Children::None => Ok(()),
            Children::Group { owner, placements } => {
                self.collect_placements(placements, Some(owner), None, depth + 1, targets, scope)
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
                if !scope.folded && self.shape(target).kind == ShapeKind::External {
                    targets.live_skin(names[0], self.ledger)?;
                }
                self.collect_member_source(target, depth + 1, targets, scope)?;
                targets
                    .placement(names[1], None, self.ledger)
                    .map_err(|error| error.at_definition(owner))?;
                if !scope.folded && self.shape(child).kind == ShapeKind::External {
                    targets.live_skin(names[1], self.ledger)?;
                }
                let nested = usize::from(names != [None; 2]);
                self.collect_member_source(child, depth + 1 + nested, targets, scope)
            }
            Children::Array(source, count) => {
                for _ in 0..count.min(2) {
                    self.collect_member_source(source, depth + 1, targets, scope)?;
                }
                Ok(())
            }
        }
    }

    fn collect_member_source(
        &mut self,
        source: &'recipe str,
        depth: usize,
        targets: &mut Targets<'recipe>,
        scope: &mut Scope<'recipe>,
    ) -> Result<(), ModelError> {
        if scope.folded {
            return self.collect_source(source, depth, targets, scope);
        }
        let mut member = targets.scope(None);
        self.collect_source(source, depth, targets, &mut member)?;
        member.release(self.ledger);
        Ok(())
    }
}

impl<'recipe> Targets<'recipe> {
    fn live_skin(
        &mut self,
        name: Option<&'recipe str>,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        if let Some(name) = name {
            charge_map_entry::<&str, ()>(ledger)?;
            self.live_skins.insert(name);
        }
        Ok(())
    }

    fn scope(&mut self, parent: Option<&'recipe InstanceNode>) -> Scope<'recipe> {
        let id = self.next_scope;
        self.next_scope += 1;
        Scope {
            id,
            parent,
            folded: parent.is_some_and(InstanceNode::needs_link),
            siblings: BTreeSet::new(),
            link: BTreeSet::new(),
        }
    }

    fn placement(
        &mut self,
        name: Option<&'recipe str>,
        skeleton: Option<(&'recipe SkeletonDef, bool)>,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        if let Some(name) = name {
            if self.placements.contains(name) {
                return Err(ModelError::new(
                    ModelErrorKind::DuplicateName,
                    format!("duplicate placement {name:?}. {PLACEMENT_NAME_HINT}"),
                ));
            }
            charge_map_entry::<&str, ()>(ledger)?;
            self.placements.insert(name);
        }
        if let Some((skeleton, new_rig)) = skeleton {
            if let Some(name) = name {
                charge_map_entry::<&str, &SkeletonDef>(ledger)?;
                self.named_skins.insert(name, skeleton);
            }
            if !new_rig {
                return Ok(());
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
            if !joint.is_empty() && self.live_skins.contains(placement) {
                return Ok(());
            }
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
                None if placement || self.has_external => return Ok(()),
                None => {}
            }
        }
        Err(ModelError::new(
            ModelErrorKind::UnknownReference,
            format!("unknown animation placement or joint {name:?}"),
        ))
    }
}

fn validate_joint_bodies(
    instance: &InstanceNode,
    joint: &crate::recipe::JointAuthoringDef,
    parent: Option<&InstanceNode>,
) -> Result<(), ModelError> {
    if joint.kind != KinematicJointKind::Fixed {
        for (side, body) in [("parent", parent), ("child", Some(instance))] {
            if body.is_none_or(|body| body.rigid_body.is_none()) {
                let label = body
                    .and_then(|body| body.name.as_deref())
                    .unwrap_or("unnamed");
                return Err(invalid(format!(
                    "physics.joint_on_non_rigid_pivot: movable joint {:?} requires valid rigid_body on its {side} link {label:?}. Set rigid_body.virtual_inertia for a massless pivot",
                    joint.name,
                )));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_name(name: &str) -> Result<(), ModelError> {
    if name.is_empty() || name.contains('/') || name.starts_with('@') {
        return Err(invalid(
            "placement name must be nonempty, contain no slash, and not start with '@'",
        ));
    }
    Ok(())
}
