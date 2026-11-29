use baozi_core::{Primitive, Scene, TopologyKind};
use earcut::Earcut;

use super::float_scale::{binary_exponent, binary_parts, power_of_two};
use super::topology::{
    checked_vertex, checkpoint, collinear, finite_position, lower_strips_with_context,
    output_corner_count, replace_faces, validate_topology,
};
use super::vertex_map::Rows;
use crate::{PassContext, PostProcessError, PostProcessPass};

// Earcut 0.4 uses 31 bits to encode each source vertex index.
pub(super) const MAX_POLYGON_CORNERS: usize = (i32::MAX as usize) + 1;

/// Converts polygon faces, triangle strips, and triangle fans into triangle lists.
#[derive(Debug, Clone, Copy, Default)]
pub struct Triangulate;

impl Triangulate {
    /// Triangulates polygon faces while preserving native strip and fan topologies.
    pub fn polygons(scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        triangulate_scene(scene, ctx, true)
    }
}

impl PostProcessPass for Triangulate {
    fn name(&self) -> &'static str {
        "triangulate"
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        triangulate_scene(scene, ctx, false)
    }
}

fn triangulate_scene(
    scene: &mut Scene,
    ctx: &mut PassContext<'_>,
    polygons_only: bool,
) -> Result<(), PostProcessError> {
    ctx.check_cancelled()?;
    for mesh in &mut scene.meshes {
        ctx.check_cancelled()?;
        for primitive in &mut mesh.primitives {
            if !polygons_only || primitive.topology == TopologyKind::Polygons {
                triangulate_primitive(primitive, ctx)?;
            }
        }
    }
    Ok(())
}

/// Converts polygons, triangle strips, and triangle fans into indexed triangle lists.
/// Corner and face attributes follow the resulting triangles. Polygon faces without a usable
/// triangulation are dropped with a warning. Malformed rows and indices cause an error before
/// the primitive is modified. Other topologies are accepted as no-ops.
pub fn triangulate_primitive(
    p: &mut Primitive,
    ctx: &mut PassContext<'_>,
) -> Result<(), PostProcessError> {
    ctx.check_cancelled()?;
    match p.topology {
        TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
            return lower_strips_with_context(p, Some(ctx));
        }
        TopologyKind::Polygons => validate_topology(p, Some(ctx))?,
        _ => return Ok(()),
    }

    let mut corners = Vec::new();
    let mut faces = Vec::new();
    let mut scratch = Vec::new();
    let mut triangles = Vec::new();
    let mut earcut = Earcut::new();
    let mut start = 0;
    let mut skipped = 0;

    for (face, &size) in p.polygon_face_sizes.as_ref().unwrap().iter().enumerate() {
        checkpoint(Some(ctx), face)?;
        let size = size as usize;
        if size > MAX_POLYGON_CORNERS {
            return Err(PostProcessError::invalid(
                "polygon exceeds earcut's vertex limit",
            ));
        }
        let mut small_face = [[0.0; 3]; 4];
        let points = if size <= small_face.len() {
            &mut small_face[..size]
        } else {
            scratch.clear();
            scratch.try_reserve(size)?;
            scratch.resize(size, [0.0; 3]);
            scratch.as_mut_slice()
        };
        for (i, point) in points.iter_mut().enumerate() {
            checkpoint(Some(ctx), i)?;
            *point = finite_position(p, checked_vertex(p, start + i)?)?;
        }

        triangulate_face(points, &mut earcut, &mut triangles, ctx)?;
        skipped += usize::from(triangles.is_empty());
        corners.try_reserve(triangles.len())?;
        faces.try_reserve(triangles.len() / 3)?;
        for (i, triangle) in triangles.as_chunks::<3>().0.iter().enumerate() {
            checkpoint(Some(ctx), i)?;
            corners.extend(triangle.iter().map(|&corner| start + corner));
            faces.push(face);
        }
        start += size;
    }

    replace_faces(
        p,
        TopologyKind::Triangles,
        None,
        &corners,
        Rows::Mapped(&faces),
        Some(ctx),
    )?;
    if skipped != 0 {
        ctx.warn(
            Triangulate.name(),
            format!("skipped {skipped} polygons without a usable triangulation"),
        );
    }
    Ok(())
}

