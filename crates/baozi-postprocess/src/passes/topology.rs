use baozi_core::{AttributeDomain, CustomAttributeData, Primitive, TexcoordValues, TopologyKind};

use crate::{PassContext, PostProcessError};

pub(super) use checked_count as output_corner_count;

pub(super) const CHECK_INTERVAL: usize = 4096;

pub(super) fn checkpoint(
    ctx: Option<&PassContext<'_>>,
    index: usize,
) -> Result<(), PostProcessError> {
    if let Some(ctx) = ctx.filter(|_| index.is_multiple_of(CHECK_INTERVAL)) {
        ctx.check_cancelled()?;
    }
    Ok(())
}

/// Reorders, duplicates, or removes corner and face attributes using output-to-source maps.
/// Call with the source topology and index stream still in place.
pub(crate) fn remap_corners_and_faces(
    p: &mut Primitive,
    corners: &[usize],
    faces: &[usize],
) -> Result<(), PostProcessError> {
    remap(p, corners, faces, None)
}

fn remap(
    p: &mut Primitive,
    corners: &[usize],
    faces: &[usize],
    ctx: Option<&PassContext<'_>>,
) -> Result<(), PostProcessError> {
    let corners = Remap::new(corners, p.corner_count(), ctx)?;
    let faces = Remap::new(faces, p.face_count(), ctx)?;
    let mapping = |domain| match domain {
        AttributeDomain::Vertex => None,
        AttributeDomain::Corner => Some(&corners),
        AttributeDomain::Face => Some(&faces),
    };

    // Stage the affected buffers so a failed allocation or invalid map leaves the primitive intact.
    let mut directions = [None, None];
    for (output, attribute) in directions.iter_mut().zip([&p.normals, &p.bitangents]) {
        if let Some(a) = attribute {
            *output = gather(mapping(a.domain), &a.values, 1, ctx)?;
        }
    }
    let tangents = match &p.tangents {
        Some(a) => gather(mapping(a.domain), &a.values, 1, ctx)?,
        None => None,
    };
    let groups = match &p.smoothing_groups {
        Some(values) => gather(Some(&faces), values, 1, ctx)?,
        None => None,
    };
    let mut texcoords = Vec::new();
    texcoords.try_reserve_exact(p.texcoords.len())?;
    for (i, channel) in p.texcoords.iter().enumerate() {
        checkpoint(ctx, i)?;
        let map = mapping(channel.domain);
        texcoords.push(match &channel.values {
            TexcoordValues::Vec2(v) => gather(map, v, 1, ctx)?.map(TexcoordValues::Vec2),
            TexcoordValues::Vec3(v) => gather(map, v, 1, ctx)?.map(TexcoordValues::Vec3),
        });
    }
    let mut colors = Vec::new();
    colors.try_reserve_exact(p.colors.len())?;
    for (i, channel) in p.colors.iter().enumerate() {
        checkpoint(ctx, i)?;
        colors.push(gather(mapping(channel.domain), &channel.values, 1, ctx)?);
    }
    let mut custom = Vec::new();
    custom.try_reserve_exact(p.custom_attributes.len())?;
    for (i, attribute) in p.custom_attributes.iter().enumerate() {
        use CustomAttributeData::{F32, F64, I32, U32};

        checkpoint(ctx, i)?;
        let map = mapping(attribute.domain);
        let lanes = attribute.lanes;
        custom.push(match &attribute.data {
            F32(v) => gather(map, v, lanes, ctx)?.map(F32),
            F64(v) => gather(map, v, lanes, ctx)?.map(F64),
            I32(v) => gather(map, v, lanes, ctx)?.map(I32),
            U32(v) => gather(map, v, lanes, ctx)?.map(U32),
        });
    }

    checkpoint(ctx, 0)?;
    for (output, attribute) in directions
        .into_iter()
        .zip([&mut p.normals, &mut p.bitangents])
    {
        if let (Some(values), Some(attribute)) = (output, attribute) {
            attribute.values = values;
        }
    }
    if let (Some(values), Some(attribute)) = (tangents, &mut p.tangents) {
        attribute.values = values;
    }
    if let Some(groups) = groups {
        p.smoothing_groups = Some(groups);
    }
    for (channel, values) in p.texcoords.iter_mut().zip(texcoords) {
        if let Some(values) = values {
            channel.values = values;
        }
    }
    for (channel, values) in p.colors.iter_mut().zip(colors) {
        if let Some(values) = values {
            channel.values = values;
        }
    }
    for (attribute, data) in p.custom_attributes.iter_mut().zip(custom) {
        if let Some(data) = data {
            attribute.data = data;
        }
    }
    Ok(())
}

struct Remap<'a> {
    rows: &'a [usize],
    source_len: usize,
    identity: bool,
}

