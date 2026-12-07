use std::cmp::Ordering::{self, Equal, Greater, Less};

use crate::error::ModelError;
use crate::math::Vec3D;
use crate::mesh::PolyMesh;

use super::Trajectory;

const TRIANGLES: [[usize; 3]; 2] = [[0, 1, 2], [3, 4, 5]];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Predicate {
    Volume([usize; 4]),
    Area([usize; 3], usize),
    Difference([usize; 2], usize),
}

impl Predicate {
    pub(super) fn at_end(self, points: &[Vec3D; 6]) -> Ordering {
        match self {
            Self::Volume([a, b, c, d]) => {
                PolyMesh::sweep_orientation([points[a], points[b], points[c]], points[d])
            }
            Self::Area(ids, axis) => PolyMesh::projected_orientation(ids.map(|i| points[i]), axis),
            Self::Difference([a, b], axis) => points[a][axis]
                .partial_cmp(&points[b][axis])
                .expect("finite coordinates"),
        }
    }
}

type Signs<'a> = dyn FnMut(Predicate) -> Result<Ordering, ModelError> + 'a;

pub(super) struct Contact {
    mates: [Option<usize>; 6],
    shared: usize,
}

impl Contact {
    pub(super) fn new(vertices: &[Trajectory; 6]) -> Self {
        let mates = std::array::from_fn(|i| {
            let other = usize::from(i < 3);
            TRIANGLES[other]
                .into_iter()
                .find(|&j| vertices[i] == vertices[j])
        });
        Self {
            shared: mates[..3].iter().flatten().count(),
            mates,
        }
    }

