use baozi_core::{
    Aabb, MorphDelta, Positions, Primitive, TangentBasis, TexcoordValues, TopologyKind,
};

use super::super::topology::{
    CHECK_INTERVAL, checkpoint, fixed_face_corners, replace_faces, validate_topology,
};
use super::super::vertex_map::{Rows, reserved};
use super::{SpaceMap, narrow_point};
use crate::{PassContext, PostProcessError};

impl SpaceMap {
    pub(super) fn primitive(
        &self,
        p: &mut Primitive,
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        map_positions(&mut p.positions, ctx, |point| self.point(point))?;
        let direction = |value| self.basis.direction(value);
        for attribute in [&mut p.normals, &mut p.bitangents].into_iter().flatten() {
            map_rows(&mut attribute.values, ctx, |value| Ok(direction(value)))?;
        }
        if let Some(tangents) = &mut p.tangents {
            let reverse_sign = self.basis.reflected && tangents.basis != TangentBasis::Unknown;
            map_rows(&mut tangents.values, ctx, |[x, y, z, w]| {
                let [x, y, z] = direction([x, y, z]);
                Ok([x, y, z, if reverse_sign { -w } else { w }])
            })?;
        }
        for morph in &mut p.morph_deltas {
            if let Some(positions) = &mut morph.positions {
                map_rows(morph_values(positions)?, ctx, |value| self.point32(value))?;
            }
            for delta in [&mut morph.normals, &mut morph.tangents]
                .into_iter()
                .flatten()
            {
                map_rows(morph_values(delta)?, ctx, |value| Ok(direction(value)))?;
            }
        }
        if let Some(bounds) = p.bounds {
            let a = self.point(bounds.min.to_array().map(f64::from));
            let b = self.point(bounds.max.to_array().map(f64::from));
            p.bounds = Aabb::try_from_f64_extrema(
                std::array::from_fn(|i| a[i].min(b[i])),
                std::array::from_fn(|i| a[i].max(b[i])),
            );
        }
        Ok(())
    }
}

fn morph_values(delta: &mut MorphDelta) -> Result<&mut [[f32; 3]], PostProcessError> {
    match delta {
        MorphDelta::Dense(values) | MorphDelta::Sparse { values, .. } => Ok(values),
        _ => Err(PostProcessError::invalid(
            "unsupported morph delta encoding",
        )),
    }
}

pub(in crate::passes) fn map_positions(
    positions: &mut Positions,
    ctx: &PassContext<'_>,
    mut map: impl FnMut([f64; 3]) -> [f64; 3],
) -> Result<(), PostProcessError> {
    match positions {
        Positions::F32(values) => {
            map_rows(values, ctx, |value| {
                narrow_point(value, map(value.map(f64::from)))
            })?;
        }
        Positions::F64(values) => {
            for chunk in values.chunks_mut(CHECK_INTERVAL / 2) {
                ctx.check_cancelled()?;
                for value in chunk {
                    let mapped = map(*value);
                    if !mapped.into_iter().all(f64::is_finite)
                        && value.iter().all(|v| v.is_finite())
                    {
                        return Err(PostProcessError::invalid(
                            "converted position exceeds f64 range",
                        ));
                    }
                    *value = mapped;
                }
            }
        }
        _ => return Err(PostProcessError::invalid("unsupported position encoding")),
    }
    Ok(())
}

fn map_rows<T: Copy>(
    values: &mut [T],
    ctx: &PassContext<'_>,
    mut map: impl FnMut(T) -> Result<T, PostProcessError>,
) -> Result<(), PostProcessError> {
    for chunk in values.chunks_mut(CHECK_INTERVAL) {
        ctx.check_cancelled()?;
        for value in chunk {
            *value = map(*value)?;
        }
    }
    Ok(())
}

pub(super) fn flip_primitive_uvs(
    p: &mut Primitive,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    fn flip<const N: usize>(
        values: &mut [[f32; N]],
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        map_rows(values, ctx, |mut uv| {
            uv[1] = 1.0 - uv[1];
            Ok(uv)
        })
    }
    for channel in &mut p.texcoords {
        match &mut channel.values {
            TexcoordValues::Vec2(values) => flip(values, ctx)?,
            TexcoordValues::Vec3(values) => flip(values, ctx)?,
            _ => return Err(PostProcessError::invalid("unsupported UV encoding")),
        }
    }
    if let Some(tangents) = &mut p.tangents
        && tangents.basis != TangentBasis::Unknown
    {
        map_rows(&mut tangents.values, ctx, |[x, y, z, w]| Ok([x, y, z, -w]))?;
    }
    if let Some(bitangents) = &mut p.bitangents {
        map_rows(&mut bitangents.values, ctx, |value| {
            Ok(value.map(|lane| -lane))
        })?;
    }
    Ok(())
}

pub(in crate::passes) fn reverse_winding(
    p: &mut Primitive,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if !matches!(
        p.topology,
        TopologyKind::Triangles
            | TopologyKind::TriangleStrip
            | TopologyKind::TriangleFan
            | TopologyKind::Polygons
    ) {
        return Ok(());
    }
    let ctx = Some(ctx);
    validate_topology(p, ctx)?;
    let count = p.corner_count();
    if count == 0 {
        return Ok(());
    }
    let face_count = p.face_count();
    let faces = Rows::range(0..face_count);
    if let Some(sizes) = &p.polygon_face_sizes {
        let mut corners = reserved(count)?;
        let mut start = 0;
        for (face, &size) in sizes.iter().enumerate() {
            checkpoint(ctx, face)?;
            let end = start + size as usize;
            corners.push(start);
            corners.extend((start + 1..end).rev());
            start = end;
        }
        let mut output_sizes = reserved(sizes.len())?;
        output_sizes.extend_from_slice(sizes);
        replace_faces(
            p,
            TopologyKind::Polygons,
            Some(output_sizes),
            &corners,
            faces,
            ctx,
        )
    } else {
        let count_out = face_count
            .checked_mul(3)
            .ok_or_else(|| PostProcessError::invalid("reversed index count overflows"))?;
        let mut corners = reserved(count_out)?;
        for face in 0..face_count {
            checkpoint(ctx, face)?;
            let [a, b, c] = fixed_face_corners(p, face)?;
            corners.extend([a, c, b]);
        }
        replace_faces(p, TopologyKind::Triangles, None, &corners, faces, ctx)
    }
}