impl<'a> Remap<'a> {
    fn new(
        rows: &'a [usize],
        source_len: usize,
        ctx: Option<&PassContext<'_>>,
    ) -> Result<Self, PostProcessError> {
        let mut identity = rows.len() == source_len;
        for (i, &row) in rows.iter().enumerate() {
            checkpoint(ctx, i)?;
            if row >= source_len {
                return Err(PostProcessError::invalid(
                    "corner or face remap is out of bounds",
                ));
            }
            identity &= row == i;
        }
        Ok(Self {
            rows,
            source_len,
            identity,
        })
    }
}

fn gather<T: Copy>(
    map: Option<&Remap<'_>>,
    values: &[T],
    lanes: usize,
    ctx: Option<&PassContext<'_>>,
) -> Result<Option<Vec<T>>, PostProcessError> {
    let Some(map) = map else { return Ok(None) };
    if lanes == 0 || map.source_len.checked_mul(lanes) != Some(values.len()) {
        return Err(PostProcessError::invalid(
            "corner or face attribute length does not match its domain",
        ));
    }
    if map.identity {
        return Ok(None);
    }
    let mut output = Vec::new();
    output.try_reserve_exact(checked_count(map.rows.len(), lanes)?)?;
    for (i, &row) in map.rows.iter().enumerate() {
        checkpoint(ctx, i)?;
        let start = row * lanes;
        for chunk in values[start..start + lanes].chunks(CHECK_INTERVAL) {
            if lanes > CHECK_INTERVAL {
                checkpoint(ctx, 0)?;
            }
            output.extend_from_slice(chunk);
        }
    }
    Ok(Some(output))
}

/// Expands connected line and triangle streams into indexed lists.
#[allow(dead_code, reason = "context-free entry point for topology callers")]
pub(crate) fn lower_strips(p: &mut Primitive) -> Result<(), PostProcessError> {
    lower_strips_with_context(p, None)
}

pub(super) fn lower_strips_with_context(
    p: &mut Primitive,
    ctx: Option<&PassContext<'_>>,
) -> Result<(), PostProcessError> {
    let topology = list_topology(p.topology);
    if topology == p.topology {
        return Ok(());
    }
    validate_topology(p, ctx)?;
    let width = face_width(topology);
    let face_count = p.face_count();
    let corner_count = p.corner_count();
    let mut corners = Vec::new();
    corners.try_reserve_exact(output_corner_count(face_count, width)?)?;
    let mut faces = Vec::new();
    faces.try_reserve_exact(face_count)?;
    for face in 0..face_count {
        checkpoint(ctx, face)?;
        corners.extend_from_slice(&fixed_face_corners(p.topology, face, corner_count)[..width]);
        faces.push(face);
    }
    replace_faces(p, topology, None, &corners, &faces, ctx)
}

pub(super) fn list_topology(topology: TopologyKind) -> TopologyKind {
    match topology {
        TopologyKind::TriangleStrip | TopologyKind::TriangleFan => TopologyKind::Triangles,
        TopologyKind::LineStrip | TopologyKind::LineLoop => TopologyKind::Lines,
        other => other,
    }
}

pub(super) fn face_width(topology: TopologyKind) -> usize {
    match list_topology(topology) {
        TopologyKind::Points => 1,
        TopologyKind::Lines => 2,
        TopologyKind::Triangles => 3,
        _ => unreachable!("expected fixed-size faces"),
    }
}

pub(super) fn fixed_face_corners(
    topology: TopologyKind,
    face: usize,
    corners: usize,
) -> [usize; 3] {
    match topology {
        TopologyKind::Points => [face, 0, 0],
        TopologyKind::Lines => [2 * face, 2 * face + 1, 0],
        TopologyKind::LineStrip => [face, face + 1, 0],
        TopologyKind::LineLoop => [face, (face + 1) % corners, 0],
        TopologyKind::Triangles => [3 * face, 3 * face + 1, 3 * face + 2],
        TopologyKind::TriangleStrip if face.is_multiple_of(2) => [face, face + 1, face + 2],
        TopologyKind::TriangleStrip => [face + 1, face, face + 2],
        TopologyKind::TriangleFan => [0, face + 1, face + 2],
        TopologyKind::Polygons => unreachable!("expected fixed-size faces"),
    }
}

pub(super) fn checked_count(rows: usize, width: usize) -> Result<usize, PostProcessError> {
    rows.checked_mul(width)
        .ok_or_else(|| PostProcessError::invalid("output element count overflow"))
}

