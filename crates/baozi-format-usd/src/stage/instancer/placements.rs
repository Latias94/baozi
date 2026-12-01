use baozi_core::{AuthoredTransform, Quat, Vec3};
use baozi_import::{DecodeBudget, ImportContext, ImportError};
use glam::{DMat3, DMat4, DQuat, DVec3};

use crate::{
    invalid,
    layer::{Array, Prim, Row, Value, paths, push},
    xform,
};

fn array<'a, 'data>(
    prim: &'a Prim<'data>,
    name: &str,
) -> Result<Option<Array<'a, 'data>>, ImportError> {
    match prim.value(name) {
        None | Some(Value::None) => Ok(None),
        Some(value) => value
            .array()
            .map(Some)
            .ok_or_else(|| invalid(format_args!("{name} must be an array"))),
    }
}

pub(super) fn decode(
    prim: &Prim<'_>,
    count: usize,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Vec<Vec<DMat4>>, ImportError> {
    let required = |name| {
        array(prim, name)?.ok_or_else(|| invalid(format_args!("PointInstancer requires {name}")))
    };
    let indices = required("protoIndices")?;
    let positions = required("positions")?;
    let scales = array(prim, "scales")?.filter(|array| !array.is_empty());
    let ids = array(prim, "ids")?.filter(|array| !array.is_empty());
    let float_orientations = array(prim, "orientationsf")?.filter(|array| !array.is_empty());
    let (orientations, orientation_name) = if let Some(values) = float_orientations {
        (Some(values), "orientationsf")
    } else {
        (
            array(prim, "orientations")?.filter(|array| !array.is_empty()),
            "orientations",
        )
    };
    if orientations.is_some() {
        let kind = prim
            .property(orientation_name)
            .map(|p| p.type_name.as_ref());
        if kind != Some("quatf[]")
            && (orientation_name != "orientations" || kind != Some("quath[]"))
        {
            return Err(invalid(format_args!(
                "invalid quaternion array type for {orientation_name}"
            )));
        }
    }
    for (name, rows) in [
        ("positions", Some(positions)),
        ("scales", scales),
        ("ids", ids),
        (orientation_name, orientations),
    ] {
        if rows.is_some_and(|rows| rows.len() != indices.len()) {
            return Err(invalid(format_args!(
                "{name} and protoIndices must have the same length"
            )));
        }
    }
    let mask = array(prim, "invisibleIds")?.unwrap_or_default();
    let (mut invisible, _bytes) = paths::lookup(mask.len(), ctx)?;
    for (row, value) in mask.iter().enumerate() {
        xform::checkpoint(row, ctx)?;
        invisible.insert(id_value(value, "invisibleIds")?, ());
    }
    let mut groups = budget.array(count, "OpenUSD point instance groups")?;
    groups.resize_with(count, Vec::new);
    for (row, (index, position)) in indices.iter().zip(positions.iter()).enumerate() {
        xform::checkpoint(row, ctx)?;
        let slot = index
            .integer()
            .and_then(|value| usize::try_from(value).ok())
            .filter(|&value| value < count)
            .ok_or_else(|| invalid(format_args!("protoIndices entry {row} is out of range")))?;
        let id = match ids {
            Some(ids) => id_value(ids.at(row), "ids")?,
            None => {
                i64::try_from(row).map_err(|_| invalid("point instance ordinal exceeds i64"))?
            }
        };
        let translation = DVec3::from_array(xform::tuple(position)?);
        let scale = scales
            .map(|values| xform::tuple(values.at(row)).map(DVec3::from_array))
            .transpose()?
            .unwrap_or(DVec3::ONE);
        let orientation = orientations
            .map(|values| xform::tuple(values.at(row)))
            .transpose()?
            .unwrap_or([1.0, 0.0, 0.0, 0.0]);
        if !invisible.contains_key(&id) {
            push(
                &mut groups[slot],
                placement(translation, orientation, scale),
                budget,
            )?;
        }
    }
    Ok(groups)
}

fn id_value(value: Row<'_, '_>, name: &str) -> Result<i64, ImportError> {
    value
        .integer()
        .ok_or_else(|| invalid(format_args!("{name} must contain signed 64-bit integers")))
}

fn placement(translation: DVec3, [w, x, y, z]: [f64; 4], scale: DVec3) -> DMat4 {
    // GfMatrix4d uses the authored quaternion components directly. In particular,
    // normalizing a rounded Quath would erase the small scale change OpenUSD produces.
    let basis = DMat3::from_cols(
        DVec3::new(
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + w * z),
            2.0 * (x * z - w * y),
        ),
        DVec3::new(
            2.0 * (x * y - w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + w * x),
        ),
        DVec3::new(
            2.0 * (x * z + w * y),
            2.0 * (y * z - w * x),
            1.0 - 2.0 * (x * x + y * y),
        ),
    );
    DMat4::from_cols(
        (basis.x_axis * scale.x).extend(0.0),
        (basis.y_axis * scale.y).extend(0.0),
        (basis.z_axis * scale.z).extend(0.0),
        translation.extend(1.0),
    )
}

pub(super) fn scene_transform(matrix: DMat4) -> Result<AuthoredTransform, ImportError> {
    let affine = xform::to_scene_matrix(matrix)?;
    let columns = [
        matrix.x_axis.truncate(),
        matrix.y_axis.truncate(),
        matrix.z_axis.truncate(),
    ];
    let mut scales = columns.map(|column| column.length());
    let mut axes = std::array::from_fn::<_, 3, _>(|axis| {
        if scales[axis] == 0.0 {
            DVec3::ZERO
        } else {
            columns[axis] / scales[axis]
        }
    });
    let mut present = (0..3).filter(|&axis| scales[axis] > 0.0);
    // Rounded USD rotations can be orthogonal only to f32 precision. Shear
    // greater than that precision requires a matrix, even for one placement.
    let tolerance = f64::from(f32::EPSILON) * 4.0;
    if axes[0].dot(axes[1]).abs() > tolerance
        || axes[0].dot(axes[2]).abs() > tolerance
        || axes[1].dot(axes[2]).abs() > tolerance
    {
        return Ok(AuthoredTransform::Matrix(affine));
    }
    match (present.next(), present.next(), present.next()) {
        (Some(_), Some(_), Some(_)) => {
            if axes[0].cross(axes[1]).dot(axes[2]) < 0.0 {
                axes[0] = -axes[0];
                scales[0] = -scales[0];
            }
        }
        (Some(a), Some(b), None) => {
            let c = 3 - a - b;
            axes[c] = axes[(c + 1) % 3].cross(axes[(c + 2) % 3]).normalize();
        }
        (Some(a), None, None) => {
            let b = (a + 1) % 3;
            axes[b] = axes[a].any_orthonormal_vector();
            axes[(a + 2) % 3] = axes[a].cross(axes[b]);
        }
        _ => axes = [DVec3::X, DVec3::Y, DVec3::Z],
    }
    let rotation = DQuat::from_mat3(&DMat3::from_cols(axes[0], axes[1], axes[2])).normalize();
    let trs = AuthoredTransform::Trs {
        translation: Vec3::from(matrix.w_axis.truncate().as_vec3().to_array()),
        rotation: Quat::from(rotation.as_quat().to_array()),
        scale: Vec3::from(scales.map(|value| value as f32)),
    };
    if trs.is_valid() && trs.to_matrix().is_finite() {
        Ok(trs)
    } else {
        Ok(AuthoredTransform::Matrix(affine))
    }
}
