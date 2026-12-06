//! Decode `EXT_mesh_gpu_instancing` accessor rows into node-local instance TRS.
//! All attributes share a row count, even when custom values have no Baozi
//! representation. Omitted TRS channels retain identity defaults.

use std::collections::BTreeMap;

use baozi_core::{AuthoredTransform, Quat};
use baozi_import::{Diagnostic, ImportError, ImportLimits, ImportMode};
use serde::Deserialize;
use serde_json::value::RawValue;

use super::{is_unit, quaternion_length};
use crate::accessor::{AccessorData, Component, Shape};
use crate::integer::Integer;
use crate::resources::{DecodeContext, Resources};
use crate::schema::{Document, item};

pub(super) const NAME: &str = "EXT_mesh_gpu_instancing";

#[derive(Deserialize)]
struct Extension {
    attributes: BTreeMap<String, Integer<usize>>,
}

#[derive(Clone, Copy)]
enum Field {
    Translation,
    Rotation,
    Scale,
}

pub(super) fn read(
    doc: &Document,
    resources: &Resources<'_>,
    payload: &RawValue,
    max_vertices: usize,
    ctx: &mut impl DecodeContext,
) -> Result<Vec<AuthoredTransform>, ImportError> {
    ctx.check_cancelled()?;
    if !payload.get().trim_start().starts_with('{') {
        return Err(invalid("expected an object"));
    }
    let extension: Extension = serde_json::from_str(payload.get()).map_err(invalid)?;
    let mut count = None;
    let mut custom = false;
    // A custom-only stream still establishes the number of identity instances.
    // Validate every layout before allocating or decoding any transforms.
    for (semantic, &Integer(index)) in &extension.attributes {
        ctx.check_cancelled()?;
        let accessor = item(&doc.accessors, index, "instance accessor")?;
        let encoding = accessor.encoding();
        let compatible = match semantic.as_str() {
            "TRANSLATION" | "SCALE" => encoding == (Shape::Vec3, Component::F32, false),
            "ROTATION" => matches!(
                encoding,
                (Shape::Vec4, Component::F32, false)
                    | (Shape::Vec4, Component::I8 | Component::I16, true)
            ),
            semantic if semantic.starts_with('_') => {
                custom = true;
                true
            }
            _ => return Err(invalid(format!("invalid instance attribute {semantic}"))),
        };
        if !compatible {
            return Err(invalid(format!(
                "{semantic} accessor {index} has the wrong encoding"
            )));
        }
        let rows = accessor.count();
        if rows == 0 {
            return Err(invalid(format!(
                "{semantic} requires a positive accessor count"
            )));
        }
        if count.replace(rows).is_some_and(|previous| rows != previous) {
            return Err(invalid("instance attributes have different counts"));
        }
        ImportLimits::check_count("glTF instances", rows, max_vertices)?;
        AccessorData::validate_layout(doc, index, true)?;
    }
    let count = count.ok_or_else(|| invalid("requires at least one instance attribute"))?;
    ctx.check_cancelled()?;
    let mut transforms = resources
        .budget()
        .array(count, "glTF instance transforms")?;
    for start in (0..count).step_by(4096) {
        ctx.check_cancelled()?;
        transforms.resize(
            count.min(start.saturating_add(4096)),
            AuthoredTransform::IDENTITY,
        );
    }

    let strict = ctx.mode() == ImportMode::Strict;
    let configured = ctx.strict_tolerances().instance_rotation_length;
    let mut repaired_rotation = false;
    for (name, field) in [
        ("TRANSLATION", Field::Translation),
        ("ROTATION", Field::Rotation),
        ("SCALE", Field::Scale),
    ] {
        let Some(&Integer(index)) = extension.attributes.get(name) else {
            continue;
        };
        let tolerance = doc.accessors[index]
            .encoding()
            .1
            .normalization_divisor()
            .map(|divisor| divisor.recip() + f64::from(f32::EPSILON));
        let accessor = AccessorData::open(&resources.buffers, index, count, true, ctx)?;
        accessor.for_each(ctx, |row, values| {
            let AuthoredTransform::Trs {
                translation,
                rotation,
                scale,
            } = &mut transforms[row]
            else {
                unreachable!();
            };
            match field {
                Field::Translation => *translation = vec3(values).into(),
                Field::Scale => *scale = vec3(values).into(),
                Field::Rotation => {
                    let authored = std::array::from_fn(|lane| values[lane] as f32);
                    let length = quaternion_length(authored);
                    let error = (length - 1.0).abs();
                    let unit = is_unit(length);
                    // Normalized integer lanes can round a unit quaternion
                    // off the sphere. Accept that error, then restore unit length.
                    let rounded = tolerance.is_some_and(|tolerance| error <= tolerance);
                    if strict
                        && (length == 0.0
                            || configured.map_or(!unit && !rounded, |tolerance| error > tolerance))
                    {
                        return Err(invalid(format!(
                            "ROTATION accessor {index} element {row} must be a unit quaternion"
                        )));
                    }
                    repaired_rotation |= !unit && !rounded;
                    *rotation = if tolerance.is_none() && unit {
                        authored.into()
                    } else if length == 0.0 {
                        Quat::IDENTITY
                    } else {
                        authored
                            .map(|value| (f64::from(value) / length) as f32)
                            .into()
                    };
                }
            }
            Ok(())
        })?;
    }
    if repaired_rotation {
        ctx.warn(Diagnostic::warning(
            if strict {
                "gltf-instance-rotation"
            } else {
                "gltf-instancing-rotation"
            },
            "normalized non-unit glTF instance rotation quaternions",
        ));
    }
    if custom {
        ctx.warn(Diagnostic::warning(
            "gltf-instancing-custom-attributes",
            "glTF custom instance attribute values are not represented in the scene",
        ));
    }
    Ok(transforms)
}

fn vec3(values: &[f64]) -> [f32; 3] {
    std::array::from_fn(|lane| values[lane] as f32)
}

fn invalid(message: impl std::fmt::Display) -> ImportError {
    ImportError::invalid_data(format!("{NAME}: {message}"))
}
