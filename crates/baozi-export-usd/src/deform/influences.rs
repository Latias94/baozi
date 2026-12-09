use baozi_core::LogicalMesh;

use baozi_export::{ExportContext, ExportError};

use super::super::{
    animation::{check_row, reserve},
    layer::{Field, Prim, Value},
    matrix_values,
};

pub(super) struct Rows<'a> {
    values: Vec<Row<'a>>,
    width: usize,
}

struct Row<'a> {
    joints: &'a [u32],
    weights: &'a [f32],
    sum: f64,
}

pub(super) fn read<'a>(
    mesh: &'a LogicalMesh,
    sources: &[(usize, usize)],
    ctx: &mut ExportContext<'_>,
) -> Result<Option<Rows<'a>>, ExportError> {
    let mut values = Vec::new();
    reserve(&mut values, sources.len())?;
    let mut width = 0;
    let mut normalize = false;
    for (ordinal, &(part, vertex)) in sources.iter().enumerate() {
        check_row(ordinal, ctx)?;
        let (joints, weights) = mesh.primitives[part]
            .influences
            .as_ref()
            .and_then(|rows| rows.row(vertex))
            .unwrap_or((&[], &[]));
        let mut sum = 0.0;
        let mut active = 0;
        for (lane, &weight) in weights.iter().enumerate() {
            check_row(lane, ctx)?;
            if weight > 0.0 {
                sum += f64::from(weight);
                active += 1;
            }
        }
        if active == 0 {
            ctx.warn_loss(
                "usd.skin_influences",
                "a vertex has no active skin influences; omitting this skin",
            )?;
            return Ok(None);
        }
        normalize |= (sum - 1.0).abs() > 1e-6;
        width = width.max(active);
        values.push(Row {
            joints,
            weights,
            sum,
        });
    }
    if normalize {
        ctx.warn_loss(
            "usd.skin_weights",
            "OpenUSD requires joint weights that sum to one; normalizing skin weights",
        )?;
    }
    Ok((width != 0).then_some(Rows { values, width }))
}

pub(super) fn write(
    prim: &mut Prim,
    rows: Rows<'_>,
    palette: &[i32],
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    let width = i32::try_from(rows.width)
        .map_err(|_| ExportError::invalid_data("OpenUSD joint row width exceeds i32"))?;
    let size = rows
        .values
        .len()
        .checked_mul(rows.width)
        .filter(|&count| u32::try_from(count).is_ok())
        .ok_or_else(|| {
            ExportError::invalid_data("OpenUSD joint array exceeds the representation limit")
        })?;
    let mut indices = Vec::new();
    let mut weights = Vec::new();
    reserve(&mut indices, size)?;
    reserve(&mut weights, size)?;
    for (ordinal, row) in rows.values.iter().enumerate() {
        check_row(ordinal, ctx)?;
        let end = weights.len() + rows.width;
        let normalization = if (row.sum - 1.0).abs() > 1e-6 {
            row.sum
        } else {
            1.0
        };
        for (lane, (&index, &weight)) in row.joints.iter().zip(row.weights).enumerate() {
            check_row(lane, ctx)?;
            if weight > 0.0 {
                indices.push(palette[index as usize]);
                weights.push((f64::from(weight) / normalization) as f32);
            }
        }
        indices.resize(end, 0);
        weights.resize(end, 0.0);
    }
    for (name, ty, values) in [
        ("primvars:skel:jointIndices", "int[]", Value::Ints(indices)),
        (
            "primvars:skel:jointWeights",
            "float[]",
            Value::Floats(weights),
        ),
    ] {
        let field = prim.attribute(name, ty, values);
        field.metadata.extend([
            Field::new("interpolation", Value::Token("vertex".into())),
            Field::new("elementSize", Value::Int(width)),
        ]);
    }
    // The exported inverse joint binds already map mesh-local vertices into joint space.
    // Including the mesh node transform here would change the resulting world-space positions.
    prim.uniform(
        "primvars:skel:geomBindTransform",
        "matrix4d",
        Value::Matrix(matrix_values(baozi_core::Mat4::IDENTITY)),
    );
    Ok(())
}
