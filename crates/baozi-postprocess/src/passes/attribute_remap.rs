use baozi_core::{
    AttributeDomain, ColorChannel, CustomAttribute, CustomAttributeData, Primitive,
    TangentAttribute, TexcoordChannel, TexcoordValues, TypedAttribute,
};

use super::topology::{CHECK_INTERVAL, checked_count, checkpoint, validate_topology};
use super::vertex_map::{Rows, reserved};
use crate::{PassContext, PostProcessError};

pub(super) struct RemapCounts {
    pub(super) corners: usize,
    // Face rows are reused when the face order is unchanged.
    pub(super) faces: Option<usize>,
}

// Measure retained attribute buffers or estimate the patch required for a topology change.
pub(super) fn corner_face_buffer_bytes(
    primitive: &Primitive,
    remap: Option<RemapCounts>,
    ctx: &PassContext<'_>,
) -> Result<usize, PostProcessError> {
    let mut bytes = 0usize;
    let mut add =
        |domain, lanes: usize, capacity, element_bytes: usize, descriptor_bytes: usize| {
            let elements = match (domain, &remap) {
                (AttributeDomain::Vertex, _) => return,
                (AttributeDomain::Corner, Some(remap)) => remap.corners.saturating_mul(lanes),
                (AttributeDomain::Face, Some(remap)) => {
                    let Some(faces) = remap.faces else { return };
                    faces.saturating_mul(lanes)
                }
                (_, None) => capacity,
                _ => return,
            };
            bytes = bytes.saturating_add(elements.saturating_mul(element_bytes));
            if remap.is_some() {
                // Patch vectors may grow while their previous storage is still live.
                bytes = bytes.saturating_add(4 * descriptor_bytes);
            }
        };
    for attr in [&primitive.normals, &primitive.bitangents]
        .into_iter()
        .flatten()
    {
        add(
            attr.domain,
            1,
            attr.values.capacity(),
            size_of::<[f32; 3]>(),
            0,
        );
    }
    if let Some(attr) = &primitive.tangents {
        add(
            attr.domain,
            1,
            attr.values.capacity(),
            size_of::<[f32; 4]>(),
            0,
        );
    }
    if let Some(groups) = &primitive.smoothing_groups {
        add(
            AttributeDomain::Face,
            1,
            groups.capacity(),
            size_of::<u32>(),
            0,
        );
    }
    for (i, channel) in primitive.texcoords.iter().enumerate() {
        checkpoint(Some(ctx), i)?;
        let (capacity, stride) = match &channel.values {
            TexcoordValues::Vec2(values) => (values.capacity(), size_of::<[f32; 2]>()),
            TexcoordValues::Vec3(values) => (values.capacity(), size_of::<[f32; 3]>()),
            _ => return Err(PostProcessError::invalid("unsupported UV encoding")),
        };
        add(
            channel.domain,
            1,
            capacity,
            stride,
            size_of::<TexcoordChannel>(),
        );
    }
    for (i, channel) in primitive.colors.iter().enumerate() {
        checkpoint(Some(ctx), i)?;
        add(
            channel.domain,
            1,
            channel.values.capacity(),
            size_of::<[f32; 4]>(),
            size_of::<ColorChannel>(),
        );
    }
    for (i, attr) in primitive.custom_attributes.iter().enumerate() {
        checkpoint(Some(ctx), i)?;
        use CustomAttributeData::{F32, F64, I32, U32};
        let (capacity, stride) = match &attr.data {
            F32(values) => (values.capacity(), size_of::<f32>()),
            F64(values) => (values.capacity(), size_of::<f64>()),
            I32(values) => (values.capacity(), size_of::<i32>()),
            U32(values) => (values.capacity(), size_of::<u32>()),
            _ => {
                return Err(PostProcessError::invalid(
                    "unsupported custom attribute encoding",
                ));
            }
        };
        add(
            attr.domain,
            attr.lanes,
            capacity,
            stride,
            size_of::<CustomAttribute>(),
        );
    }
    Ok(bytes)
}

#[derive(Clone, Copy, Default)]
struct Selection<'a> {
    rows: Option<Rows<'a>>,
    source_len: Option<usize>,
}

impl<'a> Selection<'a> {
    fn gather(rows: Rows<'a>, source_len: usize) -> Self {
        Self {
            rows: Some(rows),
            source_len: Some(source_len),
        }
    }

    fn checked(
        rows: Rows<'a>,
        source_len: usize,
        ctx: Option<&PassContext<'_>>,
    ) -> Result<Self, PostProcessError> {
        let identity = rows.check(source_len, ctx)?;
        Ok(Self {
            rows: (!identity).then_some(rows),
            source_len: Some(source_len),
        })
    }

