use baozi_core::{Primitive, TopologyKind};

use super::attribute_remap::replace_corner_face_attributes;
use super::float_scale::binary_parts;
use super::vertex_map::{Rows, reserved};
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

/// Expands connected line and triangle streams into indexed lists.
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
    let mut corners = reserved(output_corner_count(face_count, width)?)?;
    for face in 0..face_count {
        checkpoint(ctx, face)?;
        corners.extend_from_slice(&fixed_face_corners(p.topology, face, corner_count)[..width]);
    }
    replace_faces(p, topology, None, &corners, Rows::range(0..face_count), ctx)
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
    faces: Rows<'_>,
    ctx: Option<&PassContext<'_>>,
) -> Result<(), PostProcessError> {
    let mut indices = reserved(corners.len())?;
    for (i, &corner) in corners.iter().enumerate() {
        checkpoint(ctx, i)?;
        let vertex = checked_vertex(p, corner)?;
        indices.push(
            u32::try_from(vertex)
                .map_err(|_| PostProcessError::invalid("vertex index exceeds u32"))?,
        );
    }
    replace_corner_face_attributes(p, corners, faces, ctx)?;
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
