use std::cmp::Ordering::{self, Equal, Greater, Less};

use crate::error::ModelError;
use crate::math::Vec3D;
use crate::mesh::{VertId, non_manifold};
use crate::socket::Aabb64;

use super::predicates::{orient2, orient3};
use super::{Triangle, ValidationWork, extent_axis};

pub(super) fn check_intersections(
    triangles: &[Triangle],
    positions: &[Vec3D],
    bounds: Aabb64,
    work: &mut ValidationWork<'_>,
) -> Result<(), ModelError> {
    let axis = extent_axis(bounds);
    let count = triangles.len();
    work.ledger.charge_buffer(count, size_of::<usize>())?;
    work.charge_sort(count)?;
    let mut order: Vec<_> = (0..count).collect();
    order.sort_unstable_by(|&a, &b| {
        triangles[a].bounds.min[axis]
            .total_cmp(&triangles[b].bounds.min[axis])
            .then(a.cmp(&b))
    });
    for (index, &first) in order.iter().enumerate() {
        let a = &triangles[first];
        work.step(1)?;
        for &second in &order[index + 1..] {
            let b = &triangles[second];
            if b.bounds.min[axis] > a.bounds.max[axis] {
                break;
            }
            work.step(1)?;
            if (0..3)
                .all(|i| a.bounds.max[i] >= b.bounds.min[i] && b.bounds.max[i] >= a.bounds.min[i])
            {
                work.step(1)?;
                if intersects_outside_topology(
                    TrianglePoints::new(a, positions),
                    TrianglePoints::new(b, positions),
                ) {
                    return Err(non_manifold(format!(
                        "triangles of faces {} and {} intersect outside their shared topology",
                        a.face.0, b.face.0,
                    )));
                }
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Vertex {
    id: VertId,
    point: Vec3D,
}

#[derive(Clone, Copy)]
struct TrianglePoints {
    vertices: [Vertex; 3],
    projection: usize,
}

impl TrianglePoints {
    fn new(triangle: &Triangle, positions: &[Vec3D]) -> Self {
        Self {
            vertices: triangle.vertices.map(|id| Vertex {
                id,
                point: positions[id.0 as usize],
            }),
            projection: triangle.projection,
        }
    }

    fn edges(self) -> [[Vertex; 2]; 3] {
        let [a, b, c] = self.vertices;
        [[a, b], [b, c], [c, a]]
    }

    fn has(self, vertex: Vertex) -> bool {
        self.vertices.iter().any(|other| other.id == vertex.id)
    }

    fn contains_projected(self, point: Vec3D) -> bool {
        let signs = self
            .edges()
            .map(|[a, b]| orient2([a.point, b.point, point], self.projection));
        same_side_or_on(signs)
    }
}

fn intersects_outside_topology(a: TrianglePoints, b: TrianglePoints) -> bool {
    let shared = a.vertices.iter().filter(|&&vertex| b.has(vertex)).count();
    if shared == 3 {
        return true;
    }
    let a_plane = a.vertices.map(|vertex| vertex.point);
    let b_plane = b.vertices.map(|vertex| vertex.point);
    let a_sides = a_plane.map(|point| orient3(b_plane, point));
    let b_sides = b_plane.map(|point| orient3(a_plane, point));
    if strictly_one_side(a_sides) || strictly_one_side(b_sides) {
        return false;
    }
    // Distinct planes through a shared edge meet only along its line. Each
    // nondegenerate triangle meets that line in exactly the shared segment.
    if shared == 2 && a_sides != [Equal; 3] {
        return false;
    }
    edges_intersect(a, b, a_sides) || edges_intersect(b, a, b_sides)
}

fn edges_intersect(a: TrianglePoints, b: TrianglePoints, sides: [Ordering; 3]) -> bool {
    a.edges()
        .into_iter()
        .enumerate()
        .any(|(index, [start, end])| {
            let [first, second] = [sides[index], sides[(index + 1) % 3]];
            if first == Equal && second == Equal {
                [start, end]
                    .into_iter()
                    .any(|v| !b.has(v) && b.contains_projected(v.point))
                    || b.edges()
                        .into_iter()
                        .any(|edge| projected_edges_intersect([start, end], edge, b.projection))
            } else if first == Equal {
                !b.has(start) && b.contains_projected(start.point)
            } else if second == Equal {
                !b.has(end) && b.contains_projected(end.point)
            } else if first != second {
                // The line's plane crossing lies in the triangle exactly when the
                // three edge tetrahedra have compatible signs (including boundary hits).
                same_side_or_on(b.edges().map(|[left, right]| {
                    orient3([start.point, end.point, left.point], right.point)
                }))
            } else {
                false
            }
        })
}

fn projected_edges_intersect([a, b]: [Vertex; 2], [c, d]: [Vertex; 2], axis: usize) -> bool {
    let [ac, ad] = [c, d].map(|v| orient2([a.point, b.point, v.point], axis));
    let [ca, cb] = [a, b].map(|v| orient2([c.point, d.point, v.point], axis));
    opposite(ac, ad) && opposite(ca, cb)
        || ac == Equal && unshared_on_segment(c, a, b, axis)
        || ad == Equal && unshared_on_segment(d, a, b, axis)
        || ca == Equal && unshared_on_segment(a, c, d, axis)
        || cb == Equal && unshared_on_segment(b, c, d, axis)
}

fn unshared_on_segment(v: Vertex, a: Vertex, b: Vertex, axis: usize) -> bool {
    v.id != a.id
        && v.id != b.id
        && (0..3).filter(|&i| i != axis).all(|i| {
            (a.point[i].min(b.point[i])..=a.point[i].max(b.point[i])).contains(&v.point[i])
        })
}

fn opposite(a: Ordering, b: Ordering) -> bool {
    matches!((a, b), (Less, Greater) | (Greater, Less))
}

fn strictly_one_side(signs: [Ordering; 3]) -> bool {
    signs == [Greater; 3] || signs == [Less; 3]
}

fn same_side_or_on(signs: [Ordering; 3]) -> bool {
    !signs.contains(&Greater) || !signs.contains(&Less)
}