    fn project<T: Copy, U>(
        self,
        values: &[T],
        width: usize,
        ctx: Option<&PassContext<'_>>,
        build: impl FnOnce(Vec<T>) -> U,
    ) -> Result<Option<U>, PostProcessError> {
        if let Some(source_len) = self.source_len
            && (width == 0 || source_len.checked_mul(width) != Some(values.len()))
        {
            return Err(PostProcessError::invalid(
                "attribute length does not match its domain",
            ));
        }
        self.rows
            .map(|rows| Ok(build(gather_lanes(values, rows, width, ctx)?)))
            .transpose()
    }
}

/// Replaces corner and face attribute rows, including smoothing groups, in the supplied order.
/// This edits attributes only. Update the index stream and topology to match, or use
/// [`crate::util::topology::replace_faces`] to update connectivity and attributes together.
///
/// Invalid rows, malformed attribute lengths, and cancellation return an error before the
/// destination attributes are modified.
pub fn replace_corner_face_attributes(
    primitive: &mut Primitive,
    corners: &[usize],
    faces: Rows<'_>,
    ctx: Option<&PassContext<'_>>,
) -> Result<(), PostProcessError> {
    validate_topology(primitive, ctx)?;
    let corners = Selection::checked(Rows::Mapped(corners), primitive.corner_count(), ctx)?;
    let faces = Selection::checked(faces, primitive.face_count(), ctx)?;
    let rows = |domain| match domain {
        AttributeDomain::Vertex => Ok(Selection::default()),
        AttributeDomain::Corner => Ok(corners),
        AttributeDomain::Face => Ok(faces),
        _ => Err(PostProcessError::invalid("unsupported attribute domain")),
    };
    let patch = project_attributes(primitive, rows, faces, Projection::Replace, ctx)?;
    checkpoint(ctx, 0)?;
    for (slot, values) in [
        (&mut primitive.normals, patch.normals),
        (&mut primitive.bitangents, patch.bitangents),
    ] {
        replace_optional(slot, values);
    }
    replace_optional(&mut primitive.tangents, patch.tangents);
    replace_optional(&mut primitive.smoothing_groups, patch.smoothing_groups);
    install_channels(
        &mut primitive.texcoords,
        patch.texcoords,
        |input| rows(input.domain).is_ok_and(|selection| selection.rows.is_some()),
        |target, update| target.values = update.values,
    );
    install_channels(
        &mut primitive.colors,
        patch.colors,
        |input| rows(input.domain).is_ok_and(|selection| selection.rows.is_some()),
        |target, update| target.values = update.values,
    );
    install_channels(
        &mut primitive.custom_attributes,
        patch.custom_attributes,
        |input| rows(input.domain).is_ok_and(|selection| selection.rows.is_some()),
        |target, update| target.data = update.data,
    );
    Ok(())
}

pub(super) fn rebuild_attributes<'a>(
    primitive: &Primitive,
    rows: impl Fn(AttributeDomain) -> Result<Rows<'a>, PostProcessError>,
    faces: Rows<'a>,
    promote: bool,
    ctx: Option<&PassContext<'_>>,
) -> Result<Primitive, PostProcessError> {
    project_attributes(
        primitive,
        |domain| rows(domain).map(|rows| Selection::gather(rows, primitive.domain_len(domain))),
        Selection::gather(faces, primitive.face_count()),
        Projection::Rebuild { promote },
        ctx,
    )
}

#[derive(Clone, Copy)]
enum Projection {
    Replace,
    Rebuild { promote: bool },
}

