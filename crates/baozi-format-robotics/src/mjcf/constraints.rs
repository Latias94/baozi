use std::collections::HashMap;

use baozi_core::{JointMimic, NodeId};
use baozi_import::ImportError;

use crate::{Build, build::reserve_map, copy_text, numbers::floats64, push, xml::Element};

use super::{at, document::boolean, location};

pub(super) fn read(
    model: &Element,
    bodies: Option<&HashMap<&str, Option<NodeId>>>,
    build: &mut Build<'_, '_>,
) -> Result<(), ImportError> {
    if let Some(bodies) = bodies {
        for element in model
            .named("contact")
            .flat_map(|contact| contact.named("exclude"))
        {
            build.ctx.check_cancelled()?;
            let body = |attr| {
                element
                    .attr(attr)
                    .and_then(|name| bodies.get(name).copied().flatten())
            };
            let (Some(a), Some(b)) = (body("body1"), body("body2")) else {
                return Err(at(
                    element,
                    "MJCF exclude requires two unambiguous body names",
                ));
            };
            if a == b {
                return Err(at(element, "MJCF exclude requires two distinct bodies"));
            }
            push(
                &mut build.scene.collision_filter_pairs,
                [a.min(b), a.max(b)],
                build.ctx,
            )?;
        }
        build.scene.collision_filter_pairs.sort_unstable();
        build.scene.collision_filter_pairs.dedup();
    }
    if model
        .named("equality")
        .any(|equality| equality.child("joint").is_some())
    {
        read_couplings(model, build)?;
    }
    Ok(())
}

fn read_couplings(model: &Element, build: &mut Build<'_, '_>) -> Result<(), ImportError> {
    let mut joints = HashMap::new();
    for (id, node) in build.scene.nodes_iter() {
        build.ctx.check_cancelled()?;
        if let Some(joint) = &node.joint {
            reserve_map(&mut joints, build.ctx)?;
            joints.insert(joint.name.as_str(), (id, joint.qpos0.unwrap_or(0.0)));
        }
    }
    let mut couplings = Vec::new();
    for element in model
        .named("equality")
        .flat_map(|equality| equality.named("joint"))
    {
        build.ctx.check_cancelled()?;
        if !element
            .attr("active")
            .map(boolean)
            .transpose()?
            .unwrap_or(true)
        {
            continue;
        }
        let [offset, multiplier, quadratic, cubic, quartic] = element
            .attr("polycoef")
            .map(floats64)
            .transpose()?
            .unwrap_or([0.0, 1.0, 0.0, 0.0, 0.0]);
        let follower = element
            .attr("joint1")
            .and_then(|name| joints.get(name))
            .copied();
        let leader = element
            .attr("joint2")
            .and_then(|name| joints.get(name).map(|&(_, qpos0)| (name, qpos0)));
        let (Some((follower, follower_qpos0)), Some((leader, leader_qpos0)), [0.0, 0.0, 0.0]) =
            (follower, leader, [quadratic, cubic, quartic])
        else {
            build.ctx.recover(
                "mjcf.joint_equality",
                "MJCF joint equality requires two supported joints and a linear polycoef",
                Some(location(element)),
            )?;
            continue;
        };
        // MuJoCo's polynomial is in displacements from the joints' references.
        let offset = offset - multiplier.mul_add(leader_qpos0, -follower_qpos0);
        if !offset.is_finite() {
            return Err(at(
                element,
                "MJCF joint equality offset exceeds the finite range",
            ));
        }
        let mimic = JointMimic {
            joint: copy_text(leader, build.ctx)?,
            multiplier,
            offset,
        };
        push(&mut couplings, (follower, mimic, element), build.ctx)?;
    }
    for (follower, mimic, element) in couplings {
        let joint = build.scene[follower]
            .joint
            .as_mut()
            .expect("resolved follower joint");
        if joint.mimic.is_some() {
            return Err(at(
                element,
                "multiple MJCF joint equalities drive the same joint",
            ));
        }
        joint.mimic = Some(mimic);
    }
    Ok(())
}
