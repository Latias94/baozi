use std::collections::HashMap;

use baozi_core::{
    AuthoredTransform64, JointActuator, JointActuatorMode, JointLimits, JointMimic, KinematicJoint,
    KinematicJointKind, NodeId, Scene,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportErrorKind};
use glam::{DMat4, DVec3};

use crate::{
    copy_text, invalid,
    layer::{Prim, Value, paths, push},
    xform,
};

use super::{
    Units, authored, boolean, has_schema, omit, relationships::relationship_targets, rotation,
    scalar, schemas, tuple,
};
use crate::stage::{Index, Timeline, add_node, prim_label};

enum NativeMimic<'a> {
    Newton,
    Physx(&'a str),
}

impl<'a> NativeMimic<'a> {
    fn schema(prim: &'a Prim<'_>) -> Option<Self> {
        if has_schema(prim, "NewtonMimicAPI") {
            Some(Self::Newton)
        } else {
            schemas(prim)
                .find_map(|name| name.strip_prefix("PhysxMimicJointAPI:"))
                .map(Self::Physx)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::stage) fn project(
    rows: Vec<usize>,
    index: &Index<'_, '_>,
    nodes: &[Option<NodeId>],
    scene: &mut Scene,
    timeline: &Timeline,
    units: Units,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    if rows.is_empty() {
        return Ok(());
    }
    let (mut names, _reservation) = paths::lookup(rows.len(), ctx)?;
    let mut projected = None;
    for (ordinal, &row) in rows.iter().enumerate() {
        paths::checkpoint(ordinal, ctx)?;
        let prim = index.nth(row);
        if NativeMimic::schema(prim).is_some() && authored(prim, "baozi:mimicJoint").is_none() {
            projected = Some(paths::lookup(rows.len(), ctx)?);
            break;
        }
    }
    let mut world_anchor = None;
    for &row in &rows {
        ctx.check_cancelled()?;
        let prim = index.nth(row);
        let path = index.path(row);
        let mut joint = match read(prim, units) {
            Ok(Some(joint)) => joint,
            Ok(None) => continue,
            Err(reason) => {
                omit(scene, ctx, path, reason)?;
                continue;
            }
        };
        let body0 = endpoint(index, row, "physics:body0", nodes, ctx)?;
        let body1 = endpoint(index, row, "physics:body1", nodes, ctx)?;
        let (Endpoint::Bound(parent), Endpoint::Bound(Some(child))) = (body0, body1) else {
            omit(
                scene,
                ctx,
                path,
                "joint must resolve body1 and at most one body0",
            )?;
            continue;
        };
        if scene[child].joint.is_some() || parent == Some(child) {
            omit(
                scene,
                ctx,
                path,
                "multiple or self-referential joints cannot drive one link",
            )?;
            continue;
        }
        if !bind(
            scene,
            child,
            parent,
            &mut world_anchor,
            timeline,
            budget,
            ctx,
        )? {
            omit(
                scene,
                ctx,
                path,
                "joint endpoints cannot be linked while preserving the authored transforms",
            )?;
            continue;
        }
        let label = prim_label(prim);
        let label = if label.is_empty() || names.contains_key(label) {
            path
        } else {
            label
        };
        joint.name = copy_text(label, ctx)?;
        while names.contains_key(joint.name.as_str()) {
            let charge = ctx.reserve_bytes("OpenUSD unique joint name", 1)?;
            joint
                .name
                .try_reserve_exact(1)
                .map_err(|_| ImportError::allocation("OpenUSD unique joint name", 1))?;
            joint.name.push('_');
            charge.commit();
        }
        names.insert(copy_text(&joint.name, ctx)?, ());
        if let Some(leader) = authored(prim, "baozi:mimicJoint") {
            let leader = leader
                .text()
                .ok_or_else(|| invalid("baozi:mimicJoint must be a string"))?;
            joint.mimic = Some(JointMimic {
                joint: copy_text(leader, ctx)?,
                multiplier: scalar(prim, "baozi:mimicMultiplier")?.unwrap_or(1.0),
                offset: scalar(prim, "baozi:mimicCoordinateOffset")?
                    .or(scalar(prim, "baozi:mimicOffset")?)
                    .unwrap_or(0.0),
            });
        }
        scene[child].joint = Some(joint);
        if let Some((projected, _)) = &mut projected {
            projected.insert(row, child);
        }
    }
    // Native relationships target joint prims, which can be declared after their followers.
    let Some((projected, _reservation)) = projected else {
        return Ok(());
    };
    for row in rows {
        ctx.check_cancelled()?;
        let Some(&child) = projected.get(&row) else {
            continue;
        };
        let follower = scene[child].joint.as_ref().expect("projected joint");
        if follower.mimic.is_some() {
            continue;
        }
        let Some(schema) = NativeMimic::schema(index.nth(row)) else {
            continue;
        };
        match native_mimic(index, row, schema, &projected, scene, units, ctx) {
            Ok(mimic) => scene[child].joint.as_mut().expect("projected joint").mimic = mimic,
            Err(error) if matches!(error.kind(), ImportErrorKind::InvalidData { .. }) => {
                omit(scene, ctx, index.path(row), error)?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn native_mimic(
    index: &Index<'_, '_>,
    row: usize,
    schema: NativeMimic<'_>,
    projected: &HashMap<usize, NodeId>,
    scene: &Scene,
    units: Units,
    ctx: &ImportContext<'_>,
) -> Result<Option<JointMimic>, ImportError> {
    let prim = index.nth(row);
    let (targets, coefficient, displacement) = match schema {
        NativeMimic::Newton => {
            if !boolean(prim, "newton:mimicEnabled", true)? {
                return Ok(None);
            }
            (
                authored(prim, "newton:mimicJoint"),
                scalar(prim, "newton:mimicCoef1")?.unwrap_or(1.0),
                scalar(prim, "newton:mimicCoef0")?.unwrap_or(0.0),
            )
        }
        NativeMimic::Physx(axis) => {
            let prefix = format!("physxMimicJoint:{axis}");
            (
                authored(prim, &format!("{prefix}:referenceJoint")),
                -scalar(prim, &format!("{prefix}:gearing"))?.unwrap_or(1.0),
                -scalar(prim, &format!("{prefix}:offset"))?.unwrap_or(0.0),
            )
        }
    };
    let [Value::Path(target)] = targets.map(relationship_targets).unwrap_or_default() else {
        return Err(invalid("mimic relationship requires one joint prim target"));
    };
    let leader = index
        .resolve_path(row, target, ctx)?
        .filter(|&leader| leader != row)
        .and_then(|row| projected.get(&row))
        .and_then(|&node| scene[node].joint.as_ref())
        .ok_or_else(|| invalid("mimic relationship must target another imported joint"))?;
    let follower = scene[projected[&row]]
        .joint
        .as_ref()
        .expect("projected joint");
    if leader.kind == KinematicJointKind::Fixed || follower.kind == KinematicJointKind::Fixed {
        return Err(invalid("mimic relationship requires two movable joints"));
    }
    let meters_per_unit = units.meters;
    let leader_linear = leader.kind == KinematicJointKind::Prismatic;
    let follower_linear = follower.kind == KinematicJointKind::Prismatic;
    let multiplier = match (leader_linear, follower_linear) {
        (false, true) => (coefficient * meters_per_unit).to_degrees(),
        (true, false) => coefficient.to_radians() / meters_per_unit,
        _ => coefficient,
    };
    let displacement = if follower_linear {
        displacement * meters_per_unit
    } else {
        displacement.to_radians()
    };
    let offset = displacement
        + (-multiplier).mul_add(leader.qpos0.unwrap_or(0.0), follower.qpos0.unwrap_or(0.0));
    if !multiplier.is_finite() || !offset.is_finite() {
        return Err(invalid("native mimic coefficients exceed the finite range"));
    }
    Ok(Some(JointMimic {
        joint: copy_text(&leader.name, ctx)?,
        multiplier,
        offset,
    }))
}

fn read(prim: &Prim<'_>, units: Units) -> Result<Option<KinematicJoint>, ImportError> {
    if !boolean(prim, "physics:jointEnabled", true)? {
        return Ok(None);
    }
    let kind = match prim.type_name.as_ref() {
        "PhysicsFixedJoint" => KinematicJointKind::Fixed,
        "PhysicsRevoluteJoint" => KinematicJointKind::Revolute,
        "PhysicsPrismaticJoint" => KinematicJointKind::Prismatic,
        _ => return Err(invalid("unsupported joint schema")),
    };
    let mut joint = KinematicJoint::new(prim.name.as_ref(), kind, [0.0; 3]);
    joint.qpos0 = scalar(prim, "baozi:jointQpos0")?;
    joint.armature = scalar(prim, "baozi:jointArmature")?.or(scalar(prim, "physxJoint:armature")?
        .map(|value| {
            value
                * units.kilograms
                * if kind == KinematicJointKind::Revolute {
                    units.meters.powi(2)
                } else {
                    1.0
                }
        }));
    if kind == KinematicJointKind::Fixed {
        joint.axis = tuple(prim, "baozi:jointAxis", joint.axis)?;
        return Ok(Some(joint));
    }
    let axis = match authored(prim, "physics:axis") {
        None => DVec3::X,
        Some(value) => match value.text() {
            Some("X") => DVec3::X,
            Some("Y") => DVec3::Y,
            Some("Z") => DVec3::Z,
            _ => return Err(invalid("joint axis must be X, Y, or Z")),
        },
    };
    let axis = rotation(prim, "physics:localRot1")? * axis;
    joint.axis = tuple(prim, "baozi:jointAxis", axis.to_array())?;
    let angular = kind == KinematicJointKind::Revolute;
    if angular {
        let pivot = DVec3::from_array(tuple(prim, "physics:localPos1", [0.0; 3])?);
        if pivot.cross(axis).length() > 1e-9 {
            return Err(invalid(
                "revolute joint pivot must lie on the child link's axis through its origin",
            ));
        }
    }
    let limit = |name, unbounded| {
        authored(prim, name)
            .map_or(Some(unbounded), Value::number)
            .filter(|&value| value.is_finite() || value == unbounded)
            .ok_or_else(|| invalid(format_args!("invalid joint {name}")))
    };
    let lower = limit("physics:lowerLimit", f64::NEG_INFINITY)?;
    let upper = limit("physics:upperLimit", f64::INFINITY)?;
    match [lower.is_finite(), upper.is_finite()] {
        [true, true] => {
            let [lower, upper] =
                [lower, upper].map(|value| if angular { value.to_radians() } else { value });
            joint.limits = Some(JointLimits::new(
                scalar(prim, "baozi:jointLower")?.unwrap_or(lower),
                scalar(prim, "baozi:jointUpper")?.unwrap_or(upper),
            ));
        }
        [false, false] if angular && !boolean(prim, "baozi:unboundedRevolute", false)? => {
            joint.kind = KinematicJointKind::Continuous;
        }
        [false, false] => (),
        _ => return Err(invalid("one-sided joint limits are not representable")),
    }
    drive(prim, &mut joint, angular, units)?;
    if !joint.is_valid() {
        return Err(invalid("invalid joint limits, axis, or dynamics"));
    }
    Ok(Some(joint))
}

fn drive(
    prim: &Prim<'_>,
    joint: &mut KinematicJoint,
    angular: bool,
    units: Units,
) -> Result<(), ImportError> {
    let name = if angular { "angular" } else { "linear" };
    joint.damping = scalar(prim, "baozi:jointDamping")?;
    joint.stiffness = scalar(prim, "baozi:jointStiffness")?;
    if let Some(limits) = &mut joint.limits {
        limits.effort = scalar(prim, "baozi:jointEffort")?;
    }
    let mode = match authored(prim, "baozi:actuatorMode").map(Value::text) {
        None => None,
        Some(Some("passive")) => Some(JointActuatorMode::Passive),
        Some(Some("position")) => Some(JointActuatorMode::Position),
        Some(Some("velocity")) => Some(JointActuatorMode::Velocity),
        Some(Some("torque")) => Some(JointActuatorMode::Torque),
        _ => return Err(invalid("invalid baozi:actuatorMode")),
    };
    if let Some(mode) = mode {
        let mut actuator = JointActuator::new(mode);
        actuator.kp = scalar(prim, "baozi:actuatorKp")?;
        actuator.kd = scalar(prim, "baozi:actuatorKd")?;
        actuator.gear = scalar(prim, "baozi:actuatorGear")?;
        actuator.effort = scalar(prim, "baozi:actuatorEffort")?;
        joint.actuator = Some(actuator);
        return Ok(());
    }
    if !has_schema(prim, &format!("PhysicsDriveAPI:{name}")) {
        return Ok(());
    }
    let field = |attribute| format!("drive:{name}:physics:{attribute}");
    if authored(prim, &field("type")).is_some_and(|value| value.text() != Some("force"))
        || scalar(prim, &field("targetPosition"))?.is_some_and(|value| value != 0.0)
        || scalar(prim, &field("targetVelocity"))?.is_some_and(|value| value != 0.0)
    {
        return Err(invalid("joint drive requires force mode and a zero target"));
    }
    let convert = |value: f64| {
        if angular {
            (value * units.kilograms * units.meters.powi(2)).to_degrees()
        } else {
            value * units.kilograms
        }
    };
    let damping = scalar(prim, &field("damping"))?.map(convert);
    let stiffness = scalar(prim, &field("stiffness"))?.map(convert);
    let effort = if let Some(value) = authored(prim, &field("maxForce")) {
        let force = value
            .number()
            .filter(|&value| value >= 0.0)
            .ok_or_else(|| invalid("invalid joint drive maxForce"))?;
        force
            .is_finite()
            .then(|| force * units.kilograms * units.meters.powi(if angular { 2 } else { 1 }))
    } else {
        None
    };
    if boolean(prim, "baozi:passiveJointDrive", false)? {
        joint.damping = damping;
        joint.stiffness = stiffness;
        if let Some(limits) = &mut joint.limits {
            limits.effort = effort;
        }
    } else {
        let mut actuator = JointActuator::new(if stiffness.is_some_and(|kp| kp > 0.0) {
            JointActuatorMode::Position
        } else if damping.is_some_and(|kd| kd > 0.0) {
            JointActuatorMode::Velocity
        } else {
            JointActuatorMode::Torque
        });
        actuator.kp = stiffness;
        actuator.kd = damping;
        actuator.effort = effort;
        joint.actuator = Some(actuator);
    }
    Ok(())
}

enum Endpoint {
    Bound(Option<NodeId>),
    Unresolved,
}

fn endpoint(
    index: &Index<'_, '_>,
    row: usize,
    name: &str,
    nodes: &[Option<NodeId>],
    ctx: &ImportContext<'_>,
) -> Result<Endpoint, ImportError> {
    let target = match authored(index.nth(row), name) {
        None => return Ok(Endpoint::Bound(None)),
        Some(Value::Array(targets)) => match targets.as_slice() {
            [] => return Ok(Endpoint::Bound(None)),
            [target] => target,
            _ => return Ok(Endpoint::Unresolved),
        },
        Some(target) => target,
    };
    let Value::Path(path) = target else {
        return Ok(Endpoint::Unresolved);
    };
    if path.is_empty() {
        return Ok(Endpoint::Bound(None));
    }
    Ok(index
        .resolve_path(row, path, ctx)?
        .and_then(|row| nodes[row])
        .map_or(Endpoint::Unresolved, |node| Endpoint::Bound(Some(node))))
}

#[allow(clippy::too_many_arguments)]
fn bind(
    scene: &mut Scene,
    child: NodeId,
    parent: Option<NodeId>,
    world_anchor: &mut Option<NodeId>,
    timeline: &Timeline,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<bool, ImportError> {
    let old_parent = scene[child].parent;
    let mut nearest_body = None;
    let mut cursor = old_parent;
    while let Some(id) = cursor {
        ctx.check_cancelled()?;
        if parent == Some(id) {
            return Ok(true);
        }
        if scene[id].rigid_body.is_some() || scene[id].joint.is_some() {
            nearest_body = Some(id);
            break;
        }
        cursor = scene[id].parent;
    }
    if parent.is_none() && old_parent.is_some() && nearest_body.is_none() {
        return Ok(true);
    }
    // A reset or externally related body may start in another namespace branch.
    // Reparent its static frame without moving it in world space.
    let Some(world) = static_world(scene, Some(child), None, timeline, ctx)? else {
        return Ok(false);
    };
    let Some(parent_world) = static_world(scene, parent, Some(child), timeline, ctx)? else {
        return Ok(false);
    };
    if parent_world.determinant() == 0.0 {
        return Ok(false);
    }
    let Ok(local) = xform::to_scene_transform(parent_world.inverse() * world) else {
        return Ok(false);
    };
    let parent = match parent.or(*world_anchor) {
        Some(parent) => parent,
        None => {
            let anchor = add_node(
                scene,
                None,
                None,
                AuthoredTransform64::IDENTITY,
                budget,
                ctx,
            )?;
            *world_anchor = Some(anchor);
            anchor
        }
    };
    push(&mut scene[parent].children, child, budget)?;
    if let Some(old_parent) = old_parent {
        scene[old_parent].children.retain(|&id| id != child);
    } else {
        scene.roots.retain(|&id| id != child);
    }
    scene[child].parent = Some(parent);
    scene[child].set_transform_f64(local);
    Ok(true)
}

fn static_world(
    scene: &Scene,
    mut node: Option<NodeId>,
    rejected: Option<NodeId>,
    timeline: &Timeline,
    ctx: &ImportContext<'_>,
) -> Result<Option<DMat4>, ImportError> {
    let mut world = DMat4::IDENTITY;
    while let Some(id) = node {
        ctx.check_cancelled()?;
        if Some(id) == rejected || timeline.has_motion(id) {
            return Ok(None);
        }
        let local = scene[id].local_transform_f64().to_matrix_f64();
        world = DMat4::from_cols_array_2d(&local) * world;
        node = scene[id].parent;
    }
    Ok(Some(world))
}