    pub(super) fn intersects(&self, sign: &mut Signs<'_>) -> Result<bool, ModelError> {
        if self.shared == 3 {
            return Ok(true);
        }
        let [a, b] = TRIANGLES;
        let a_sides = plane_sides(a, b, sign)?;
        if strictly_one_side(a_sides) {
            return Ok(false);
        }
        let b_sides = plane_sides(b, a, sign)?;
        if strictly_one_side(b_sides) {
            return Ok(false);
        }
        if self.shared == 2 && a_sides != [Equal; 3] && b_sides != [Equal; 3] {
            // Distinct planes of nondegenerate triangles sharing an edge meet
            // along that edge's line, which each triangle clips to the edge.
            return Ok(false);
        }

        let b_projection = projection(b, sign)?;
        if let Some(axis) = b_projection
            && self.edges_against_triangle(a, a_sides, b, axis, sign)?
        {
            return Ok(true);
        }
        if let Some(axis) = projection(a, sign)? {
            return self.edges_against_triangle(b, b_sides, a, axis, sign);
        }
        if b_projection.is_none() {
            // At a collapse, the triangle's three edges still cover its
            // convex hull, including the case of a single point.
            for edge_a in edges(a) {
                for edge_b in edges(b) {
                    if self.spatial_edges(edge_a, edge_b, sign)? {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn edges_against_triangle(
        &self,
        triangle: [usize; 3],
        [a, b, c]: [Ordering; 3],
        plane: [usize; 3],
        axis: usize,
        sign: &mut Signs<'_>,
    ) -> Result<bool, ModelError> {
        for (point, side) in triangle.into_iter().zip([a, b, c]) {
            if side == Equal && self.mates[point].is_none() && contains(plane, point, axis, sign)? {
                return Ok(true);
            }
        }
        for ([u, v], [first, second]) in edges(triangle).into_iter().zip([[a, b], [b, c], [c, a]]) {
            if opposite(first, second) {
                // Orient the crossing line against the three edges of the
                // triangle. Compatible signs put the plane hit in the face.
                let [[p, q], [r, s], [t, w]] = edges(plane);
                if same_side_or_on([
                    sign(Predicate::Volume([u, v, p, q]))?,
                    sign(Predicate::Volume([u, v, r, s]))?,
                    sign(Predicate::Volume([u, v, t, w]))?,
                ]) {
                    return Ok(true);
                }
            } else if first == Equal && second == Equal {
                for edge in edges(plane) {
                    if self.projected_edges([u, v], edge, axis, sign)? {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn projected_edges(
        &self,
        [a, b]: [usize; 2],
        [c, d]: [usize; 2],
        axis: usize,
        sign: &mut Signs<'_>,
    ) -> Result<bool, ModelError> {
        let sides = edge_sides([a, b], [c, d], axis, sign)?;
        if proper_crossing(sides) {
            return Ok(true);
        }
        for ((point, edge), side) in endpoints([a, b], [c, d]).into_iter().zip(sides) {
            if side == Equal && self.unshared_between(point, edge, Some(axis), sign)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn spatial_edges(
        &self,
        [a, b]: [usize; 2],
        [c, d]: [usize; 2],
        sign: &mut Signs<'_>,
    ) -> Result<bool, ModelError> {
        if sign(Predicate::Volume([a, b, c, d]))? != Equal {
            return Ok(false);
        }
        // Proper crossings project properly on at least one coordinate plane.
        let mut collinear = [true; 4];
        for axis in 0..3 {
            let sides = edge_sides([a, b], [c, d], axis, sign)?;
            if proper_crossing(sides) {
                return Ok(true);
            }
            for (all_zero, side) in collinear.iter_mut().zip(sides) {
                *all_zero &= side == Equal;
            }
        }
        for ((point, edge), on_line) in endpoints([a, b], [c, d]).into_iter().zip(collinear) {
            if on_line && self.unshared_between(point, edge, None, sign)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn unshared_between(
        &self,
        point: usize,
        [a, b]: [usize; 2],
        dropped_axis: Option<usize>,
        sign: &mut Signs<'_>,
    ) -> Result<bool, ModelError> {
        if self.mates[point].is_some_and(|mate| mate == a || mate == b) {
            return Ok(false);
        }
        for axis in (0..3).filter(|&axis| Some(axis) != dropped_axis) {
            let pa = sign(Predicate::Difference([point, a], axis))?;
            if pa != Equal && pa == sign(Predicate::Difference([point, b], axis))? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn edges([a, b, c]: [usize; 3]) -> [[usize; 2]; 3] {
    [[a, b], [b, c], [c, a]]
}

fn endpoints([a, b]: [usize; 2], [c, d]: [usize; 2]) -> [(usize, [usize; 2]); 4] {
    [(c, [a, b]), (d, [a, b]), (a, [c, d]), (b, [c, d])]
}

fn plane_sides(
    [a, b, c]: [usize; 3],
    [u, v, w]: [usize; 3],
    sign: &mut Signs<'_>,
) -> Result<[Ordering; 3], ModelError> {
    Ok([
        sign(Predicate::Volume([u, v, w, a]))?,
        sign(Predicate::Volume([u, v, w, b]))?,
        sign(Predicate::Volume([u, v, w, c]))?,
    ])
}

fn projection(points: [usize; 3], sign: &mut Signs<'_>) -> Result<Option<usize>, ModelError> {
    for axis in 0..3 {
        if sign(Predicate::Area(points, axis))? != Equal {
            return Ok(Some(axis));
        }
    }
    Ok(None)
}

fn contains(
    [a, b, c]: [usize; 3],
    point: usize,
    axis: usize,
    sign: &mut Signs<'_>,
) -> Result<bool, ModelError> {
    Ok(same_side_or_on([
        sign(Predicate::Area([a, b, point], axis))?,
        sign(Predicate::Area([b, c, point], axis))?,
        sign(Predicate::Area([c, a, point], axis))?,
    ]))
}

fn edge_sides(
    [a, b]: [usize; 2],
    [c, d]: [usize; 2],
    axis: usize,
    sign: &mut Signs<'_>,
) -> Result<[Ordering; 4], ModelError> {
    Ok([
        sign(Predicate::Area([a, b, c], axis))?,
        sign(Predicate::Area([a, b, d], axis))?,
        sign(Predicate::Area([c, d, a], axis))?,
        sign(Predicate::Area([c, d, b], axis))?,
    ])
}

fn strictly_one_side(signs: [Ordering; 3]) -> bool {
    signs == [Less; 3] || signs == [Greater; 3]
}

fn same_side_or_on(signs: [Ordering; 3]) -> bool {
    !signs.contains(&Less) || !signs.contains(&Greater)
}

fn proper_crossing([a, b, c, d]: [Ordering; 4]) -> bool {
    opposite(a, b) && opposite(c, d)
}

fn opposite(a: Ordering, b: Ordering) -> bool {
    a != Equal && b == a.reverse()
}
