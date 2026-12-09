use std::collections::BTreeMap;

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, is_finite, length, mul_scalar, sub};

use super::{SkeletonHullNode, invalid};

#[derive(Clone, Copy)]
pub(super) struct Bone {
    pub(super) parent: usize,
    pub(super) tangent: Vec3D,
    pub(super) length: f64,
}

/// A bone is indexed by its child. Both endpoints are indexed in parent-to-child order.
#[derive(Clone, Copy)]
pub(super) struct Port {
    pub(super) bone: usize,
    pub(super) end: usize,
}

impl Port {
    pub(super) fn neighbor(self, tree: &Tree<'_>) -> usize {
        if self.end == 0 {
            self.bone
        } else {
            tree.bone(self.bone).parent
        }
    }

    pub(super) fn direction(self, tree: &Tree<'_>) -> Vec3D {
        let tangent = tree.bone(self.bone).tangent;
        if self.end == 0 {
            tangent
        } else {
            mul_scalar(tangent, -1.0)
        }
    }
}

pub(super) struct Joint<'a> {
    pub(super) node: &'a SkeletonHullNode,
    pub(super) incoming: Option<Bone>,
    pub(super) children: Vec<usize>,
}

impl Joint<'_> {
    pub(super) fn valence(&self) -> usize {
        self.children.len() + usize::from(self.incoming.is_some())
    }
}

pub(super) struct Tree<'a> {
    pub(super) joints: Vec<Joint<'a>>,
    pub(super) order: Vec<usize>,
}

impl<'a> Tree<'a> {
    pub(super) fn new(
        nodes: &'a [SkeletonHullNode],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        let count = nodes.len();
        if count < 2 {
            return Err(invalid("requires at least two nodes"));
        }
        ledger.charge_nodes(count)?;
        // Joint rows, child lists, ordered ID lookup, traversal and reachability.
        ledger.charge_buffer(count, size_of::<Joint<'_>>() + 160)?;
        let sort_factor = count.ilog2() as usize + 1;
        ledger.charge_work(product(count, 16 + 4 * sort_factor)?)?;
        let mut ids = BTreeMap::new();
        for (index, node) in nodes.iter().enumerate() {
            control.check()?;
            let id = node.id.as_str();
            let name_bytes = id
                .len()
                .checked_add(node.parent.as_ref().map_or(0, String::len))
                .ok_or_else(overflow)?;
            ledger.charge_work(product(name_bytes, 4 * sort_factor)?)?;
            validate_node(node)?;
            if ids.insert(id, index).is_some() {
                return Err(invalid(format!("duplicate node ID {id:?}")));
            }
        }

        // Stable node IDs also determine sibling, ring and hull insertion order.
        let mut joints = Vec::with_capacity(count);
        for (index, authored) in ids.values_mut().enumerate() {
            control.check()?;
            joints.push(Joint {
                node: &nodes[*authored],
                incoming: None,
                children: Vec::new(),
            });
            *authored = index;
        }
        let mut root = None;
        for index in 0..count {
            control.check()?;
            let node = joints[index].node;
            let Some(parent_id) = node.parent.as_deref() else {
                if let Some(previous) = root.replace(index) {
                    return Err(invalid(format!(
                        "requires one root, found {:?} and {:?}",
                        joints[previous].node.id, node.id
                    )));
                }
                continue;
            };
            let &parent = ids.get(parent_id).ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::UnknownReference,
                    format!(
                        "skeleton_hull node {:?} has missing parent {parent_id:?}",
                        node.id
                    ),
                )
            })?;
            let delta = sub(node.position, joints[parent].node.position);
            let distance = length(delta);
            if !distance.is_finite() || distance <= 1e-6 {
                return Err(invalid(format!(
                    "bone {parent_id:?} -> {:?} must have a finite length greater than 1e-6 m",
                    node.id
                )));
            }
            joints[index].incoming = Some(Bone {
                parent,
                tangent: delta.map(|value| value / distance),
                length: distance,
            });
            joints[parent].children.push(index);
        }

        let mut order = Vec::with_capacity(count);
        if let Some(root) = root {
            order.push(root);
        }
        let mut reached = vec![false; count];
        let mut index = 0;
        while let Some(&joint) = order.get(index) {
            control.check()?;
            reached[joint] = true;
            order.extend(&joints[joint].children);
            index += 1;
        }
        if let Some(mut joint) = reached.iter().position(|&visited| !visited) {
            // Each unreachable node has a parent. Walking n links enters its cycle.
            for _ in 0..count {
                control.check()?;
                joint = joints[joint]
                    .incoming
                    .expect("unreachable node has a parent")
                    .parent;
            }
            let parent = joints[joint].incoming.expect("cycle has a parent").parent;
            return Err(ModelError::new(
                ModelErrorKind::CycleDetected,
                format!(
                    "skeleton_hull requires one connected tree; node {:?} and parent {:?} belong to a cycle",
                    joints[joint].node.id, joints[parent].node.id
                ),
            ));
        }
        Ok(Self { joints, order })
    }

    pub(super) fn id(&self, joint: usize) -> &str {
        &self.joints[joint].node.id
    }

    pub(super) fn bone(&self, child: usize) -> Bone {
        self.joints[child].incoming.expect("non-root bone")
    }

    pub(super) fn ports(&self, index: usize) -> impl Iterator<Item = Port> + '_ {
        let joint = &self.joints[index];
        joint
            .incoming
            .map(|_| Port {
                bone: index,
                end: 1,
            })
            .into_iter()
            .chain(joint.children.iter().map(|&bone| Port { bone, end: 0 }))
    }
}

fn validate_node(node: &SkeletonHullNode) -> Result<(), ModelError> {
    let id = &node.id;
    if id.is_empty() {
        return Err(invalid("node IDs must be nonempty"));
    }
    if !is_finite(node.position) || !node.roll_deg.is_finite() {
        return Err(invalid(format!(
            "node {id:?} needs finite position and roll"
        )));
    }
    if !node.radius.into_iter().all(|r| r.is_finite() && r > 0.0) {
        return Err(invalid(format!("node {id:?} needs positive finite radii")));
    }
    if node.parent.as_deref() == Some(id.as_str()) {
        return Err(ModelError::new(
            ModelErrorKind::CycleDetected,
            format!("skeleton_hull node {id:?} is its own parent"),
        ));
    }
    Ok(())
}
