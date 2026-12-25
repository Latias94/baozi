use baozi_core::vrm::{
    VrmCapsule, VrmCollider, VrmColliderGroup, VrmColliderShape, VrmPlane, VrmSphere, VrmSpring,
    VrmSpringBone, VrmSpringJoint,
};
use baozi_export::{ExportContext, ExportError};
use serde_json::{Map, Value, json};

use super::{array, field, object, optional};

pub(super) fn write(
    ctx: &mut ExportContext<'_>,
    value: &VrmSpringBone,
    is_v1: bool,
) -> Result<(Value, Vec<(usize, Value)>), ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    field(&mut output, "specVersion", value.spec_version.as_str());
    let mut extended_colliders = Vec::new();
    let colliders = if value.colliders.is_empty() {
        None
    } else {
        let mut rows = Vec::with_capacity(value.colliders.len());
        for (index, item) in value.colliders.iter().enumerate() {
            let (entry, extended) = collider(ctx, item, is_v1)?;
            if let Some(ext) = extended {
                extended_colliders.push((index, ext));
            }
            rows.push(entry);
        }
        Some(Value::Array(rows))
    };
    optional(&mut output, "colliders", colliders);
    optional(
        &mut output,
        "colliderGroups",
        array(ctx, &value.collider_groups, group)?,
    );
    optional(&mut output, "springs", array(ctx, &value.springs, spring)?);
    Ok((Value::Object(output), extended_colliders))
}

fn collider(
    ctx: &mut ExportContext<'_>,
    value: &VrmCollider,
    is_v1: bool,
) -> Result<(Value, Option<Value>), ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    let extended = if is_v1 && value.uses_extended_collider() {
        let mut ext = match &value.extended_metadata {
            Some(meta) => object(ctx, meta)?,
            None => Map::new(),
        };
        field(&mut ext, "specVersion", "1.0");
        if value.extended_fallback.is_none() && !value.shape.is_extended() {
            // Original collider omitted `VRMC_springBone_extended_collider.shape` and relied
            // on the core sphere/capsule shape; round-trip both without synthesizing a dummy fallback.
            let core_shape = shape_object(ctx, &value.shape, false)?;
            field(&mut output, "shape", Value::Object(core_shape));
            ext.remove("shape");
        } else {
            // Preserve any authored core fallback shape; synthesize a non-interfering fallback
            // sphere only when the collider has no authored core fallback.
            if let Some(fallback) = &value.extended_fallback {
                let core_shape = shape_object(ctx, fallback, false)?;
                field(&mut output, "shape", Value::Object(core_shape));
            } else {
                field(
                    &mut output,
                    "shape",
                    json!({
                        "sphere": {
                            "offset": [0.0, -10000.0, 0.0],
                            "radius": 0.0
                        }
                    }),
                );
            }
            let shape = shape_object(ctx, &value.shape, true)?;
            field(&mut ext, "shape", Value::Object(shape));
        }
        Some(Value::Object(ext))
    } else {
        let shape = shape_object(ctx, &value.shape, !is_v1)?;
        field(&mut output, "shape", Value::Object(shape));
        None
    };
    field(&mut output, "node", value.node.index());
    Ok((Value::Object(output), extended))
}

fn shape_object(
    ctx: &mut ExportContext<'_>,
    value: &VrmColliderShape,
    allow_extended: bool,
) -> Result<Map<String, Value>, ExportError> {
    let mut shape = object(ctx, &value.metadata)?;
    let sphere = value
        .sphere
        .as_ref()
        .map(|s| sphere_object(ctx, s, allow_extended))
        .transpose()?;
    let capsule = value
        .capsule
        .as_ref()
        .map(|c| capsule_object(ctx, c, allow_extended))
        .transpose()?;
    let plane = if allow_extended {
        value
            .plane
            .as_ref()
            .map(|p| plane_object(ctx, p))
            .transpose()?
    } else {
        None
    };
    optional(&mut shape, "sphere", sphere);
    optional(&mut shape, "capsule", capsule);
    optional(&mut shape, "plane", plane);
    Ok(shape)
}

fn sphere_object(
    ctx: &mut ExportContext<'_>,
    value: &VrmSphere,
    allow_inside: bool,
) -> Result<Value, ExportError> {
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
        "inside",
        (allow_inside && value.inside).then_some(true),
    );
    Ok(Value::Object(output))
}

fn capsule_object(
    ctx: &mut ExportContext<'_>,
    value: &VrmCapsule,
    allow_inside: bool,
) -> Result<Value, ExportError> {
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
    optional(
        &mut output,
        "inside",
        (allow_inside && value.inside).then_some(true),
    );
    Ok(Value::Object(output))
}

fn plane_object(ctx: &mut ExportContext<'_>, value: &VrmPlane) -> Result<Value, ExportError> {
    let mut output = object(ctx, &value.metadata)?;
    optional(
        &mut output,
        "offset",
        (value.offset != [0.0; 3]).then(|| json!(value.offset)),
    );
    let [nx, ny, nz] = value.normal.map(f64::from);
    let len = (nx * nx + ny * ny + nz * nz).sqrt();
    let normal = if len > 0.0 && len.is_finite() && (len - 1.0).abs() > 1e-4 {
        ctx.warn_loss(
            "gltf.vrm_spring_bone",
            "normalized non-unit VRMC_springBone_extended_collider plane normal during glTF export",
        )?;
        [(nx / len) as f32, (ny / len) as f32, (nz / len) as f32]
    } else {
        value.normal
    };
    optional(
        &mut output,
        "normal",
        (normal != [0.0, 0.0, 1.0]).then(|| json!(normal)),
    );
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