pub(super) fn triangulate_face(
    points: &mut [[f64; 3]],
    earcut: &mut Earcut<f64>,
    triangles: &mut Vec<usize>,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    triangles.clear();
    if let &[a, b, c] = &*points {
        if !collinear(a, b, c) {
            triangles.try_reserve(3)?;
            triangles.extend([0, 1, 2]);
        }
        return Ok(());
    }
    let Some((axis, signed_area, area_terms)) = newell_projection(points, ctx)? else {
        return Ok(());
    };
    let projected = |i: usize| project(points[i], axis);
    let turn = |a, b, c| orient(projected(a), projected(b), projected(c));
    let sign = signed_area.signum();
    if points.len() == 4 {
        let turns =
            [0, 1, 2, 3].map(|corner| turn((corner + 3) % 4, corner, (corner + 1) % 4) * sign);
        let start = match turns.iter().filter(|&&area| area > 0.0).count() {
            4 => Some(0),
            3 => turns.iter().position(|&area| area < 0.0).filter(|&reflex| {
                let second = turn(reflex, (reflex + 2) % 4, (reflex + 3) % 4) * sign;
                let covered = turns[(reflex + 1) % 4] + second;
                second > 0.0 && covers_ring(covered, signed_area, area_terms, 4)
            }),
            _ => None,
        };
        if let Some(start) = start {
            let [first, next, opposite, previous] = [0, 1, 2, 3].map(|offset| (start + offset) % 4);
            triangles.try_reserve(6)?;
            triangles.extend([first, next, opposite, first, opposite, previous]);
            return Ok(());
        }
    }

    triangles.try_reserve(output_corner_count(points.len(), 3)?)?;
    ctx.check_cancelled()?;
    earcut.earcut((0..points.len()).map(projected), &[], triangles);
    ctx.check_cancelled()?;

    let mut written = 0;
    let mut covered_area = 0.0;
    for i in (0..triangles.len()).step_by(3) {
        checkpoint(Some(ctx), i / 3)?;
        let [a, b, c] = [triangles[i], triangles[i + 1], triangles[i + 2]];
        let area = turn(a, b, c);
        if area == 0.0 {
            continue;
        }
        let triangle = if area * sign < 0.0 {
            [a, c, b]
        } else {
            [a, b, c]
        };
        triangles[written..written + 3].copy_from_slice(&triangle);
        written += 3;
        covered_area += area.abs();
    }
    // Reject partial triangulations when projected triangle coverage disagrees with the ring.
    if covers_ring(covered_area, signed_area, area_terms, points.len()) {
        triangles.truncate(written);
    } else {
        triangles.clear();
    }
    Ok(())
}

fn covers_ring(covered: f64, signed_area: f64, area_terms: f64, corners: usize) -> bool {
    let rounding = (area_terms + covered) * (corners as f64 * 8.0 * f64::EPSILON);
    (covered - signed_area.abs()).abs() <= rounding
}

fn newell_projection(
    points: &mut [[f64; 3]],
    ctx: &PassContext<'_>,
) -> Result<Option<(usize, f64, f64)>, PostProcessError> {
    let origin = points[0];
    let mut extent = [0.0_f64; 3];
    for (i, point) in points.iter().enumerate() {
        checkpoint(Some(ctx), i)?;
        for axis in 0..3 {
            extent[axis] = extent[axis].max((point[axis] - origin[axis]).abs());
        }
    }
    // Power-of-two normalization keeps Newell products representable across scales.
    let halve = extent.map(f64::is_infinite);
    let prescale = halve.map(|halve| if halve { 0.5 } else { 1.0 });
    let exponents = extent.map(|value| match value {
        0.0 => 0,
        f64::INFINITY => 1023,
        _ => binary_exponent(value),
    });
    let scales = exponents.map(power_of_two);
    let normalize = |point: [f64; 3]| {
        std::array::from_fn(|axis| {
            (point[axis] * prescale[axis] - origin[axis] * prescale[axis]) / scales[axis]
        })
    };
    let mut previous = normalize(points[points.len() - 1]);
    let mut normal = [0.0; 3];
    let mut area_terms = [0.0; 3];
    for (i, point) in points.iter_mut().enumerate() {
        checkpoint(Some(ctx), i)?;
        *point = normalize(*point);
        // The cyclic cross sum is Newell's normal in the translated coordinates.
        for axis in 0..3 {
            let [a, b] = project(previous, axis);
            let [c, d] = project(*point, axis);
            normal[axis] += a * d - b * c;
            area_terms[axis] += (a * d).abs() + (b * c).abs();
        }
        previous = *point;
    }

    let axis_exponents =
        std::array::from_fn::<_, 3, _>(|axis| exponents[axis] + i32::from(halve[axis]));
    // Compare the physical normal components by their exponents and positive significands.
    let axis = (0..3)
        .filter(|&axis| normal[axis] != 0.0)
        .max_by_key(|&axis| {
            let (fraction, exponent) = binary_parts(normal[axis].abs());
            let exponent =
                exponent + axis_exponents[(axis + 1) % 3] + axis_exponents[(axis + 2) % 3];
            (exponent, fraction.to_bits())
        });
    Ok(axis.map(|axis| (axis, normal[axis], area_terms[axis])))
}

fn project(point: [f64; 3], axis: usize) -> [f64; 2] {
    [point[(axis + 1) % 3], point[(axis + 2) % 3]]
}

fn orient([ax, ay]: [f64; 2], [bx, by]: [f64; 2], [cx, cy]: [f64; 2]) -> f64 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}
