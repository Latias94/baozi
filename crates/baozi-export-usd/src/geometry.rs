use std::ops::Range;

use baozi_core::{
    AttributeDomain, LogicalMesh, Positions, Primitive, TangentAttribute, TexcoordValues,
    TopologyKind,
};

use baozi_export::{ExportContext, ExportError};

use super::layer::{Layer, Prim, Value};

mod attributes;
mod binding;

#[cfg(test)]
mod tests;

pub(super) struct GeometryMap {
    pub(super) sources: Vec<(usize, usize)>,
}

struct Part<'a> {
    primitive: &'a Primitive,
    point_start: usize,
    faces: Range<usize>,
}

#[derive(Default)]
struct Topology {
    points: Vec<[f32; 3]>,
    counts: Vec<i32>,
    indices: Vec<i32>,
}

pub(super) fn write(
    layer: &mut Layer,
    prim: usize,
    mesh: &LogicalMesh,
    material_paths: &[String],
    flip_v: bool,
    deforming: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<GeometryMap, ExportError> {
    ctx.check_cancelled()?;
    let mut topology = Topology::default();
    let mut parts = Vec::new();
    let mut sources = Vec::new();
    for (part_index, primitive) in mesh.primitives.iter().enumerate() {
        ctx.check_cancelled()?;
        if !projects_primitive(primitive, deforming) {
            continue;
        }

        warn_primitive_losses(primitive, ctx)?;
        let point_start = topology.points.len();
        let face_start = topology.counts.len();
        topology.append(primitive, ctx)?;
        for vertex in 0..primitive.positions.len() {
            checkpoint(vertex, ctx)?;
            sources.push((part_index, vertex));
        }
        parts.push(Part {
            primitive,
            point_start,
            faces: face_start..topology.counts.len(),
        });
    }

    binding::write(
        layer,
        prim,
        &parts,
        material_paths,
        topology.counts.len(),
        ctx,
    )?;
    if !topology.points.is_empty() {
        let output = &mut layer.prims[prim];
        attributes::write(output, &parts, &topology.points, flip_v, ctx)?;
        topology.write(output);
    }
    Ok(GeometryMap { sources })
}

pub(super) fn supports(primitive: &Primitive) -> bool {
    matches!(
        primitive.topology,
        TopologyKind::Triangles | TopologyKind::Polygons
    )
}

pub(super) fn projects_primitive(primitive: &Primitive, deforming: bool) -> bool {
    if deforming {
        is_surface(primitive)
    } else {
        supports(primitive)
    }
}

pub(super) fn is_surface(primitive: &Primitive) -> bool {
    supports(primitive) && primitive.face_count() != 0
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UvWidth {
    Two,
    Three,
    Mixed,
    Unsupported,
}

pub(super) fn uv_widths<'a>(
    primitives: impl IntoIterator<Item = &'a Primitive>,
    ctx: &ExportContext<'_>,
) -> Result<Vec<UvWidth>, ExportError> {
    let mut widths = Vec::new();
    for primitive in primitives {
        ctx.check_cancelled()?;
        for (set, channel) in primitive.texcoords.iter().enumerate() {
            checkpoint(set, ctx)?;
            let width = match channel.values {
                TexcoordValues::Vec2(_) => UvWidth::Two,
                TexcoordValues::Vec3(_) => UvWidth::Three,
                _ => UvWidth::Unsupported,
            };
            if let Some(previous) = widths.get_mut(set) {
                if *previous == UvWidth::Unsupported || width == UvWidth::Unsupported {
                    *previous = UvWidth::Unsupported;
                } else if *previous != width {
                    *previous = UvWidth::Mixed;
                }
            } else {
                widths.push(width);
            }
        }
    }
    Ok(widths)
}

pub(super) fn uv_primvar_name(set: usize) -> String {
    if set == 0 {
        "st".into()
    } else {
        format!("st{set}")
    }
}

impl Topology {
    fn append(
        &mut self,
        primitive: &Primitive,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let point_start = self.points.len();
        let point_end = point_start
            .checked_add(primitive.positions.len())
            .ok_or_else(|| ExportError::invalid_data("OpenUSD mesh point count overflow"))?;
        if point_end > 0 {
            index(point_end - 1)?;
        }
        let mut corners = 0_usize;
        for (face, size) in face_sizes(primitive).enumerate() {
            checkpoint(face, ctx)?;
            corners = corners
                .checked_add(size)
                .filter(|&end| size >= 3 && end <= primitive.corner_count())
                .ok_or_else(|| ExportError::invalid_data("invalid OpenUSD mesh face size"))?;
            self.counts.push(index(size)?);
        }
        if corners != primitive.corner_count() {
            return Err(ExportError::invalid_data(
                "OpenUSD mesh faces do not cover the source corner stream",
            ));
        }
        for corner in 0..corners {
            checkpoint(corner, ctx)?;
            let vertex = primitive.try_vertex_index(corner).ok_or_else(|| {
                ExportError::invalid_data("OpenUSD mesh corner has no source vertex")
            })?;
            self.indices.push(index(point_start + vertex)?);
        }
        append_points(&mut self.points, &primitive.positions, ctx)
    }

    fn write(self, prim: &mut Prim) {
        prim.attribute("points", "point3f[]", Value::Vec3s(self.points));
        prim.attribute("faceVertexCounts", "int[]", Value::Ints(self.counts));
        prim.attribute("faceVertexIndices", "int[]", Value::Ints(self.indices));
        prim.uniform("subdivisionScheme", "token", Value::Token("none".into()));
    }
}

fn append_points(
    points: &mut Vec<[f32; 3]>,
    positions: &Positions,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    if let Positions::F32(positions) = positions {
        for chunk in positions.chunks(4096) {
            ctx.check_cancelled()?;
            points.extend_from_slice(chunk);
        }
        return Ok(());
    }
    if !matches!(positions, Positions::F64(_)) {
        ctx.warn_loss(
            "usd.position_encoding",
            "OpenUSD Mesh writes unsupported position encodings as point3f values",
        )?;
    }
    let limit = f64::from(f32::MAX);
    let mut check_precision = ctx.f32_position_precision_check();
    for row in 0..positions.len() {
        checkpoint(row, ctx)?;
        let source = positions.get_f64(row);
        let point = source.map(|value| value.clamp(-limit, limit) as f32);
        if check_precision && point.map(f64::from) != source {
            ctx.warn_loss(
                "usd.position_precision",
                "OpenUSD Mesh point3f values cannot exactly represent the source coordinates",
            )?;
            check_precision = false;
        }
        points.push(point);
    }
    Ok(())
}

fn face_sizes(primitive: &Primitive) -> impl Iterator<Item = usize> + '_ {
    let sizes = primitive.polygon_face_sizes.as_deref().unwrap_or_default();
    (0..primitive.face_count()).map(|face| match primitive.topology {
        TopologyKind::Polygons => sizes[face] as usize,
        _ => 3,
    })
}