fn project_attributes<'a>(
    source: &Primitive,
    rows: impl Fn(AttributeDomain) -> Result<Selection<'a>, PostProcessError>,
    faces: Selection<'a>,
    mode: Projection,
    ctx: Option<&PassContext<'_>>,
) -> Result<Primitive, PostProcessError> {
    let rebuild = matches!(mode, Projection::Rebuild { .. });
    let domain = |source| match mode {
        Projection::Rebuild { promote: true } => AttributeDomain::Vertex,
        _ => source,
    };
    let name = |input: &Option<String>| if rebuild { input.clone() } else { None };
    let mut result = Primitive::default();
    for (input, output) in [
        (&source.normals, &mut result.normals),
        (&source.bitangents, &mut result.bitangents),
    ] {
        if let Some(input) = input {
            *output =
                rows(input.domain)?.project(&input.values, 1, ctx, |values| TypedAttribute {
                    domain: domain(input.domain),
                    values,
                })?;
        }
    }
    if let Some(input) = &source.tangents {
        result.tangents =
            rows(input.domain)?.project(&input.values, 1, ctx, |values| TangentAttribute {
                domain: domain(input.domain),
                basis: input.basis,
                values,
            })?;
    }
    if let Some(input) = &source.smoothing_groups {
        result.smoothing_groups = faces.project(input, 1, ctx, std::convert::identity)?;
    }
    result.texcoords = project_channels(&source.texcoords, rebuild, ctx, |input| {
        let rows = rows(input.domain)?;
        let values = match &input.values {
            TexcoordValues::Vec2(values) => rows.project(values, 1, ctx, TexcoordValues::Vec2)?,
            TexcoordValues::Vec3(values) => rows.project(values, 1, ctx, TexcoordValues::Vec3)?,
            _ => return Err(PostProcessError::invalid("unsupported UV encoding")),
        };
        Ok(values.map(|values| TexcoordChannel {
            name: name(&input.name),
            domain: domain(input.domain),
            values,
        }))
    })?;
    result.colors = project_channels(&source.colors, rebuild, ctx, |input| {
        rows(input.domain)?.project(&input.values, 1, ctx, |values| ColorChannel {
            name: name(&input.name),
            domain: domain(input.domain),
            color_space: input.color_space,
            values,
        })
    })?;
    result.custom_attributes =
        project_channels(&source.custom_attributes, rebuild, ctx, |input| {
            use CustomAttributeData::{F32, F64, I32, U32};
            let rows = rows(input.domain)?;
            let lanes = input.lanes;
            let data = match &input.data {
                F32(values) => rows.project(values, lanes, ctx, F32)?,
                F64(values) => rows.project(values, lanes, ctx, F64)?,
                I32(values) => rows.project(values, lanes, ctx, I32)?,
                U32(values) => rows.project(values, lanes, ctx, U32)?,
                _ => {
                    return Err(PostProcessError::invalid(
                        "unsupported custom attribute encoding",
                    ));
                }
            };
            Ok(data.map(|data| CustomAttribute {
                name: if rebuild {
                    input.name.clone()
                } else {
                    String::new()
                },
                domain: domain(input.domain),
                lanes,
                data,
            }))
        })?;
    Ok(result)
}

fn project_channels<T>(
    source: &[T],
    rebuild: bool,
    ctx: Option<&PassContext<'_>>,
    project: impl Fn(&T) -> Result<Option<T>, PostProcessError>,
) -> Result<Vec<T>, PostProcessError> {
    let mut output = reserved(if rebuild { source.len() } else { 0 })?;
    for (index, input) in source.iter().enumerate() {
        checkpoint(ctx, index)?;
        if let Some(channel) = project(input)? {
            output.try_reserve(1)?;
            output.push(channel);
        }
    }
    Ok(output)
}

fn install_channels<T>(
    target: &mut [T],
    patch: Vec<T>,
    changes: impl Fn(&T) -> bool,
    install: impl Fn(&mut T, T),
) {
    for (slot, update) in target.iter_mut().filter(|slot| changes(slot)).zip(patch) {
        install(slot, update);
    }
}

fn replace_optional<T>(target: &mut Option<T>, value: Option<T>) {
    if value.is_some() {
        *target = value;
    }
}

pub(super) fn gather<T: Copy>(
    values: &[T],
    rows: Rows<'_>,
    ctx: Option<&PassContext<'_>>,
) -> Result<Vec<T>, PostProcessError> {
    gather_lanes(values, rows, 1, ctx)
}

fn gather_lanes<T: Copy>(
    values: &[T],
    rows: Rows<'_>,
    width: usize,
    ctx: Option<&PassContext<'_>>,
) -> Result<Vec<T>, PostProcessError> {
    let mut output = reserved(checked_count(rows.checked_len()?, width)?)?;
    for (index, row) in rows.iter().enumerate() {
        checkpoint(ctx, index)?;
        let offset = row.checked_mul(width).ok_or_else(invalid_row)?;
        let row = values
            .get(offset..)
            .and_then(|tail| tail.get(..width))
            .ok_or_else(invalid_row)?;
        extend_row(&mut output, row, ctx)?;
    }
    Ok(output)
}

pub(super) fn extend_row<T: Copy>(
    output: &mut Vec<T>,
    row: &[T],
    ctx: Option<&PassContext<'_>>,
) -> Result<(), PostProcessError> {
    if row.len() <= CHECK_INTERVAL || ctx.is_none() {
        output.extend_from_slice(row);
    } else {
        for chunk in row.chunks(CHECK_INTERVAL) {
            checkpoint(ctx, 0)?;
            output.extend_from_slice(chunk);
        }
    }
    Ok(())
}

pub(super) fn invalid_row() -> PostProcessError {
    PostProcessError::invalid("attribute remap references an invalid source row")
}
