#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::collections::{HashMap, HashSet};
use std::mem::size_of;

use baozi_core::{MetadataValue, Node, NodeId};
use baozi_import::util::alloc::{try_reserve_map, try_reserve_set};
use baozi_import::{DecodeBudget, ImportError, ImportLimits};

use super::{Origin, child, metadata, required};
use crate::{
    Build, copy_text, invalid,
    numbers::{floats, scalar},
    push,
    xml::Element,
};

struct Link<'a> {
    element: &'a Element,
    name: &'a str,
    joint: Option<Joint<'a>>,
    children: Vec<usize>,
}

struct Joint<'a> {
    element: &'a Element,
    name: &'a str,
    kind: &'a str,
    parent: usize,
}

pub(super) struct LinkNode<'a> {
    pub(super) element: &'a Element,
    pub(super) node: NodeId,
}

pub(super) fn add_links<'a>(
    robot: &'a Element,
    build: &mut Build<'_, '_>,
) -> Result<Vec<LinkNode<'a>>, ImportError> {
    let links = read_links(robot, build)?;
    let order = tree_order(&links, build)?;
    let mut placements: Vec<LinkNode<'_>> = build.budget.array(links.len(), "URDF link nodes")?;
    for entry in order {
        build.ctx.check_cancelled()?;
        let link = &links[entry.index];
        let mut node = Node::new();
        node.name = Some(copy_text(link.name, build.ctx)?);
        if let Some(joint) = &link.joint {
            read_joint(&mut node, joint, links[joint.parent].name, link.name, build)?;
        }
        if let Some(inertial) = link.element.child("inertial") {
            read_inertial(&mut node, inertial, &build.budget)?;
        }
        let parent = entry.parent.map(|parent| placements[parent].node);
        let node = build.node(parent, node)?;
        placements.push(LinkNode {
            element: link.element,
            node,
        });
    }
    Ok(placements)
}

fn read_links<'a>(robot: &'a Element, build: &Build<'_, '_>) -> Result<Vec<Link<'a>>, ImportError> {
    let mut link_count = 0;
    let mut joint_count = 0;
    for element in &robot.children {
        build.ctx.check_cancelled()?;
        match element.name.as_str() {
            "link" => link_count += 1,
            "joint" => joint_count += 1,
            _ => {}
        }
    }
    ImportLimits::check_count("nodes", link_count, build.ctx.limits().max_nodes)?;
    if link_count == 0 {
        return Err(invalid("URDF requires at least one link"));
    }
    if joint_count >= link_count {
        return Err(invalid("URDF has too many joints for a kinematic tree"));
    }
    let mut links = build.budget.array(link_count, "URDF links")?;
    let mut names = HashMap::new();
    let mut joints = HashSet::new();
    // Account for hash table slack and control bytes along with the borrowed entries.
    build.budget.charge_arrays(&[
        (link_count, 2 * (size_of::<(&str, usize)>() + 1)),
        (joint_count, 2 * (size_of::<&str>() + 1)),
    ])?;
    try_reserve_map(&mut names, link_count, "URDF link names")?;
    try_reserve_set(&mut joints, joint_count, "URDF joint names")?;
    for element in &robot.children {
        build.ctx.check_cancelled()?;
        if element.name != "link" {
            continue;
        }
        let name = required(element, "name")?;
        if names.insert(name, links.len()).is_some() {
            return Err(invalid(format_args!("duplicate URDF link {name:?}")));
        }
        links.push(Link {
            element,
            name,
            joint: None,
            children: Vec::new(),
        });
    }
    for element in &robot.children {
        build.ctx.check_cancelled()?;
        if element.name != "joint" {
            continue;
        }
        let name = required(element, "name")?;
        if !joints.insert(name) {
            return Err(invalid(format_args!("duplicate URDF joint {name:?}")));
        }
        let endpoint = |role| {
            let link = required(child(element, role)?, "link")?;
            names.get(link).copied().ok_or_else(|| {
                invalid(format_args!(
                    "URDF joint {name:?} refers to unknown {role} link {link:?}"
                ))
            })
        };
        let parent = endpoint("parent")?;
        let child = endpoint("child")?;
        if parent == child || links[child].joint.is_some() {
            return Err(invalid(format_args!(
                "URDF joint {name:?} gives link {:?} an invalid parent",
                links[child].name
            )));
        }
        let kind = required(element, "type")?;
        if !matches!(
            kind,
            "fixed" | "revolute" | "continuous" | "prismatic" | "floating" | "planar"
        ) {
            return Err(invalid(format_args!(
                "unsupported URDF joint type {kind:?}"
            )));
        }
        links[child].joint = Some(Joint {
            element,
            name,
            kind,
            parent,
        });
        push(&mut links[parent].children, child, build.ctx)?;
    }
    Ok(links)
}

#[derive(Clone, Copy)]
struct Entry {
    index: usize,
    parent: Option<usize>,
    depth: usize,
}