fn supported_tangents(primitive: &Primitive) -> Option<&TangentAttribute> {
    primitive.tangents.as_ref().filter(|tangent| {
        matches!(
            tangent.domain,
            AttributeDomain::Vertex | AttributeDomain::Corner
        )
    })
}

fn warn_primitive_losses(
    primitive: &Primitive,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    for (present, code, message) in [
        (
            (primitive.tangents.is_some() || primitive.bitangents.is_some())
                && supported_tangents(primitive).is_none(),
            "usd.tangent_frame",
            "OpenUSD requires vertex or corner tangents to represent the authored tangent frame",
        ),
        (
            primitive.smoothing_groups.is_some(),
            "usd.smoothing_groups",
            "the OpenUSD mesh profile omits smoothing groups",
        ),
        (
            primitive.colors.len() > 1,
            "usd.color_channel",
            "the OpenUSD mesh profile only preserves the first color channel",
        ),
        (
            !primitive.custom_attributes.is_empty(),
            "usd.custom_attribute",
            "the OpenUSD mesh profile omits custom primitive attributes",
        ),
        (
            primitive.bounds.is_some(),
            "usd.bounds",
            "the OpenUSD mesh profile omits authored per-primitive bounds",
        ),
        (
            !primitive.metadata.is_empty(),
            "usd.primitive_metadata",
            "the OpenUSD mesh profile omits per-primitive metadata",
        ),
    ] {
        if present {
            ctx.warn_loss(code, message)?;
        }
    }
    Ok(())
}

fn index(value: usize) -> Result<i32, ExportError> {
    i32::try_from(value).map_err(|_| {
        ExportError::invalid_data("OpenUSD mesh index or count exceeds signed 32 bits")
    })
}

fn checkpoint(row: usize, ctx: &ExportContext<'_>) -> Result<(), ExportError> {
    if row.is_multiple_of(4096) {
        ctx.check_cancelled()?;
    }
    Ok(())
}