pub(super) fn replace_faces(
    p: &mut Primitive,
    topology: TopologyKind,
    sizes: Option<Vec<u32>>,
    corners: &[usize],
    faces: &[usize],
    ctx: Option<&PassContext<'_>>,
) -> Result<(), PostProcessError> {
    let mut indices = Vec::new();
    indices.try_reserve_exact(corners.len())?;
    for (i, &corner) in corners.iter().enumerate() {
        checkpoint(ctx, i)?;
        let vertex = checked_vertex(p, corner)?;
        indices.push(
            u32::try_from(vertex)
                .map_err(|_| PostProcessError::invalid("vertex index exceeds u32"))?,
        );
    }
    if ctx.is_some() {
        remap(p, corners, faces, ctx)?;
    } else {
        remap_corners_and_faces(p, corners, faces)?;
    }
    p.indices = Some(indices);
    p.topology = topology;
    p.polygon_face_sizes = sizes;
    Ok(())
}

pub(super) fn validate_topology(
    p: &Primitive,
    ctx: Option<&PassContext<'_>>,
) -> Result<(), PostProcessError> {
    let corners = p.corner_count();
    let invalid = || {
        PostProcessError::invalid(format!(
            "invalid {:?} topology for {corners} corners",
            p.topology
        ))
    };
    let valid = match (p.topology, &p.polygon_face_sizes) {
        (TopologyKind::Polygons, Some(sizes)) => {
            let mut total = 0usize;
            for (i, &size) in sizes.iter().enumerate() {
                checkpoint(ctx, i)?;
                total = total
                    .checked_add(size as usize)
                    .filter(|_| size >= 3)
                    .ok_or_else(invalid)?;
            }
            total == corners
        }
        (TopologyKind::Polygons, None) | (_, Some(_)) => false,
        (TopologyKind::Points, None) => true,
        (TopologyKind::Lines, None) => corners.is_multiple_of(2),
        (TopologyKind::Triangles, None) => corners.is_multiple_of(3),
        (topology, None) => corners == 0 || corners >= face_width(topology),
    };
    if valid { Ok(()) } else { Err(invalid()) }
}

pub(super) fn checked_vertex(p: &Primitive, corner: usize) -> Result<usize, PostProcessError> {
    if corner >= p.corner_count() {
        return Err(PostProcessError::invalid(format!(
            "corner {corner} is out of bounds"
        )));
    }
    let vertex = p.vertex_index(corner);
    if vertex >= p.positions.len() {
        return Err(PostProcessError::invalid(format!(
            "corner {corner} references out-of-bounds vertex {vertex}"
        )));
    }
    Ok(vertex)
}

pub(super) fn finite_position(p: &Primitive, vertex: usize) -> Result<[f64; 3], PostProcessError> {
    let position = p.positions.get_f64(vertex);
    if !position.into_iter().all(f64::is_finite) {
        return Err(PostProcessError::invalid(format!(
            "non-finite position at vertex {vertex}"
        )));
    }
    Ok(position)
}

pub(super) fn collinear(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> bool {
    // Retry from the other vertices in case a distant origin rounded away a short edge.
    collinear_from(a, b, c) && collinear_from(b, c, a) && collinear_from(c, a, b)
}

fn collinear_from(origin: [f64; 3], a: [f64; 3], b: [f64; 3]) -> bool {
    let mut u = std::array::from_fn::<_, 3, _>(|axis| a[axis] - origin[axis]);
    let mut v = std::array::from_fn::<_, 3, _>(|axis| b[axis] - origin[axis]);
    for axis in 0..3 {
        if !u[axis].is_finite() || !v[axis].is_finite() {
            u[axis] = a[axis] * 0.5 - origin[axis] * 0.5;
            v[axis] = b[axis] * 0.5 - origin[axis] * 0.5;
        }
    }
    [(1, 2), (2, 0), (0, 1)].into_iter().all(|(i, j)| {
        let (a, b, c, d) = (u[i], v[j], u[j], v[i]);
        if a == 0.0 || b == 0.0 {
            return c == 0.0 || d == 0.0;
        }
        c != 0.0 && d != 0.0 && a * b == c * d && scaled_product(a, b) == scaled_product(c, d)
    })
}

fn scaled_product(a: f64, b: f64) -> (i32, f64, f64) {
    // Compare the products that form a cross product before underflow or overflow.
    let (a, a_exp) = binary_parts(a);
    let (b, b_exp) = binary_parts(b);
    let product = a * b;
    let low = a.mul_add(b, -product);
    let exp = a_exp + b_exp;
    if product.abs() >= 2.0 {
        (exp + 1, product * 0.5, low * 0.5)
    } else {
        (exp, product, low)
    }
}

/// Splits a finite, nonzero value into a signed significand and a base-two exponent.
pub(super) fn binary_parts(mut value: f64) -> (f64, i32) {
    let shift = if value.is_subnormal() {
        value *= (1_u64 << 52) as f64;
        52
    } else {
        0
    };
    let bits = value.to_bits();
    let exponent_mask = 0x7ff_u64 << 52;
    let exponent = ((bits & exponent_mask) >> 52) as i32 - 1023 - shift;
    let significand = f64::from_bits((bits & !exponent_mask) | (1023_u64 << 52));
    (significand, exponent)
}