fn tree_order(links: &[Link<'_>], build: &Build<'_, '_>) -> Result<Vec<Entry>, ImportError> {
    let mut root = None;
    for (index, link) in links.iter().enumerate() {
        build.ctx.check_cancelled()?;
        if link.joint.is_none() && root.replace(index).is_some() {
            return Err(invalid("URDF kinematic tree has more than one root link"));
        }
    }
    let root = root.ok_or_else(|| invalid("URDF kinematic tree has no root link"))?;
    let mut order = build
        .budget
        .array(links.len(), "URDF kinematic traversal")?;
    order.push(Entry {
        index: root,
        parent: None,
        depth: 1,
    });
    let mut cursor = 0;
    while let Some(&entry) = order.get(cursor) {
        build.ctx.check_cancelled()?;
        ImportLimits::check_count("node depth", entry.depth, build.ctx.limits().max_depth)?;
        for &index in &links[entry.index].children {
            build.ctx.check_cancelled()?;
            order.push(Entry {
                index,
                parent: Some(cursor),
                depth: entry.depth.saturating_add(1),
            });
        }
        cursor += 1;
    }
    // With at most one incoming joint per link, a cycle cannot be reachable from a root.
    if order.len() != links.len() {
        return Err(invalid("URDF kinematic tree contains a disconnected cycle"));
    }
    Ok(order)
}

fn read_joint(
    node: &mut Node,
    joint: &Joint<'_>,
    parent: &str,
    child: &str,
    build: &Build<'_, '_>,
) -> Result<(), ImportError> {
    let origin = Origin::read(joint.element)?;
    node.transform = origin.transform()?;
    let budget = &build.budget;
    for (key, value) in [
        ("urdf.joint.name", joint.name),
        ("urdf.joint.type", joint.kind),
        ("urdf.joint.parent", parent),
        ("urdf.joint.child", child),
    ] {
        metadata(
            node,
            key,
            MetadataValue::String(copy_text(value, build.ctx)?),
            budget,
        )?;
    }
    metadata(
        node,
        "urdf.joint.origin.xyz",
        MetadataValue::Vec3(origin.xyz),
        budget,
    )?;
    metadata(
        node,
        "urdf.joint.origin.rpy",
        MetadataValue::Vec3(origin.rpy),
        budget,
    )?;

    let moves_on_axis = matches!(
        joint.kind,
        "revolute" | "continuous" | "prismatic" | "planar"
    );
    let axis = joint
        .element
        .child("axis")
        .map(|axis| floats(required(axis, "xyz")?))
        .transpose()?;
    if let Some(axis) = axis.or(moves_on_axis.then_some([1.0, 0.0, 0.0])) {
        if moves_on_axis && axis == [0.0; 3] {
            return Err(invalid(format_args!(
                "URDF joint {:?} has a zero axis",
                joint.name
            )));
        }
        metadata(node, "urdf.joint.axis", MetadataValue::Vec3(axis), budget)?;
    }
    if let Some(limit) = joint.element.child("limit") {
        for (attribute, key) in [
            ("lower", "urdf.joint.limit.lower"),
            ("upper", "urdf.joint.limit.upper"),
            ("effort", "urdf.joint.limit.effort"),
            ("velocity", "urdf.joint.limit.velocity"),
        ] {
            if let Some(value) = limit.attr(attribute) {
                metadata(
                    node,
                    key,
                    MetadataValue::Float(scalar(value)?.into()),
                    budget,
                )?;
            }
        }
    }
    Ok(())
}

fn read_inertial(
    node: &mut Node,
    element: &Element,
    budget: &DecodeBudget,
) -> Result<(), ImportError> {
    let origin = Origin::read(element)?;
    let mass = scalar(required(child(element, "mass")?, "value")?)?;
    if mass < 0.0 {
        return Err(invalid("URDF inertial mass must be non-negative"));
    }
    let inertia = child(element, "inertia")?;
    metadata(
        node,
        "urdf.link.inertial.mass",
        MetadataValue::Float(mass.into()),
        budget,
    )?;
    metadata(
        node,
        "urdf.link.inertial.origin.xyz",
        MetadataValue::Vec3(origin.xyz),
        budget,
    )?;
    metadata(
        node,
        "urdf.link.inertial.origin.rpy",
        MetadataValue::Vec3(origin.rpy),
        budget,
    )?;
    for (attribute, key) in [
        ("ixx", "urdf.link.inertial.inertia.ixx"),
        ("ixy", "urdf.link.inertial.inertia.ixy"),
        ("ixz", "urdf.link.inertial.inertia.ixz"),
        ("iyy", "urdf.link.inertial.inertia.iyy"),
        ("iyz", "urdf.link.inertial.inertia.iyz"),
        ("izz", "urdf.link.inertial.inertia.izz"),
    ] {
        let value = scalar(required(inertia, attribute)?)?;
        metadata(node, key, MetadataValue::Float(value.into()), budget)?;
    }
    Ok(())
}
