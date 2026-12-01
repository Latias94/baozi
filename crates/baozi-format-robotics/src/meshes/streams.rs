use baozi_core::{
    Aabb, AttributeDomain, CustomAttributeData, FrontFaceWinding, Positions, Primitive, SceneSpace,
    TangentBasis, TexcoordValues, TopologyKind, UvOrigin,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use super::SpaceMap;
use crate::invalid;

pub(super) fn convert(
    primitive: &mut Primitive,
    space: &SpaceMap,
    source: SceneSpace,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    if source.front_face_winding == Some(FrontFaceWinding::Clockwise) {
        reverse(primitive, budget, ctx)?;
    }
    if !space.is_spatial_identity() {
        transform_geometry(primitive, *space, ctx)?;
    }
    if source.uv_origin == Some(UvOrigin::TopLeft) {
        for channel in &mut primitive.texcoords {
            match &mut channel.values {
                TexcoordValues::Vec2(rows) => flip(rows, ctx)?,
                TexcoordValues::Vec3(rows) => flip(rows, ctx)?,
                _ => {
                    return Err(invalid(
                        "unsupported nested mesh texture coordinate dimension",
                    ));
                }
            }
        }
    }
    Ok(())
}

fn transform_geometry(
    primitive: &mut Primitive,
    space: SpaceMap,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    match &mut primitive.positions {
        Positions::F32(rows) => {
            for chunk in rows.chunks_mut(1024) {
                ctx.check_cancelled()?;
                for row in chunk {
                    let mapped = space.point(row.map(f64::from)).map(|v| v as f32);
                    if !mapped.into_iter().all(f32::is_finite) && row.iter().all(|v| v.is_finite())
                    {
                        return Err(invalid("converted nested position exceeds f32 range"));
                    }
                    *row = mapped;
                }
            }
        }
        Positions::F64(rows) => {
            for chunk in rows.chunks_mut(512) {
                ctx.check_cancelled()?;
                for row in chunk {
                    let mapped = space.point(*row);
                    if !mapped.into_iter().all(f64::is_finite) && row.iter().all(|v| v.is_finite())
                    {
                        return Err(invalid("converted nested position exceeds f64 range"));
                    }
                    *row = mapped;
                }
            }
        }
        _ => return Err(invalid("unsupported nested position encoding")),
    }
    for attr in [&mut primitive.normals, &mut primitive.bitangents]
        .into_iter()
        .flatten()
    {
        for chunk in attr.values.chunks_mut(1024) {
            ctx.check_cancelled()?;
            for row in chunk {
                *row = space.direction(*row);
            }
        }
    }
    if let Some(tangents) = &mut primitive.tangents {
        let flip_w = space.reflected && tangents.basis != TangentBasis::Unknown;
        for chunk in tangents.values.chunks_mut(1024) {
            ctx.check_cancelled()?;
            for [x, y, z, w] in chunk {
                [*x, *y, *z] = space.direction([*x, *y, *z]);
                if flip_w {
                    *w = -*w;
                }
            }
        }
    }
    if let Some(bounds) = primitive.bounds {
        let a = space.point(bounds.min.to_array().map(f64::from));
        let b = space.point(bounds.max.to_array().map(f64::from));
        primitive.bounds = Aabb::try_from_f64_extrema(
            std::array::from_fn(|i| a[i].min(b[i])),
            std::array::from_fn(|i| a[i].max(b[i])),
        );
    }
    Ok(())
}

fn flip<const N: usize>(rows: &mut [[f32; N]], ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    for chunk in rows.chunks_mut(1024) {
        ctx.check_cancelled()?;
        for row in chunk {
            row[1] = 1.0 - row[1];
        }
    }
    Ok(())
}

fn reverse(
    primitive: &mut Primitive,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let corners = primitive.corner_count();
    let faces = primitive.face_count();
    if corners == 0 {
        return Ok(());
    }
    let mut mapping = match primitive.topology {
        TopologyKind::Triangles | TopologyKind::Polygons => {
            budget.array(corners, "nested winding corners")?
        }
        TopologyKind::TriangleFan | TopologyKind::TriangleStrip => {
            let count = faces
                .checked_mul(3)
                .ok_or_else(|| invalid("nested triangle count overflow"))?;
            budget.array(count, "nested winding corners")?
        }
        _ => return Ok(()),
    };
    if let Some(sizes) = &primitive.polygon_face_sizes {
        let mut base = 0;
        for size in sizes {
            ctx.check_cancelled()?;
            let end = base + *size as usize;
            mapping.push(base);
            mapping.extend((base + 1..end).rev());
            base = end;
        }
    } else {
        for face in 0..faces {
            ctx.check_cancelled()?;
            let [a, b, c] = primitive
                .triangle_corners(face)
                .ok_or_else(|| invalid("invalid nested triangle"))?;
            mapping.extend([a, c, b]);
        }
        primitive.topology = TopologyKind::Triangles;
    }
    let mut indices = budget.array(mapping.len(), "nested winding indices")?;
    for &corner in &mapping {
        ctx.check_cancelled()?;
        let vertex = primitive
            .try_vertex_index(corner)
            .ok_or_else(|| invalid("invalid nested corner"))?;
        indices.push(u32::try_from(vertex).map_err(|_| invalid("nested vertex exceeds u32"))?);
    }
    primitive.indices = Some(indices);
    for attr in [&mut primitive.normals, &mut primitive.bitangents]
        .into_iter()
        .flatten()
    {
        remap(attr.domain, &mut attr.values, 1, &mapping, budget, ctx)?;
    }
    if let Some(attr) = &mut primitive.tangents {
        remap(attr.domain, &mut attr.values, 1, &mapping, budget, ctx)?;
    }
    for channel in &mut primitive.texcoords {
        match &mut channel.values {
            TexcoordValues::Vec2(rows) => remap(channel.domain, rows, 1, &mapping, budget, ctx)?,
            TexcoordValues::Vec3(rows) => remap(channel.domain, rows, 1, &mapping, budget, ctx)?,
            _ => return Err(invalid("unsupported nested texture coordinate dimension")),
        }
    }
    for channel in &mut primitive.colors {
        remap(
            channel.domain,
            &mut channel.values,
            1,
            &mapping,
            budget,
            ctx,
        )?;
    }
    for custom in &mut primitive.custom_attributes {
        let (domain, lanes) = (custom.domain, custom.lanes);
        match &mut custom.data {
            CustomAttributeData::F32(values) => {
                remap(domain, values, lanes, &mapping, budget, ctx)?
            }
            CustomAttributeData::F64(values) => {
                remap(domain, values, lanes, &mapping, budget, ctx)?
            }
            CustomAttributeData::I32(values) => {
                remap(domain, values, lanes, &mapping, budget, ctx)?
            }
            CustomAttributeData::U32(values) => {
                remap(domain, values, lanes, &mapping, budget, ctx)?
            }
            _ => return Err(invalid("unsupported nested custom vertex attribute")),
        }
    }
    Ok(())
}

fn remap<T: Copy>(
    domain: AttributeDomain,
    values: &mut Vec<T>,
    lanes: usize,
    corners: &[usize],
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    if domain != AttributeDomain::Corner {
        return Ok(());
    }
    let count = corners
        .len()
        .checked_mul(lanes)
        .ok_or_else(|| invalid("nested attribute count overflow"))?;
    let mut reordered = budget.array(count, "nested winding attribute")?;
    for &element in corners {
        ctx.check_cancelled()?;
        let start = element * lanes;
        reordered.extend_from_slice(&values[start..start + lanes]);
    }
    *values = reordered;
    Ok(())
}
