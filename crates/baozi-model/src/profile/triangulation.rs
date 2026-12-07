use std::ops::Range;

use earcut::Earcut;

use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::ops::auto_uv::sort_chunks_polling;

use super::{
    MAX_TRIANGULATION_POINTS, Point, delta, dot2, poll_periodically, positive, turn,
    twice_signed_area,
};

pub(crate) fn triangulate_loops(
    points: &[Point],
    holes: &[usize],
) -> Result<Vec<[usize; 3]>, &'static str> {
    let mut scratch = TriangulationScratch::default();
    scratch.triangulate(points, holes, None, || Ok(()), |message| message)?;
    Ok(scratch.into_triangles())
}

pub(crate) fn triangulate_loops_with_control(
    points: &[Point],
    holes: &[usize],
    control: CsgControl<'_>,
    invalid: impl Fn(&'static str) -> ModelError,
) -> Result<Vec<[usize; 3]>, ModelError> {
    let mut scratch = TriangulationScratch::default();
    scratch.triangulate_with_control(points, holes, control, invalid)?;
    Ok(scratch.into_triangles())
}

/// Reusable Earcut and directed-edge validation buffers.
#[derive(Default)]
pub(crate) struct TriangulationScratch {
    earcut: Earcut<f64>,
    indices: Vec<usize>,
    authored_ring: Vec<usize>,
    simple_ring: Vec<usize>,
    boundaries: Vec<DirectedEdge>,
    oriented: OrientedTriangles,
    repair: EdgeRepair,
}

impl TriangulationScratch {
    pub(crate) fn triangulate_with_control(
        &mut self,
        points: &[Point],
        holes: &[usize],
        control: CsgControl<'_>,
        invalid: impl Fn(&'static str) -> ModelError,
    ) -> Result<&[[usize; 3]], ModelError> {
        self.triangulate(points, holes, None, || control.check(), invalid)?;
        Ok(&self.oriented.triangles)
    }

    pub(crate) fn triangulate_sampled_ring(
        &mut self,
        points: &[Point],
        authored: &[bool],
        control: CsgControl<'_>,
        invalid: impl Fn(&'static str) -> ModelError,
    ) -> Result<&[[usize; 3]], ModelError> {
        self.triangulate(points, &[], Some(authored), || control.check(), invalid)?;
        Ok(&self.oriented.triangles)
    }

    pub(crate) fn into_triangles(self) -> Vec<[usize; 3]> {
        self.oriented.triangles
    }

    fn triangulate<E>(
        &mut self,
        points: &[Point],
        holes: &[usize],
        authored: Option<&[bool]>,
        mut poll: impl FnMut() -> Result<(), E>,
        invalid: impl Fn(&'static str) -> E,
    ) -> Result<(), E> {
        poll()?;
        if points.len() > MAX_TRIANGULATION_POINTS {
            return Err(invalid("point count exceeds triangulation capacity"));
        }
        let ranges = || {
            std::iter::once(0)
                .chain(holes.iter().copied())
                .zip(holes.iter().copied().chain(std::iter::once(points.len())))
        };
        let mut expected = 0.0;
        for (start, end) in ranges() {
            expected += twice_signed_area(&points[start..end], &mut poll)?;
        }
        if !positive(expected) {
            return Err(invalid("projected polygon must have positive finite area"));
        }
        self.simple_ring.clear();
        let simplified = if holes.is_empty() && authored.is_some() {
            self.retain_corners(points, authored, &mut poll)?;
            self.simple_ring.len() < points.len()
        } else {
            false
        };
        poll()?;
        if simplified {
            self.earcut.earcut(
                self.simple_ring
                    .iter()
                    .map(|&i| delta(points[i], points[0])),
                &[],
                &mut self.indices,
            );
            for (i, index) in self.indices.iter_mut().enumerate() {
                poll_periodically(i, &mut poll)?;
                *index = self.simple_ring[*index];
            }
        } else {
            self.earcut.earcut(
                points.iter().map(|&point| delta(point, points[0])),
                holes,
                &mut self.indices,
            );
        }
        poll()?;
        let (triangles, remainder) = self.indices.as_chunks::<3>();
        if triangles.is_empty() || !remainder.is_empty() {
            return Err(invalid("no complete triangulation returned"));
        }
        // Every boundary edge has a unique source corner in increasing order.
        self.boundaries.clear();
        let edges =
            ranges().flat_map(|(start, end)| (start..end).zip((start + 1..end).chain([start])));
        for (i, edge) in edges.enumerate() {
            poll_periodically(i, &mut poll)?;
            self.boundaries.push(edge);
        }
        self.oriented
            .update(points, triangles, expected, &mut poll, &invalid)?;
        if simplified {
            let refined = self.repair.restore_ring(
                points.len(),
                &self.simple_ring,
                &self.oriented.triangles,
                &mut poll,
            )?;
            self.oriented
                .update(points, refined, expected, &mut poll, &invalid)?;
        }
        let directed = &self.oriented.directed;
        if any_edge(&self.boundaries, &mut poll, |edge| {
            !contains(directed, edge)
        })? || any_edge(directed, &mut poll, |(a, b)| {
            !contains(directed, (b, a)) && !contains(&self.boundaries, (a, b))
        })? {
            // Earcut can bridge aligned holes or omit collinear boundary
            // vertices. Restore those original vertices before validation.
            let refined = self.repair.refine(
                points,
                &self.oriented.triangles,
                directed,
                &self.boundaries,
                &mut poll,
            )?;
            self.oriented
                .update(points, refined, expected, &mut poll, &invalid)?;
        }
        let directed = &self.oriented.directed;
        for (i, &(a, b)) in self.boundaries.iter().enumerate() {
            poll_periodically(i, &mut poll)?;
            if !contains(directed, (a, b)) || contains(directed, (b, a)) {
                return Err(invalid(
                    "triangulation does not preserve a directed boundary edge",
                ));
            }
        }
        if any_edge(directed, &mut poll, |(a, b)| {
            !contains(&self.boundaries, (a, b)) && !contains(directed, (b, a))
        })? {
            return Err(invalid("triangulation contains an unpaired interior edge"));
        }
        poll()
    }

    fn retain_corners<E>(
        &mut self,
        points: &[Point],
        authored: Option<&[bool]>,
        poll: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<(), E> {
        self.authored_ring.clear();
        for index in 0..points.len() {
            poll_periodically(index, poll)?;
            // Inserted samples have known ancestry even when interpolation did
            // not produce an exactly collinear point in floating-point arithmetic.
            if authored.is_none_or(|mask| mask[index]) {
                self.authored_ring.push(index);
            }
        }
        let count = self.authored_ring.len();
        for (index, &corner) in self.authored_ring.iter().enumerate() {
            poll_periodically(index, poll)?;
            let a = points[self.authored_ring[(index + count - 1) % count]];
            let b = points[corner];
            let c = points[self.authored_ring[(index + 1) % count]];
            if turn(a, b, c) != 0.0 || dot2(delta(b, a), delta(c, b)) <= 0.0 {
                self.simple_ring.push(corner);
            }
        }
        Ok(())
    }
}

type DirectedEdge = (usize, usize);

fn contains(edges: &[DirectedEdge], edge: DirectedEdge) -> bool {
    edges.binary_search(&edge).is_ok()
}

fn any_edge<E>(
    edges: &[DirectedEdge],
    poll: &mut impl FnMut() -> Result<(), E>,
    predicate: impl Fn(DirectedEdge) -> bool,
) -> Result<bool, E> {
    for (i, &edge) in edges.iter().enumerate() {
        poll_periodically(i, poll)?;
        if predicate(edge) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Default)]
struct OrientedTriangles {
    triangles: Vec<[usize; 3]>,
    directed: Vec<DirectedEdge>,
    sort_scratch: Vec<DirectedEdge>,
}

impl OrientedTriangles {
    fn update<E>(
        &mut self,
        points: &[Point],
        triangles: &[[usize; 3]],
        expected: f64,
        poll: &mut impl FnMut() -> Result<(), E>,
        invalid: &impl Fn(&'static str) -> E,
    ) -> Result<(), E> {
        self.triangles.clear();
        self.directed.clear();
        let mut covered = 0.0;
        for (i, &[a, b, c]) in triangles.iter().enumerate() {
            poll_periodically(i, poll)?;
            let area = turn(points[a], points[b], points[c]);
            if !positive(area.abs()) {
                return Err(invalid("triangulation contains a degenerate triangle"));
            }
            let [a, b, c] = if area > 0.0 { [a, b, c] } else { [a, c, b] };
            self.directed.extend([(a, b), (b, c), (c, a)]);
            self.triangles.push([a, b, c]);
            covered += area.abs();
        }
        sort_chunks_polling(
            &mut self.directed,
            &mut self.sort_scratch,
            Ord::cmp,
            &mut *poll,
        )?;
        for (i, pair) in self.directed.windows(2).enumerate() {
            poll_periodically(i, poll)?;
            if pair[0] == pair[1] {
                return Err(invalid("a directed edge occurs in multiple triangles"));
            }
        }
        if !covered.is_finite() || (covered - expected).abs() > expected * 1e-8 {
            return Err(invalid("triangles do not cover the signed polygon area"));
        }
        Ok(())
    }
}

#[derive(Default)]
struct EdgeRepair {
    splits: Vec<(DirectedEdge, Range<usize>)>,
    middle: Vec<usize>,
    sort_scratch: Vec<usize>,
    pending: Vec<[usize; 3]>,
    refined: Vec<[usize; 3]>,
}

impl EdgeRepair {
    fn restore_ring<E>(
        &mut self,
        count: usize,
        ring: &[usize],
        triangles: &[[usize; 3]],
        poll: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<&[[usize; 3]], E> {
        self.splits.clear();
        self.middle.clear();
        for (a, b) in ring
            .iter()
            .copied()
            .zip(ring.iter().copied().cycle().skip(1))
        {
            let start = self.middle.len();
            let mut index = (a + 1) % count;
            while index != b {
                poll_periodically(self.middle.len(), poll)?;
                self.middle.push(index);
                index = (index + 1) % count;
            }
            if start != self.middle.len() {
                self.splits.push(((a, b), start..self.middle.len()));
            }
        }
        self.subdivide(triangles, poll)
    }

    fn refine<E>(
        &mut self,
        points: &[Point],
        triangles: &[[usize; 3]],
        directed: &[DirectedEdge],
        boundaries: &[DirectedEdge],
        poll: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<&[[usize; 3]], E> {
        self.splits.clear();
        self.middle.clear();
        for (i, &(a, b)) in directed.iter().enumerate() {
            poll_periodically(i, poll)?;
            if contains(directed, (b, a)) || contains(boundaries, (a, b)) {
                continue;
            }
            let [from, to] = [points[a], points[b]];
            let [dx, dy] = delta(to, from);
            let axis = usize::from(dy.abs() > dx.abs());
            let min = from[axis].min(to[axis]);
            let max = from[axis].max(to[axis]);
            let start = self.middle.len();
            for (index, &point) in points.iter().enumerate() {
                poll_periodically(index, poll)?;
                if min < point[axis] && point[axis] < max && turn(from, to, point) == 0.0 {
                    self.middle.push(index);
                }
            }
            let end = self.middle.len();
            if start == end {
                continue;
            }
            let middle = &mut self.middle[start..end];
            sort_chunks_polling(
                middle,
                &mut self.sort_scratch,
                |&left, &right| points[left][axis].total_cmp(&points[right][axis]),
                &mut *poll,
            )?;
            if from[axis] > to[axis] {
                middle.reverse();
            }
            self.splits.push(((a, b), start..end));
        }
        self.subdivide(triangles, poll)
    }

    fn subdivide<E>(
        &mut self,
        triangles: &[[usize; 3]],
        poll: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<&[[usize; 3]], E> {
        self.pending.clear();
        self.refined.clear();
        for &triangle in triangles {
            self.pending.push(triangle);
            while let Some(triangle) = self.pending.pop() {
                poll()?;
                if let Some((a, b, c, middle)) = (0..3).find_map(|i| {
                    let [a, b, c] = [triangle[i], triangle[(i + 1) % 3], triangle[(i + 2) % 3]];
                    let found = self
                        .splits
                        .binary_search_by_key(&(a, b), |(edge, _)| *edge)
                        .ok()?;
                    Some((a, b, c, &self.middle[self.splits[found].1.clone()]))
                }) {
                    let segments = std::iter::once(a)
                        .chain(middle.iter().copied())
                        .zip(middle.iter().copied().chain([b]));
                    for (i, (start, end)) in segments.enumerate() {
                        poll_periodically(i, poll)?;
                        self.pending.push([start, end, c]);
                    }
                } else {
                    self.refined.push(triangle);
                }
            }
        }
        Ok(&self.refined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn unpaired_edge_scan_returns_interruptions_verbatim() {
        use std::time::Instant;

        let mut points = vec![[1.0, 1.0]; 2 * super::super::POLL_INTERVAL];
        points.extend([[0.0, 0.0], [2.0, 0.0]]);
        let directed = [(points.len() - 2, points.len() - 1)];
        let token = baozi_core::CancellationToken::new();
        token.cancel();
        for (cancel, deadline) in [(Some(&token), None), (None, Some(Instant::now()))] {
            let control = CsgControl { cancel, deadline };
            let mut polls = 0;
            let mut poll = || {
                polls += 1;
                if polls >= 3 { control.check() } else { Ok(()) }
            };
            let result = EdgeRepair::default()
                .refine(&points, &[], &directed, &[], &mut poll)
                .map(|_| ());
            assert_eq!(result.unwrap_err(), control.check().unwrap_err());
        }
    }

    #[test]
    fn repeated_polygons_reuse_output_and_directed_edges_in_delivery_order() {
        let quad = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let concave = [[0.0, 0.0], [2.0, 0.0], [1.0, 1.0], [2.0, 2.0], [0.0, 2.0]];
        let mut scratch = TriangulationScratch::default();
        scratch
            .triangulate(&concave, &[], None, || Ok(()), |message| message)
            .unwrap();
        let triangles = scratch.oriented.triangles.as_ptr();
        let directed = scratch.oriented.directed.as_ptr();
        for points in [quad.as_slice(), concave.as_slice(), quad.as_slice()] {
            scratch
                .triangulate(points, &[], None, || Ok(()), |message| message)
                .unwrap();
            assert_eq!(
                scratch.oriented.triangles,
                triangulate_loops(points, &[]).unwrap()
            );
            assert_eq!(scratch.oriented.triangles.as_ptr(), triangles);
            assert_eq!(scratch.oriented.directed.as_ptr(), directed);
        }
    }
}
