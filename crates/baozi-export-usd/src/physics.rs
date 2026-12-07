use std::collections::HashSet;

use baozi_core::{
    AuthoredTransform, Axis, CollisionRole, KinematicJoint, KinematicJointKind, PhysicsMaterial,
    RigidBodyKind, RigidBodyPhysics, Scene, SceneSpace,
};
use baozi_export::{ExportContext, ExportError};
use glam::{DMat3, DQuat, DVec3};

use super::layer::{Layer, Prim, PropertyValue, Value};

mod inertia;

pub(super) fn has_data(scene: &Scene, ctx: &ExportContext<'_>) -> Result<bool, ExportError> {
    let authored = scene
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
                .map(|instance| instance.collision_role != CollisionRole::Visual),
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
) -> Result<(), ExportError> {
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

pub(super) fn rigid_body(prim: &mut Prim, body: RigidBodyPhysics) -> Result<(), ExportError> {
    prim.apply_schema("PhysicsRigidBodyAPI");
    match body.kind {
        RigidBodyKind::Dynamic => {}
        RigidBodyKind::Kinematic => {
            prim.attribute("physics:kinematicEnabled", "bool", Value::Bool(true));
        }
        RigidBodyKind::Static => {
            prim.attribute("physics:rigidBodyEnabled", "bool", Value::Bool(false));
            return Ok(());
        }
        _ => {
            return Err(ExportError::invalid_data(
                "unsupported OpenUSD rigid body kind",
            ));
        }
    }
    if body.mass_kg > 0.0 {
        let (diagonal, axes) = inertia::principal(body.inertia_tensor)?;
        prim.apply_schema("PhysicsMassAPI");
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
    physics_materials: &HashSet<&str>,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    let mesh = &mut mesh_and_material_subsets[0];
    mesh.apply_schema("PhysicsCollisionAPI");
    mesh.apply_schema("PhysicsMeshCollisionAPI");
    mesh.uniform(
        "physics:approximation",
        "token",
        Value::Token("convexHull".into()),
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

pub(super) fn joint(
    layer: &mut Layer,
    scope: usize,
    name: String,
    bodies: [usize; 2],
    rest: AuthoredTransform,
    joint: &KinematicJoint,
    space: SceneSpace,
) -> Result<(), ExportError> {
    let (schema, drive_kind) = match joint.kind {
        KinematicJointKind::Fixed => ("PhysicsFixedJoint", None),
        KinematicJointKind::Revolute | KinematicJointKind::Continuous => {
            ("PhysicsRevoluteJoint", Some("angular"))
        }
        KinematicJointKind::Prismatic => ("PhysicsPrismaticJoint", Some("linear")),
        _ => return Err(ExportError::invalid_data("unsupported OpenUSD joint kind")),
    };
    let [parent, child] = bodies.map(|prim| layer.path(prim));
    let prim = layer.add_prim(Some(scope), name, schema);
    let prim = &mut layer.prims[prim];
    prim.display_name(Some(&joint.name));
    prim.relationship("physics:body0", vec![parent]);
    prim.relationship("physics:body1", vec![child]);

    let (offset, child_rotation) = joint_rest_frame(rest)?;
    let mut local_rot1 = DQuat::IDENTITY;
    if let Some(drive_kind) = drive_kind {
        let (token, rotation) = joint_axis(DVec3::from_array(joint.axis).normalize());
        local_rot1 = rotation;
        prim.uniform("physics:axis", "token", Value::Token(token.into()));
        if let Some(limits) = joint.limits {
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
        drive(prim, joint, drive_kind, space)?;
    }
    point(prim, "physics:localPos0", offset);
    point(prim, "physics:localPos1", [0.0; 3]);
    let local_rot0 = quaternion(child_rotation * local_rot1);
    let local_rot1 = quaternion(local_rot1);
    prim.attribute("physics:localRot0", "quatf", Value::Quat(local_rot0));
    prim.attribute("physics:localRot1", "quatf", Value::Quat(local_rot1));
    Ok(())
}

fn joint_rest_frame(rest: AuthoredTransform) -> Result<([f32; 3], DQuat), ExportError> {
    let [first, second, third, [tx, ty, tz, _]] = rest.to_matrix().to_cols_array_2d();
    let [x_axis, y_axis, z_axis] = [first, second, third]
        .map(|[x, y, z, _]| DVec3::from_array([x, y, z].map(f64::from)).normalize_or_zero());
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
    Ok(([tx, ty, tz], DQuat::from_mat3(&rotation).normalize()))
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

/// Writes damping and stiffness as a force drive with zero rest position and velocity.
/// Angular coefficients use torque in stage units and degrees.
fn drive(
    prim: &mut Prim,
    joint: &KinematicJoint,
    kind: &str,
    space: SceneSpace,
) -> Result<(), ExportError> {
    if joint.damping.is_none() && joint.stiffness.is_none() {
        return Ok(());
    }
    prim.apply_schema(&format!("PhysicsDriveAPI:{kind}"));
    for (name, value) in [("damping", joint.damping), ("stiffness", joint.stiffness)] {
        if let Some(value) = value {
            let value = if kind == "angular" {
                let units = meters_per_unit(space);
                value.to_radians() / units / units
            } else {
                value
            };
            float(prim, &format!("drive:{kind}:physics:{name}"), value)?;
        }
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
    let [x, y, z, w] = value.normalize().to_array();
    let sign = if w.abs() <= 1e-12 {
        [x, y, z]
            .into_iter()
            .find(|component| *component != 0.0)
            .unwrap_or(w)
    } else {
        w
    };
    [w, x, y, z].map(|value| {
        let value = if sign.is_sign_negative() {
            -value
        } else {
            value
        } as f32;
        if value == 0.0 { 0.0 } else { value }
    })
}
