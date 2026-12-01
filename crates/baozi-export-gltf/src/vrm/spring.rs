use baozi_core::vrm::{VrmCollider, VrmColliderGroup, VrmSpring, VrmSpringBone, VrmSpringJoint};
use baozi_export::{ExportContext, ExportError};
use serde_json::{Value, json};

use super::{array, field, object, optional};

pub(super) fn write(
    ctx: &mut ExportContext<'_>,
    value: &VrmSpringBone,
) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    field(&mut output, "specVersion", value.spec_version.as_str());
    optional(
        &mut output,
        "colliders",
        array(ctx, &value.colliders, collider)?,
    );
    optional(
        &mut output,
        "colliderGroups",
        array(ctx, &value.collider_groups, group)?,
    );
    optional(&mut output, "springs", array(ctx, &value.springs, spring)?);
    Ok(Value::Object(output))
}

fn collider(ctx: &mut ExportContext<'_>, value: &VrmCollider) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    let mut shape = object(ctx, &value.shape.metadata)?;
    let sphere = value
        .shape
        .sphere
        .as_ref()
        .map(|value| {
            let mut output = object(ctx, &value.metadata)?;
            optional(
                &mut output,
                "offset",
                (value.offset != [0.0; 3]).then(|| json!(value.offset)),
            );
            optional(
                &mut output,
                "radius",
                (value.radius != 0.0).then_some(value.radius),
            );
            Ok::<_, ExportError>(Value::Object(output))
        })
        .transpose()?;
    let capsule = value
        .shape
        .capsule
        .as_ref()
        .map(|value| {
            let mut output = object(ctx, &value.metadata)?;
            optional(
                &mut output,
                "offset",
                (value.offset != [0.0; 3]).then(|| json!(value.offset)),
            );
            optional(
                &mut output,
                "radius",
                (value.radius != 0.0).then_some(value.radius),
            );
            optional(
                &mut output,
                "tail",
                (value.tail != [0.0; 3]).then(|| json!(value.tail)),
            );
            Ok::<_, ExportError>(Value::Object(output))
        })
        .transpose()?;
    optional(&mut shape, "sphere", sphere);
    optional(&mut shape, "capsule", capsule);
    field(&mut output, "shape", Value::Object(shape));
    field(&mut output, "node", value.node.index());
    Ok(Value::Object(output))
}

fn group(ctx: &mut ExportContext<'_>, value: &VrmColliderGroup) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    optional(&mut output, "name", value.name.as_deref());
    field(&mut output, "colliders", json!(value.colliders));
    Ok(Value::Object(output))
}

fn spring(ctx: &mut ExportContext<'_>, value: &VrmSpring) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    optional(&mut output, "name", value.name.as_deref());
    optional(&mut output, "center", value.center.map(|id| id.index()));
    optional(
        &mut output,
        "colliderGroups",
        (!value.collider_groups.is_empty()).then(|| json!(value.collider_groups)),
    );
    optional(&mut output, "joints", array(ctx, &value.joints, joint)?);
    Ok(Value::Object(output))
}

fn joint(ctx: &mut ExportContext<'_>, value: &VrmSpringJoint) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    field(&mut output, "node", value.node.index());
    for (name, actual, default) in [
        ("hitRadius", value.hit_radius, 0.0),
        ("stiffness", value.stiffness, 1.0),
        ("gravityPower", value.gravity_power, 0.0),
        ("dragForce", value.drag_force, 0.5),
    ] {
        optional(&mut output, name, (actual != default).then_some(actual));
    }
    optional(
        &mut output,
        "gravityDir",
        (value.gravity_dir != [0.0, -1.0, 0.0]).then(|| json!(value.gravity_dir)),
    );
    Ok(Value::Object(output))
}
