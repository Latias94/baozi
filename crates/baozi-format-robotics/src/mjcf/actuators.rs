use std::collections::HashMap;

use baozi_core::{JointActuator, JointActuatorMode, MetadataValue};
use baozi_import::ImportError;

use crate::{
    Build,
    build::reserve_map,
    invalid,
    numbers::{floats64, nonnegative, scalar64},
    push,
    xml::Element,
};

use super::{
    at,
    defaults::{Attributes, Defaults},
    location, metadata,
};

pub(super) fn read<'a>(
    model: &'a Element,
    defaults: &'a Defaults<'a>,
    build: &mut Build<'_, '_>,
) -> Result<(), ImportError> {
    let mut authored = model
        .named("actuator")
        .flat_map(|section| &section.children)
        .peekable();
    if authored.peek().is_none() {
        return Ok(());
    }
    let mut joints = HashMap::new();
    for (id, node) in build.scene.nodes_iter() {
        build.ctx.check_cancelled()?;
        if let Some(joint) = &node.joint {
            reserve_map(&mut joints, build.ctx)?;
            joints.insert(joint.name.as_str(), id);
        }
    }
    let mut controls = Vec::new();
    for element in authored {
        build.ctx.check_cancelled()?;
        let mode = match element.name.as_str() {
            "position" => JointActuatorMode::Position,
            "velocity" => JointActuatorMode::Velocity,
            "motor" => JointActuatorMode::Torque,
            _ => continue,
        };
        let attributes = defaults.attributes(element, None)?;
        let Some(name) = attributes.attr("joint") else {
            continue;
        };
        let Some(&id) = joints.get(name) else {
            build.ctx.recover(
                "mjcf.actuator_joint",
                format!("MJCF actuator targets an unsupported joint {name:?}"),
                Some(location(element)),
            )?;
            continue;
        };
        let mut actuator = JointActuator::new(mode);
        actuator.kp = attributes.parse("kp", gain)?;
        actuator.kd = attributes.parse("kv", gain)?;
        actuator.gear = attributes.parse("gear", gear)?;
        actuator.effort = range(attributes, "forcerange", "forcelimited")?;
        let velocity = if mode == JointActuatorMode::Velocity {
            range(attributes, "ctrlrange", "ctrllimited")?
                .map(|limit| limit / actuator.gear.unwrap_or(1.0).abs())
        } else {
            None
        };
        if !actuator.is_valid() || velocity.is_some_and(|v| !v.is_finite()) {
            return Err(at(element, "invalid MJCF joint actuator"));
        }
        push(&mut controls, (id, actuator, velocity, element), build.ctx)?;
    }
    for (id, actuator, velocity, element) in controls {
        let joint = build.scene[id]
            .joint
            .as_mut()
            .expect("resolved actuator joint");
        if joint.actuator.is_some() {
            build.ctx.recover(
                "mjcf.multiple_joint_actuators",
                "the scene can store one actuator per joint",
                Some(location(element)),
            )?;
            continue;
        }
        joint.actuator = Some(actuator);
        if let Some(velocity) = velocity {
            if let Some(limits) = &mut joint.limits {
                limits.velocity = Some(velocity);
            } else {
                let mut entries = baozi_core::MetadataMap::new();
                metadata(
                    &mut entries,
                    "mjcf.joint.velocity",
                    MetadataValue::Float(velocity),
                    build,
                )?;
                build.scene[id].metadata.extend(entries);
            }
        }
    }
    Ok(())
}

fn gain(text: &str) -> Result<f64, ImportError> {
    nonnegative(text).ok_or_else(|| invalid("MJCF actuator gain must be finite and nonnegative"))
}

fn gear(text: &str) -> Result<f64, ImportError> {
    let mut values = text.split_ascii_whitespace();
    let first = scalar64(
        values
            .next()
            .ok_or_else(|| invalid("empty MJCF actuator gear"))?,
    )?;
    for (index, value) in values.enumerate() {
        if index >= 5 || scalar64(value)? != 0.0 {
            return Err(invalid(
                "MJCF scalar joint gear requires one ratio and up to five zero components",
            ));
        }
    }
    Ok(first)
}

fn range(
    attributes: Attributes<'_>,
    range: &str,
    limited: &str,
) -> Result<Option<f64>, ImportError> {
    if attributes.attr(limited) == Some("false") {
        return Ok(None);
    }
    attributes.parse(range, |text| {
        let [min, max] = floats64(text)?;
        if min != -max || max < 0.0 {
            return Err(invalid(format_args!(
                "MJCF {range} must be a symmetric effort or speed interval"
            )));
        }
        Ok(max)
    })
}
