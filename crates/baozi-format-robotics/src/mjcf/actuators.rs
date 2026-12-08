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
        actuator.gear = attributes.parse("gear", gear)?;
        let gear = actuator.gear.unwrap_or(1.0).abs();
        if gear == 0.0 {
            return Err(at(element, "invalid MJCF joint actuator"));
        }
        let mut kp = attributes.parse("kp", gain)?;
        let mut kd = attributes.parse("kv", gain)?;
        // MuJoCo's implicit servo gain is in transmission coordinates.
        if gear != 1.0 {
            match mode {
                JointActuatorMode::Position => kp = kp.or(Some(1.0)),
                JointActuatorMode::Velocity if kp.is_none() => kd = kd.or(Some(1.0)),
                _ => (),
            }
        }
        let joint_gain = |gain| gain * gear * gear;
        actuator.kp = kp.map(joint_gain);
        actuator.kd = kd.map(joint_gain);

        let mut force = range(attributes, "forcerange", "forcelimited")?;
        let control = match mode {
            JointActuatorMode::Velocity => range(attributes, "ctrlrange", "ctrllimited")?,
            // The core can represent a symmetric motor control range as an effort bound.
            // Continue to accept asymmetric motor controls without projecting them.
            JointActuatorMode::Torque => {
                range(attributes, "ctrlrange", "ctrllimited").ok().flatten()
            }
            _ => None,
        };
        if mode == JointActuatorMode::Torque
            && let Some(control) = control
        {
            force = Some(force.map_or(control, |force| force.min(control)));
        }
        actuator.effort = force.map(|force| force * gear);
        let velocity = if mode == JointActuatorMode::Velocity {
            control.map(|limit| limit / gear)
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
