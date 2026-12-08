#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::collections::{HashMap, HashSet};
use std::mem::size_of;

use baozi_core::{
    JointLimits, JointMimic, KinematicJoint, KinematicJointKind, MetadataMap, MetadataValue, Node,
    NodeId,
};
use baozi_import::util::alloc::{try_reserve_map, try_reserve_set};
use baozi_import::{DecodeBudget, ImportError, ImportLimits, SourceLocation};

use super::{Origin, child, metadata, required};
use crate::{
    Build, copy_text, invalid,
    numbers::{floats, floats64, nonnegative, scalar, scalar64},
    physics::{rigid_body, static_body, unit_axis},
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
    for entry in &order {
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
        if node
            .joint
            .as_ref()
            .is_some_and(|joint| joint.kind != KinematicJointKind::Fixed)
            && let Some(index) = entry.parent
            && order[index].fixed_to_base
            && build.scene[placements[index].node].rigid_body.is_none()
        {
            build.scene[placements[index].node].rigid_body = Some(static_body());
        }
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
    fixed_to_base: bool,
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
        fixed_to_base: true,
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
                fixed_to_base: entry.fixed_to_base
                    && links[index]
                        .joint
                        .as_ref()
                        .is_some_and(|joint| joint.kind == "fixed"),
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
    build: &mut Build<'_, '_>,
) -> Result<(), ImportError> {
    let origin = Origin::read(joint.element)?;
    node.set_transform_f64(origin.transform()?);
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
        MetadataValue::Vec3(origin.xyz.map(|value| value as f32)),
        budget,
    )?;
    metadata(
        node,
        "urdf.joint.origin.rpy",
        MetadataValue::Vec3(origin.rpy.map(|value| value as f32)),
        budget,
    )?;

    let moves_on_axis = matches!(
        joint.kind,
        "revolute" | "continuous" | "prismatic" | "planar"
    );
    let authored_axis = joint
        .element
        .child("axis")
        .map(|axis| required(axis, "xyz"))
        .transpose()?;
    let axis = authored_axis.map(floats).transpose()?;
    if let Some(axis) = axis.or(moves_on_axis.then_some([1.0, 0.0, 0.0])) {
        if moves_on_axis && axis == [0.0; 3] {
            return Err(invalid(format_args!(
                "URDF joint {:?} has a zero axis",
                joint.name
            )));
        }
        metadata(node, "urdf.joint.axis", MetadataValue::Vec3(axis), budget)?;
    }
    let limit = joint.element.child("limit");
    if let Some(limit) = limit {
        for (attribute, key) in [
            ("lower", "urdf.joint.limit.lower"),
            ("upper", "urdf.joint.limit.upper"),
            ("effort", "urdf.joint.limit.effort"),
            ("velocity", "urdf.joint.limit.velocity"),
        ] {
            if let Some(value) = limit.attr(attribute) {
                metadata(node, key, MetadataValue::Float(scalar64(value)?), budget)?;
            }
        }
    }
    if let Some(mimic) = joint.element.child("mimic") {
        let mut properties = MetadataMap::new();
        for (key, value) in &mimic.attributes {
            budget.charge_arrays(&[(1, size_of::<(String, MetadataValue)>())])?;
            let value = match key.as_str() {
                "multiplier" | "offset" => MetadataValue::Float(scalar64(value)?),
                _ => MetadataValue::String(copy_text(value, build.ctx)?),
            };
            properties.insert(copy_text(key, build.ctx)?, value);
        }
        metadata(
            node,
            "urdf.joint.mimic",
            MetadataValue::Map(properties),
            budget,
        )?;
    }
    let kind = match joint.kind {
        "fixed" => KinematicJointKind::Fixed,
        "revolute" => KinematicJointKind::Revolute,
        "continuous" => KinematicJointKind::Continuous,
        "prismatic" => KinematicJointKind::Prismatic,
        _ => {
            if let Some(mimic) = joint.element.child("mimic") {
                build.ctx.recover(
                    "urdf.mimic_joint",
                    format!(
                        "joint {:?} on link {child:?} has unsupported motion for mimic",
                        joint.name
                    ),
                    Some(SourceLocation::new((*mimic.source).clone())),
                )?;
            }
            return Ok(());
        }
    };
    let default_axis = if kind == KinematicJointKind::Fixed {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let axis = authored_axis
        .map(floats64)
        .transpose()?
        .and_then(unit_axis)
        .unwrap_or(default_axis);
    let mut typed = KinematicJoint::new(copy_text(joint.name, build.ctx)?, kind, axis);
    if let Some(mimic) = joint.element.child("mimic") {
        typed.mimic = Some(JointMimic {
            joint: copy_text(required(mimic, "joint")?, build.ctx)?,
            multiplier: mimic
                .attr("multiplier")
                .map(scalar64)
                .transpose()?
                .unwrap_or(1.0),
            offset: mimic
                .attr("offset")
                .map(scalar64)
                .transpose()?
                .unwrap_or(0.0),
        });
    }
    if matches!(
        kind,
        KinematicJointKind::Revolute | KinematicJointKind::Prismatic
    ) {
        typed.limits = limit
            .map(|element| joint_limits(element, joint.name))
            .transpose()?;
    }
    if let Some(dynamics) = joint.element.child("dynamics") {
        typed.damping = dynamics.attr("damping").and_then(nonnegative);
        typed.friction = dynamics.attr("friction").and_then(nonnegative);
    }
    node.joint = Some(typed);
    Ok(())
}

fn joint_limits(element: &Element, name: &str) -> Result<JointLimits, ImportError> {
    let lower = element
        .attr("lower")
        .map(scalar64)
        .transpose()?
        .unwrap_or(0.0);
    let upper = element
        .attr("upper")
        .map(scalar64)
        .transpose()?
        .unwrap_or(0.0);
    if lower > upper {
        return Err(invalid(format_args!(
            "URDF joint {name:?} has a lower limit {lower} above its upper limit {upper}"
        )));
    }
    let mut limits = JointLimits::new(lower, upper);
    limits.effort = element.attr("effort").and_then(nonnegative);
    limits.velocity = element.attr("velocity").and_then(nonnegative);
    Ok(limits)
}

fn read_inertial(
    node: &mut Node,
    element: &Element,
    budget: &DecodeBudget,
) -> Result<(), ImportError> {
    let origin = Origin::read(element)?;
    let mass_value = required(child(element, "mass")?, "value")?;
    let mass = scalar(mass_value)?;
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
        MetadataValue::Vec3(origin.xyz.map(|value| value as f32)),
        budget,
    )?;
    metadata(
        node,
        "urdf.link.inertial.origin.rpy",
        MetadataValue::Vec3(origin.rpy.map(|value| value as f32)),
        budget,
    )?;
    let mut tensor = [0.0; 6];
    for (index, (attribute, key)) in [
        ("ixx", "urdf.link.inertial.inertia.ixx"),
        ("iyy", "urdf.link.inertial.inertia.iyy"),
        ("izz", "urdf.link.inertial.inertia.izz"),
        ("ixy", "urdf.link.inertial.inertia.ixy"),
        ("ixz", "urdf.link.inertial.inertia.ixz"),
        ("iyz", "urdf.link.inertial.inertia.iyz"),
    ]
    .into_iter()
    .enumerate()
    {
        let value = required(inertia, attribute)?;
        metadata(
            node,
            key,
            MetadataValue::Float(scalar(value)?.into()),
            budget,
        )?;
        tensor[index] = scalar64(value)?;
    }
    node.rigid_body = rigid_body(
        scalar64(mass_value)?,
        origin.xyz,
        tensor,
        rpy_columns(origin.rpy),
    );
    Ok(())
}

fn rpy_columns([roll, pitch, yaw]: [f64; 3]) -> [[f64; 3]; 3] {
    // URDF roll, pitch, yaw are fixed-axis rotations, composed as Rz * Ry * Rx.
    let (sr, cr) = roll.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let (sy, cy) = yaw.sin_cos();
    [
        [cy * cp, sy * cp, -sp],
        [cy * sp * sr - sy * cr, sy * sp * sr + cy * cr, cp * sr],
        [cy * sp * cr + sy * sr, sy * sp * cr - cy * sr, cp * cr],
    ]
}
