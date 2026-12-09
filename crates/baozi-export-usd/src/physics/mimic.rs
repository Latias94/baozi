use baozi_core::{JointMimic, KinematicJoint, KinematicJointKind};
use baozi_export::{ExportContext, ExportError};
use glam::DVec3;

use super::{Layer, Value, float, joint_axis};
use crate::UsdPhysicsDialect;

#[derive(Clone, Copy)]
pub(super) struct WrittenJoint<'a> {
    pub(super) joint: &'a KinematicJoint,
    pub(super) prim: usize,
}

pub(super) fn write(
    layer: &mut Layer,
    follower: WrittenJoint<'_>,
    leader: WrittenJoint<'_>,
    mimic: &JointMimic,
    units: f64,
    dialect: UsdPhysicsDialect,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let joint = follower.joint;
    let offset = mimic.displacement_offset(leader.joint, joint);
    if !offset.is_finite() {
        return Err(ExportError::invalid_data(format!(
            "OpenUSD mimic offset for joint {:?} exceeds the finite range",
            joint.name
        )));
    }
    let prim = &mut layer.prims[follower.prim];
    prim.custom_attribute(
        "baozi:mimicJoint",
        "string",
        Value::String(mimic.joint.clone()),
    );
    prim.custom_attribute(
        "baozi:mimicMultiplier",
        "double",
        Value::Double(mimic.multiplier),
    );
    prim.custom_attribute("baozi:mimicOffset", "double", Value::Double(offset));
    // Older readers use a zero reference and the displacement offset.
    if offset != mimic.offset {
        prim.custom_attribute(
            "baozi:mimicCoordinateOffset",
            "double",
            Value::Double(mimic.offset),
        );
    }

    let leader_linear = leader.joint.kind == KinematicJointKind::Prismatic;
    let follower_linear = joint.kind == KinematicJointKind::Prismatic;
    let coef0 = if follower_linear {
        offset / units
    } else {
        offset.to_degrees()
    };
    let coef1 = match (leader_linear, follower_linear) {
        (false, true) => mimic.multiplier.to_radians() / units,
        (true, false) => mimic.multiplier.to_degrees() * units,
        _ => mimic.multiplier,
    };

    match dialect {
        UsdPhysicsDialect::Core => ctx.warn_loss(
            "usd.mimic_no_core_schema",
            format!("OpenUSD core UsdPhysics has no standard mimic schema for joint {:?}; coupling is stored only in baozi:mimic* custom attributes (use Newton or PhysX physics dialect for solver-native mimic)", joint.name),
        ),
        _ if joint.kind == KinematicJointKind::Fixed || leader.joint.kind == KinematicJointKind::Fixed => {
            ctx.warn_loss("usd.mimic_joint_kind", format!(
                "OpenUSD dialect mimic for joint {:?} requires two movable joints",
                joint.name
            ))
        }
        UsdPhysicsDialect::Newton => {
            if follower_linear != leader_linear {
                ctx.warn_loss(
                    "usd.newton_mimic_mixed_kind",
                    format!("NewtonMimicAPI defines coupling between joints of the same type. Use PhysX for the mixed angular and linear coupling on joint {:?}", joint.name),
                )?;
            }
            let path = layer.path(leader.prim);
            let prim = &mut layer.prims[follower.prim];
            prim.apply_schema("NewtonMimicAPI");
            prim.relationship("newton:mimicJoint", vec![path]);
            float(prim, "newton:mimicCoef0", coef0)?;
            float(prim, "newton:mimicCoef1", coef1)
        }
        UsdPhysicsDialect::Physx => {
            if layer.prims[follower.prim].parent != layer.prims[leader.prim].parent
                || [joint, leader.joint].iter().any(|joint| {
                    joint.kind != KinematicJointKind::Prismatic && joint.limits.is_none()
                })
            {
                ctx.warn_loss(
                    "usd.physx_mimic_joint",
                    format!("PhysX mimic for joint {:?} requires one articulation and bounded rotational joints; coupling is also stored in Baozi attributes", joint.name),
                )?;
            }
            let path = layer.path(leader.prim);
            let prim = &mut layer.prims[follower.prim];
            let (axis, _) = joint_axis(DVec3::from_array(joint.axis).normalize());
            // PhysX uses rotX/Y/Z instances for single-DOF joints, including sliders.
            prim.apply_schema(&format!("PhysxMimicJointAPI:rot{axis}"));
            let prefix = format!("physxMimicJoint:rot{axis}");
            prim.relationship(format!("{prefix}:referenceJoint"), vec![path]);
            // PhysX constrains q_follower + gearing * q_leader + offset = 0.
            float(prim, &format!("{prefix}:gearing"), negate_nonzero(coef1))?;
            float(prim, &format!("{prefix}:offset"), negate_nonzero(coef0))
        }
        _ => Err(ExportError::invalid_data("unsupported OpenUSD physics dialect")),
    }
}

fn negate_nonzero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { -value }
}
