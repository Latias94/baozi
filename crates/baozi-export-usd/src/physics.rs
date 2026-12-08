use std::collections::{BTreeMap, HashMap, HashSet};
use std::f64::consts::PI;

use baozi_core::{
    Axis, CollisionRole, JointActuatorMode, KinematicJoint, KinematicJointKind, MetadataValue,
    NodeId, PhysicsMaterial, RigidBodyKind, RigidBodyPhysics, Scene, SceneSpace,
};
use baozi_export::{ExportContext, ExportError};
use glam::{DMat3, DMat4, DQuat, DVec3};

use super::{
    layer::{Layer, Prim, PropertyValue, Value},
    project::numbered_name,
};

mod articulation;
mod inertia;

pub(super) use articulation::Articulation;
pub(super) use articulation::{filtered_pairs, roots as articulation_roots};

pub(super) const COLLIDER_APPROXIMATION: &str = "baozi.usd.collider_approximation";

pub(super) fn triangle_collider(value: &MetadataValue) -> bool {
    matches!(value, MetadataValue::String(token) if token == "none")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct BodyEndpoint {
    pub(super) node: NodeId,
    pub(super) prim: usize,
}

pub(super) fn has_data(scene: &Scene, ctx: &ExportContext<'_>) -> Result<bool, ExportError> {
    let authored = std::iter::once(!scene.collision_filter_pairs.is_empty()).chain(
        scene
            .nodes
            .iter()
            .map(|node| node.rigid_body.is_some() || node.joint.is_some())
            .chain(
                scene
                    .materials
                    .iter()
                    .map(|material| material.physics.is_some()),
            )
            .chain(
                scene
                    .mesh_instances
                    .iter()
                    .map(|instance| instance.collision_role.is_collision()),
            ),
    );
    for present in authored {
        ctx.check_cancelled()?;
        if present {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn scene(layer: &mut Layer, root: usize, space: SceneSpace) -> Result<(), ExportError> {
    let scene = layer.add_prim(Some(root), "PhysicsScene", "PhysicsScene");
    let prim = &mut layer.prims[scene];
    let gravity_direction = if space.up_axis == Some(Axis::PosZ) {
        [0.0, 0.0, -1.0]
    } else {
        [0.0, -1.0, 0.0]
    };
    prim.attribute(
        "physics:gravityDirection",
        "vector3f",
        Value::Vec3(gravity_direction),
    );
    float(
        prim,
        "physics:gravityMagnitude",
        9.81 / meters_per_unit(space),
    )
}

pub(super) fn material(
    prim: &mut Prim,
    material: PhysicsMaterial,
    space: SceneSpace,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let omitted_friction = match (
        material.rolling_friction.is_some(),
        material.torsional_friction.is_some(),
    ) {
        (true, true) => Some("rolling and torsional friction"),
        (true, false) => Some("rolling friction"),
        (false, true) => Some("torsional friction"),
        (false, false) => None,
    };
    if let Some(friction) = omitted_friction {
        ctx.warn_loss(
            "usd.contact_friction",
            format!("OpenUSD omits {friction} on material {:?}", prim.name),
        )?;
    }
    let units = meters_per_unit(space);
    prim.apply_schema("PhysicsMaterialAPI");
    for (name, value) in [
        ("physics:staticFriction", material.static_friction),
        ("physics:dynamicFriction", material.dynamic_friction),
        ("physics:restitution", material.restitution),
        (
            "physics:density",
            material
                .density_kg_m3
                .map(|value| value * units * units * units),
        ),
    ] {
        if let Some(value) = value {
            float(prim, name, value)?;
        }
    }
    Ok(())
}

pub(super) fn rigid_body(
    prim: &mut Prim,
    mut body: RigidBodyPhysics,
    space: SceneSpace,
) -> Result<(), ExportError> {
    prim.apply_schema("PhysicsRigidBodyAPI");
    prim.apply_schema("PhysicsMassAPI");
    if body.virtual_inertia {
        prim.custom_attribute("baozi:virtualInertia", "bool", Value::Bool(true));
        if body.kind == RigidBodyKind::Dynamic && body.mass_kg == 0.0 {
            let units = meters_per_unit(space);
            body.mass_kg = 1e-4;
            body.center_of_mass = [0.0; 3];
            body.inertia_tensor = [
                1e-8 / units / units,
                1e-8 / units / units,
                1e-8 / units / units,
                0.0,
                0.0,
                0.0,
            ];
        }
    }
    match body.kind {
        RigidBodyKind::Dynamic => {}
        RigidBodyKind::Kinematic => {
            prim.attribute("physics:kinematicEnabled", "bool", Value::Bool(true));
        }
        RigidBodyKind::Static => {
            prim.attribute("physics:rigidBodyEnabled", "bool", Value::Bool(false));
        }
        _ => {
            return Err(ExportError::invalid_data(
                "unsupported OpenUSD rigid body kind",
            ));
        }
    }
    if body.mass_kg > 0.0 || body.center_of_mass != [0.0; 3] || body.inertia_tensor != [0.0; 6] {
        let (diagonal, axes) = inertia::principal(body.inertia_tensor)?;
        float(prim, "physics:mass", body.mass_kg)?;
        let center = narrow_vec3("physics:centerOfMass", body.center_of_mass)?;
        point(prim, "physics:centerOfMass", center);
        prim.attribute("physics:diagonalInertia", "float3", Value::Vec3(diagonal));
        prim.attribute("physics:principalAxes", "quatf", Value::Quat(axes));
    }
    Ok(())
}

pub(super) fn collider(
    mesh_and_material_subsets: &mut [Prim],
    role: CollisionRole,
    triangle_collider: bool,
    physics_materials: &HashSet<&str>,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    let mesh = &mut mesh_and_material_subsets[0];
    mesh.apply_schema("PhysicsCollisionAPI");
    mesh.apply_schema("PhysicsMeshCollisionAPI");
    mesh.uniform(
        "physics:approximation",
        "token",
        Value::Token(
            if triangle_collider {
                "none"
            } else {
                "convexHull"
            }
            .into(),
        ),
    );
    if !role.is_visual() {
        mesh.uniform("purpose", "token", Value::Token("guide".into()));
    }
    if !physics_materials.is_empty() {
        for prim in mesh_and_material_subsets {
            ctx.check_cancelled()?;
            let path = prim
                .properties
                .iter()
                .find_map(|property| match &property.value {
                    PropertyValue::Relationship(targets) if property.name == "material:binding" => {
                        targets
                            .first()
                            .filter(|path| physics_materials.contains(path.as_str()))
                    }
                    _ => None,
                });
            if let Some(path) = path {
                prim.relationship("material:binding:physics", vec![path.clone()]);
            }
        }
    }
    Ok(())
}

pub(super) fn joints(
    layer: &mut Layer,
    root: usize,
    scene: &Scene,
    joints: &[JointPlacement],
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let mut scopes = BTreeMap::new();
    let mut exported_joints = HashMap::new();
    for placement in joints {
        ctx.check_cancelled()?;
        if placement.bodies[0] != placement.bodies[1] {
            let joint = scene[placement.id]
                .joint
                .as_ref()
                .expect("collected an authored joint");
            exported_joints.insert(joint.name.as_str(), joint);
        }
    }
    for placement in joints {
        let JointPlacement {
            id,
            bodies,
            articulation,
        } = *placement;
        ctx.check_cancelled()?;
        let joint = scene[id]
            .joint
            .as_ref()
            .expect("collected an authored joint");
        if bodies[0] == bodies[1] {
            let reason = if bodies[0].is_some() {
                "both endpoints resolve to the same rigid body"
            } else {
                "no rigid body was found for either endpoint"
            };
            ctx.warn_loss(
                "usd.joint_endpoints",
                format!("OpenUSD omits joint {:?} because {reason}", joint.name),
            )?;
            continue;
        }
        let root = articulation.map_or(root, |articulation| articulation.prim);
        let scope = *scopes
            .entry(root)
            .or_insert_with(|| layer.add_prim(Some(root), "Joints", "Scope"));
        write_joint(layer, scope, scene, placement, joint, &exported_joints, ctx)?;
    }
    Ok(())
}

pub(super) struct JointPlacement {
    pub(super) id: NodeId,
    pub(super) bodies: [Option<BodyEndpoint>; 2],
    pub(super) articulation: Option<Articulation>,
}

fn write_joint(
    layer: &mut Layer,
    scope: usize,
    scene: &Scene,
    placement: &JointPlacement,
    joint: &KinematicJoint,
    exported_joints: &HashMap<&str, &KinematicJoint>,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    let (schema, drive_kind) = match joint.kind {
        KinematicJointKind::Fixed => ("PhysicsFixedJoint", None),
        KinematicJointKind::Revolute | KinematicJointKind::Continuous => {
            ("PhysicsRevoluteJoint", Some("angular"))
        }
        KinematicJointKind::Prismatic => ("PhysicsPrismaticJoint", Some("linear")),
        _ => return Err(ExportError::invalid_data("unsupported OpenUSD joint kind")),
    };
    let JointPlacement { id, bodies, .. } = *placement;
    let paths = bodies.map(|body| body.map(|body| layer.path(body.prim)));
    let name = numbered_name("Joint", id.index(), Some(&joint.name));
    let prim = layer.add_prim(Some(scope), name, schema);
    let prim = &mut layer.prims[prim];
    prim.display_name(Some(&joint.name));
    if let Some(armature) = joint.armature {
        prim.apply_schema("PhysxJointAPI");
        let units = meters_per_unit(scene.space);
        let stage_armature = if drive_kind == Some("angular") {
            armature / units / units
        } else {
            armature
        };
        float(prim, "physxJoint:armature", stage_armature)?;
        prim.custom_attribute("baozi:jointArmature", "double", Value::Double(armature));
    }
    if let Some(mimic) = &joint.mimic {
        if let Some(leader) = exported_joints.get(mimic.joint.as_str()) {
            let offset = mimic.displacement_offset(leader, joint);
            if !offset.is_finite() {
                return Err(ExportError::invalid_data(format!(
                    "OpenUSD mimic offset for joint {:?} exceeds the finite range",
                    joint.name
                )));
            }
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
        } else {
            ctx.warn_loss(
                "usd.mimic_leader",
                format!(
                    "OpenUSD omits coupling to unexported joint {:?}",
                    mimic.joint
                ),
            )?;
        }
    }
    // UsdPhysics frames and limits are float-valued. Keep the authored joint
    // coordinate system available to Baozi's double-precision sweep on import.
    prim.custom_attribute("baozi:jointAxis", "double3", Value::Vec3d(joint.axis));
    if joint.kind == KinematicJointKind::Revolute && joint.limits.is_none() {
        prim.custom_attribute("baozi:unboundedRevolute", "bool", Value::Bool(true));
    }
    for (name, path) in ["physics:body0", "physics:body1"].into_iter().zip(paths) {
        if let Some(path) = path {
            prim.relationship(name, vec![path]);
        }
    }

    let mut axis_rotation = DQuat::IDENTITY;
    if let Some(drive_kind) = drive_kind {
        let (token, rotation) = joint_axis(DVec3::from_array(joint.axis).normalize());
        axis_rotation = rotation;
        prim.uniform("physics:axis", "token", Value::Token(token.into()));
        if let Some(limits) = joint.limits {
            prim.custom_attribute("baozi:jointLower", "double", Value::Double(limits.lower));
            prim.custom_attribute("baozi:jointUpper", "double", Value::Double(limits.upper));
            let limit = |value: f64| {
                if joint.kind == KinematicJointKind::Revolute {
                    value.to_degrees()
                } else {
                    value
                }
            };
            float(prim, "physics:lowerLimit", limit(limits.lower))?;
            float(prim, "physics:upperLimit", limit(limits.upper))?;
        }
        drive(prim, joint, drive_kind, scene.space, ctx)?;
    }
    for (body, position, orientation) in [
        (bodies[0], "physics:localPos0", "physics:localRot0"),
        (bodies[1], "physics:localPos1", "physics:localRot1"),
    ] {
        let (offset, rotation) = joint_rest_frame(scene, id, body.map(|body| body.node), ctx)?;
        point(prim, position, narrow_vec3(position, offset.to_array())?);
        prim.attribute(
            orientation,
            "quatf",
            Value::Quat(quaternion(rotation * axis_rotation)),
        );
    }
    Ok(())
}

fn joint_rest_frame(
    scene: &Scene,
    id: NodeId,
    body: Option<NodeId>,
    ctx: &ExportContext<'_>,
) -> Result<(DVec3, DQuat), ExportError> {
    // Compose only the transforms below the endpoint to preserve small relative offsets.
    let mut rest = DMat4::IDENTITY;
    for id in
        std::iter::successors(Some(id), |&id| scene[id].parent).take_while(|&id| Some(id) != body)
    {
        ctx.check_cancelled()?;
        let local = DMat4::from_cols_array_2d(&scene[id].local_transform_f64().to_matrix_f64());
        rest = local * rest;
    }
    let [x_axis, y_axis, z_axis] =
        [rest.x_axis, rest.y_axis, rest.z_axis].map(|column| column.truncate().normalize_or_zero());
    let rotation = DMat3::from_cols(x_axis, y_axis, z_axis);
    const TOLERANCE: f64 = 1e-6;
    if (rotation.determinant() - 1.0).abs() > TOLERANCE
        || x_axis
            .dot(y_axis)
            .abs()
            .max(x_axis.dot(z_axis).abs())
            .max(y_axis.dot(z_axis).abs())
            > TOLERANCE
    {
        return Err(ExportError::invalid_data(
            "OpenUSD joints require a nonsingular, unreflected rest transform without shear",
        ));
    }
    Ok((
        rest.w_axis.truncate(),
        DQuat::from_mat3(&rotation).normalize(),
    ))
}

/// Returns the joint-frame rotation from the token's positive axis to the authored direction.
fn joint_axis(axis: DVec3) -> (&'static str, DQuat) {
    for (token, direction, half_turn) in [
        ("X", DVec3::X, DQuat::from_xyzw(0.0, 1.0, 0.0, 0.0)),
        ("Y", DVec3::Y, DQuat::from_xyzw(0.0, 0.0, 1.0, 0.0)),
        ("Z", DVec3::Z, DQuat::from_xyzw(1.0, 0.0, 0.0, 0.0)),
    ] {
        if axis == direction {
            return (token, DQuat::IDENTITY);
        }
        if axis == -direction {
            return (token, half_turn);
        }
    }
    let perpendicular = DVec3::Z.cross(axis);
    let sine = perpendicular.x.hypot(perpendicular.y);
    let angle = sine.atan2(axis.z);
    ("Z", DQuat::from_axis_angle(perpendicular / sine, angle))
}

/// Writes damping, stiffness, and the effort limit of a force drive.
/// Angular coefficients use torque in stage units and degrees.
fn drive(
    prim: &mut Prim,
    joint: &KinematicJoint,
    kind: &str,
    space: SceneSpace,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    if joint.limits.is_some_and(|limits| limits.velocity.is_some()) {
        ctx.warn_loss(
            "usd.joint_velocity_limit",
            format!(
                "OpenUSD has no maximum speed property for joint {:?}",
                joint.name
            ),
        )?;
    }
    if joint.actuator.is_some() || joint.mimic.is_some() {
        return actuator_drive(prim, joint, kind, space);
    }
    let units = meters_per_unit(space);
    let angular = kind == "angular";
    let max_force = if let Some(effort) = joint.limits.and_then(|limits| limits.effort) {
        let force = effort / units;
        let value = (if angular { force / units } else { force }) as f32;
        if !value.is_finite() || value == 0.0 && effort != 0.0 {
            ctx.warn_loss(
                "usd.joint_actuator_limits",
                format!(
                    "OpenUSD cannot represent the effort limit for joint {:?} in stage units",
                    joint.name
                ),
            )?;
            None
        } else {
            Some(value)
        }
    } else {
        None
    };
    if joint.damping.is_none() && joint.stiffness.is_none() && max_force.is_none() {
        return Ok(());
    }
    prim.apply_schema(&format!("PhysicsDriveAPI:{kind}"));
    prim.custom_attribute("baozi:passiveJointDrive", "bool", Value::Bool(true));
    for (name, value) in [("damping", joint.damping), ("stiffness", joint.stiffness)] {
        if let Some(value) = value {
            drive_gain(prim, kind, name, value, units)?;
        }
    }
    if let Some(max_force) = max_force {
        prim.attribute(
            format!("drive:{kind}:physics:maxForce"),
            "float",
            Value::Float(max_force),
        );
    }
    Ok(())
}

fn actuator_drive(
    prim: &mut Prim,
    joint: &KinematicJoint,
    kind: &str,
    space: SceneSpace,
) -> Result<(), ExportError> {
    for (field, value) in [
        ("baozi:jointDamping", joint.damping),
        ("baozi:jointStiffness", joint.stiffness),
        (
            "baozi:jointEffort",
            joint.limits.and_then(|limits| limits.effort),
        ),
    ] {
        if let Some(value) = value {
            prim.custom_attribute(field, "double", Value::Double(value));
        }
    }
    let Some(actuator) = joint.actuator.filter(|_| joint.mimic.is_none()) else {
        return Ok(());
    };
    let mode = match actuator.mode {
        JointActuatorMode::Passive => "passive",
        JointActuatorMode::Position => "position",
        JointActuatorMode::Velocity => "velocity",
        JointActuatorMode::Torque => "torque",
        _ => {
            return Err(ExportError::invalid_data(
                "unsupported OpenUSD actuator mode",
            ));
        }
    };
    prim.custom_attribute("baozi:actuatorMode", "token", Value::Token(mode.into()));
    for (attribute, value) in [
        ("baozi:actuatorKp", actuator.kp),
        ("baozi:actuatorKd", actuator.kd),
        ("baozi:actuatorGear", actuator.gear),
        ("baozi:actuatorEffort", actuator.effort),
    ] {
        if let Some(value) = value {
            prim.custom_attribute(attribute, "double", Value::Double(value));
        }
    }
    if actuator.mode == JointActuatorMode::Passive {
        return Ok(());
    }
    let [stiffness, damping] = match actuator.mode {
        JointActuatorMode::Position => [actuator.kp.unwrap_or(1.0), actuator.kd.unwrap_or(0.0)],
        JointActuatorMode::Velocity => [0.0, actuator.kd.or(actuator.kp).unwrap_or(1.0)],
        _ => [0.0, 0.0],
    };
    let angular = kind == "angular";
    let units = meters_per_unit(space);
    prim.apply_schema(&format!("PhysicsDriveAPI:{kind}"));
    drive_gain(prim, kind, "stiffness", stiffness, units)?;
    drive_gain(prim, kind, "damping", damping, units)?;
    if let Some(effort) = actuator.effort.or(joint.limits.and_then(|l| l.effort)) {
        float(
            prim,
            &format!("drive:{kind}:physics:maxForce"),
            effort / if angular { units * units } else { units },
        )?;
    }
    Ok(())
}

fn drive_gain(
    prim: &mut Prim,
    kind: &str,
    coefficient: &str,
    gain: f64,
    units: f64,
) -> Result<(), ExportError> {
    let name = format!("drive:{kind}:physics:{coefficient}");
    if kind == "angular" {
        let gain = gain * (PI / 180.0) / units / units;
        narrow(&name, gain)?;
        prim.attribute(name, "float", Value::FloatWithPreciseLiteral(gain));
    } else {
        float(prim, &name, gain)?;
    }
    Ok(())
}

fn meters_per_unit(space: SceneSpace) -> f64 {
    space.unit_scale_to_meters.unwrap_or(1.0)
}

fn narrow(name: &str, value: f64) -> Result<f32, ExportError> {
    let converted = value as f32;
    if !converted.is_finite() || converted == 0.0 && value != 0.0 {
        return Err(ExportError::invalid_data(format!(
            "OpenUSD {name} exceeds the representable float range",
        )));
    }
    Ok(converted)
}

fn narrow_vec3(name: &str, values: [f64; 3]) -> Result<[f32; 3], ExportError> {
    let [x, y, z] = values.map(|value| narrow(name, value));
    Ok([x?, y?, z?])
}

fn float(prim: &mut Prim, name: &str, value: f64) -> Result<(), ExportError> {
    prim.attribute(name, "float", Value::Float(narrow(name, value)?));
    Ok(())
}

fn point(prim: &mut Prim, name: &str, value: [f32; 3]) {
    prim.attribute(name, "point3f", Value::Vec3(value));
}

fn quaternion(value: DQuat) -> [f32; 4] {
    let [x, y, z, w] = value.normalize().to_array().map(|value| value as f32);
    let negative = [w, x, y, z]
        .into_iter()
        .find(|&component| component != 0.0)
        .is_some_and(|component| component < 0.0);
    [w, x, y, z].map(|value| {
        if value == 0.0 {
            0.0
        } else if negative {
            -value
        } else {
            value
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{DQuat, quaternion};

    #[test]
    fn quaternion_selects_hemisphere_after_narrowing() {
        let rotation = DQuat::from_xyzw(1e-60, -1.0, -0.0, 1e-60);
        let canonical = [0.0_f32, 0.0, 1.0, 0.0].map(f32::to_bits);
        assert_eq!(quaternion(rotation).map(f32::to_bits), canonical);
        assert_eq!(quaternion(-rotation).map(f32::to_bits), canonical);
    }
}
