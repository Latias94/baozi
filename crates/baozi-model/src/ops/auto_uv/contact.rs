use crate::mesh::VertId;

use super::charts::Projection;
use super::orient_robust;
use super::surface::Surface;

#[derive(Clone, Copy)]
pub(super) struct ProjectedTriangle {
    pub(super) index: usize,
    pub(super) points: Projection,
    pub(super) vertices: [VertId; 3],
}

impl ProjectedTriangle {
    pub(super) fn new(surface: &Surface, index: usize, points: Projection, flipped: bool) -> Self {
        let mut triangle = Self {
            index,
            points,
            vertices: surface.triangles[index].vertices,
        };
        if flipped {
            triangle.points.swap(1, 2);
            triangle.vertices.swap(1, 2);
        }
        triangle
    }
}

/// Allows exactly the shared vertices and paired edges of the delivered surface.
pub(super) fn conflicts(surface: &Surface, a: ProjectedTriangle, b: ProjectedTriangle) -> bool {
    if a.vertices.iter().all(|vertex| b.vertices.contains(vertex)) {
        return true;
    }
    for (a, b) in [(a, b), (b, a)] {
        if let Some((side, on_line)) = separating_edge(a.points, b.points) {
            if on_line == 0 {
                return false;
            }
            return invalid_contact(surface, a, b, side, on_line);
        }
    }
    true
}

pub(super) fn interiors_overlap(a: Projection, b: Projection) -> bool {
    separating_edge(a, b).is_none() && separating_edge(b, a).is_none()
}

// Both triangles wind counterclockwise. Any common point on an exterior
// separating line must belong to the first triangle's edge on that line.
fn separating_edge(a: Projection, b: Projection) -> Option<(usize, u8)> {
    'edges: for i in 0..3 {
        let mut on_line = 0;
        for (j, point) in b.into_iter().enumerate() {
            let side = orient_robust(a[i], a[(i + 1) % 3], point);
            if side > 0.0 || !side.is_finite() {
                continue 'edges;
            }
            if side == 0.0 {
                on_line |= 1 << j;
            }
        }
        return Some((i, on_line));
    }
    None
}

fn invalid_contact(
    surface: &Surface,
    a: ProjectedTriangle,
    b: ProjectedTriangle,
    side: usize,
    on_line: u8,
) -> bool {
    let [start, end] = [a.points[side], a.points[(side + 1) % 3]];
    let axis = usize::from(start[0] == end[0]);
    let mut b_min = f64::INFINITY;
    let mut b_max = f64::NEG_INFINITY;
    for (i, point) in b.points.into_iter().enumerate() {
        if on_line & (1 << i) != 0 {
            b_min = b_min.min(point[axis]);
            b_max = b_max.max(point[axis]);
        }
    }
    let a_min = start[axis].min(end[axis]);
    let a_max = start[axis].max(end[axis]);
    let lo = a_min.max(b_min);
    let hi = a_max.min(b_max);
    if lo > hi {
        return false;
    }
    let at = |point: [f64; 2], vertex: VertId| {
        b.points
            .into_iter()
            .zip(b.vertices)
            .any(|(other, other_vertex)| point == other && vertex == other_vertex)
    };
    let ends = [a.vertices[side], a.vertices[(side + 1) % 3]];
    if lo == hi {
        return !(start[axis] == lo && at(start, ends[0]) || end[axis] == lo && at(end, ends[1]));
    }
    a_min != b_min
        || a_max != b_max
        || !at(start, ends[0])
        || !at(end, ends[1])
        || !surface.neighbors[a.index]
            .iter()
            .flatten()
            .any(|neighbor| neighbor.triangle == b.index)
}
