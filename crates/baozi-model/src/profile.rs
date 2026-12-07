//! Metric planar profiles, corner bevels, and constrained triangulation.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use earcut::Earcut;
use serde::{Deserialize, Serialize};

use crate::budget::ModelBudget;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

type Point = [f64; 2];
const EDGE_CLEARANCE: f64 = 1.0 - 1e-6;
const MAX_TRIANGULATION_POINTS: usize = 1_000_000;
const POLL_INTERVAL: usize = 256;

/// A counterclockwise outer boundary and clockwise interior holes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile2D {
    /// Unclosed outer loop in sketch coordinates.
    pub outer: Vec<[f64; 2]>,
    /// Unclosed interior loops in sketch coordinates.
    #[serde(default)]
    pub holes: Vec<Vec<[f64; 2]>>,
}

/// Flattened profile vertices and consistently counterclockwise triangles.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileTriangulation {
    /// Outer positions followed by the positions of each hole in input order.
    pub positions: Vec<[f64; 2]>,
    /// Indices into `positions`, retaining all directed boundary edges.
    pub triangles: Vec<[usize; 3]>,
}

impl Profile2D {
    /// Creates a rectangle centered at the sketch origin.
    pub fn rect(width: f64, depth: f64) -> Result<Self, ModelError> {
        if !positive(width) || !positive(depth) {
            return Err(invalid_profile(
                "rectangle dimensions must be finite and positive",
            ));
        }
        let x = width / 2.0;
        let y = depth / 2.0;
        Self::from_loops(vec![[-x, -y], [x, -y], [x, y], [-x, y]], Vec::new())
    }

    /// Creates a centered rectangle with `segments` chords per rounded corner.
    pub fn rounded_rect(
        width: f64,
        depth: f64,
        radius: f64,
        segments: u32,
    ) -> Result<Self, ModelError> {
        if !positive(width) || !positive(depth) {
            return Err(invalid_profile(
                "rectangle dimensions must be finite and positive",
            ));
        }
        if !positive(radius) || 2.0 * radius >= width.min(depth) * EDGE_CLEARANCE || segments == 0 {
            return Err(invalid_bevel(
                "rounded rectangle corner setbacks leave no edge clearance",
            ));
        }
        let per_corner = (segments as usize)
            .checked_add(1)
            .ok_or_else(point_overflow)?;
        let count = per_corner.checked_mul(4).ok_or_else(point_overflow)?;
        let mut points = point_buffer(count)?;
        let x = width / 2.0 - radius;
        let y = depth / 2.0 - radius;
        let centers = [[x, y], [-x, y], [-x, -y], [x, -y]];
        let cardinal = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];
        for (corner, center) in centers.into_iter().enumerate() {
            points.push(add_scaled(center, cardinal[corner], radius));
            for step in 1..segments {
                let angle = FRAC_PI_2 * (corner as f64 + f64::from(step) / f64::from(segments));
                points.push(add_scaled(center, [angle.cos(), angle.sin()], radius));
            }
            points.push(add_scaled(center, cardinal[(corner + 1) % 4], radius));
        }
        Self::from_loops(points, Vec::new()).map_err(|error| invalid_bevel(error.message))
    }

    /// Creates a centered regular polygon with the given circumradius.
    pub fn regular_polygon(radius: f64, sides: u32) -> Result<Self, ModelError> {
        if !positive(radius) || sides < 3 {
            return Err(invalid_profile(
                "regular polygon requires a positive radius and at least three sides",
            ));
        }
        let mut outer = point_buffer(sides as usize)?;
        outer.extend((0..sides).map(|step| {
            let angle = TAU * f64::from(step) / f64::from(sides);
            [radius * angle.cos(), radius * angle.sin()]
        }));
        validate_loop(&outer, true, CsgControl::default())?;
        Ok(Self {
            outer,
            holes: Vec::new(),
        })
    }

    /// Approximates a centered circle with equal angular subdivisions.
    pub fn circle(radius: f64, segments: u32) -> Result<Self, ModelError> {
        Self::regular_polygon(radius, segments)
    }

    /// Creates and validates a profile while preserving input loop order and winding.
    pub fn from_loops(outer: Vec<[f64; 2]>, holes: Vec<Vec<[f64; 2]>>) -> Result<Self, ModelError> {
        let profile = Self { outer, holes };
        validate_loops(&profile.outer, &profile.holes, CsgControl::default())?;
        Ok(profile)
    }

    /// Replaces one outer-loop corner with a chord at the given setback along both edges.
    /// An invalid bevel leaves the profile unchanged.
    pub fn chamfer_corner(&mut self, index: usize, dist: f64) -> Result<(), ModelError> {
        let corner = self.corner(index)?;
        corner.check_setback(dist)?;
        let [start, end] = corner.endpoints(dist);
        self.replace_corner(index, vec![start, end])
    }

    /// Replaces one outer-loop corner with a tangent circular arc of `segments` chords.
    /// An invalid bevel leaves the profile unchanged.
    pub fn fillet_corner(
        &mut self,
        index: usize,
        radius: f64,
        segments: u32,
    ) -> Result<(), ModelError> {
        if !positive(radius) || segments == 0 {
            return Err(invalid_bevel(
                "fillet requires a finite positive radius and at least one segment",
            ));
        }
        let corner = self.corner(index)?;
        let half_angle = corner.wedge_angle / 2.0;
        let setback = radius / half_angle.tan();
        corner.check_setback(setback)?;
        let [start, end] = corner.endpoints(setback);
        let bisector = unit([
            corner.before[0] + corner.after[0],
            corner.before[1] + corner.after[1],
        ])
        .ok_or_else(|| invalid_bevel("fillet has no finite angle bisector"))?;
        let center = add_scaled(corner.point, bisector, radius / half_angle.sin());
        let from_center = delta(start, center);
        let to_end = delta(end, center);
        let start_angle = from_center[1].atan2(from_center[0]);
        let sweep = cross2(from_center, to_end).atan2(dot2(from_center, to_end));
        let count = (segments as usize)
            .checked_add(1)
            .ok_or_else(point_overflow)?;
        let mut arc = point_buffer(count)?;
        arc.push(start);
        for step in 1..segments {
            let angle = start_angle + sweep * (f64::from(step) / f64::from(segments));
            arc.push(add_scaled(center, [angle.cos(), angle.sin()], radius));
        }
        arc.push(end);
        self.replace_corner(index, arc)
    }

    /// Validates point count, loop orientation and simplicity, and strict hole containment.
    pub fn validate(&self, budget: &ModelBudget) -> Result<(), ModelError> {
        self.validate_with_control(budget, CsgControl::default())
    }

    pub(crate) fn validate_with_control(
        &self,
        budget: &ModelBudget,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        control.check()?;
        let count = self.point_count()?;
        if count > budget.max_profile_points {
            return Err(ModelError::new(
                ModelErrorKind::BudgetExceeded,
                format!(
                    "profile has {count} points, limit is {}",
                    budget.max_profile_points
                ),
            ));
        }
        validate_loops(&self.outer, &self.holes, control)
    }

    /// Triangulates the filled region, retaining every outer and hole boundary edge.
    pub fn triangulate(&self) -> Result<ProfileTriangulation, ModelError> {
        self.triangulate_with_control(CsgControl::default())
    }

    pub(crate) fn triangulate_with_control(
        &self,
        control: CsgControl<'_>,
    ) -> Result<ProfileTriangulation, ModelError> {
        control.check()?;
        let count = self.point_count()?;
        check_point_capacity(count)?;
        validate_loops(&self.outer, &self.holes, control)?;
        let mut positions = point_buffer(count)?;
        positions.extend_from_slice(&self.outer);
        let mut hole_indices = Vec::with_capacity(self.holes.len());
        for hole in &self.holes {
            control.check()?;
            hole_indices.push(positions.len());
            positions.extend_from_slice(hole);
        }
        let triangles =
            triangulate_loops_with_control(&positions, &hole_indices, control, |message| {
                invalid_profile(format!("profile triangulation failed: {message}"))
            })?;
        Ok(ProfileTriangulation {
            positions,
            triangles,
        })
    }

    fn point_count(&self) -> Result<usize, ModelError> {
        self.holes.iter().try_fold(self.outer.len(), |total, hole| {
            total.checked_add(hole.len()).ok_or_else(point_overflow)
        })
    }

    fn corner(&self, index: usize) -> Result<BevelCorner, ModelError> {
        let count = self.outer.len();
        if count < 3 || index >= count {
            return Err(invalid_bevel("outer-loop corner index is out of range"));
        }
        let point = self.outer[index];
        let incoming = delta(self.outer[(index + count - 1) % count], point);
        let outgoing = delta(self.outer[(index + 1) % count], point);
        let before = unit(incoming).ok_or_else(|| invalid_bevel("invalid preceding edge"))?;
        let after = unit(outgoing).ok_or_else(|| invalid_bevel("invalid following edge"))?;
        let wedge_angle = cross2(before, after).abs().atan2(dot2(before, after));
        if wedge_angle <= 0.0 || wedge_angle >= PI {
            return Err(invalid_bevel("corner is collinear"));
        }
        Ok(BevelCorner {
            point,
            before,
            after,
            wedge_angle,
            edge_lengths: [length2(incoming), length2(outgoing)],
        })
    }

    fn replace_corner(&mut self, index: usize, points: Vec<Point>) -> Result<(), ModelError> {
        let count = (self.outer.len() - 1)
            .checked_add(points.len())
            .ok_or_else(point_overflow)?;
        let mut outer = point_buffer(count)?;
        outer.extend_from_slice(&self.outer[..index]);
        outer.extend(points);
        outer.extend_from_slice(&self.outer[index + 1..]);
        validate_loops(&outer, &self.holes, CsgControl::default())
            .map_err(|error| invalid_bevel(error.message))?;
        self.outer = outer;
        Ok(())
    }
}

struct BevelCorner {
    point: Point,
    before: Point,
    after: Point,
    wedge_angle: f64,
    edge_lengths: [f64; 2],
}

impl BevelCorner {
    fn check_setback(&self, setback: f64) -> Result<(), ModelError> {
        if !positive(setback)
            || self
                .edge_lengths
                .iter()
                .any(|&length| setback >= length * EDGE_CLEARANCE)
        {
            return Err(invalid_bevel(
                "corner setback leaves insufficient edge clearance",
            ));
        }
        Ok(())
    }

    fn endpoints(&self, setback: f64) -> [Point; 2] {
        [
            add_scaled(self.point, self.before, setback),
            add_scaled(self.point, self.after, setback),
        ]
    }
}

fn point_buffer(count: usize) -> Result<Vec<Point>, ModelError> {
    check_point_capacity(count)?;
    let mut points = Vec::new();
    points
        .try_reserve_exact(count)
        .map_err(|_| point_overflow())?;
    Ok(points)
}

fn check_point_capacity(count: usize) -> Result<(), ModelError> {
    if count > MAX_TRIANGULATION_POINTS {
        return Err(point_overflow());
    }
    Ok(())
}

fn point_overflow() -> ModelError {
    ModelError::new(
        ModelErrorKind::BudgetExceeded,
        "profile point capacity exceeded",
    )
}

fn invalid_profile(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidProfile, message)
}

fn invalid_bevel(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidBevel, message)
}

fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

fn add_scaled(point: Point, direction: Point, distance: f64) -> Point {
    [
        point[0] + direction[0] * distance,
        point[1] + direction[1] * distance,
    ]
}

fn delta(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn length2(point: Point) -> f64 {
    point[0].hypot(point[1])
}

fn unit(point: Point) -> Option<Point> {
    let magnitude = length2(point);
    positive(magnitude).then(|| [point[0] / magnitude, point[1] / magnitude])
}

fn dot2(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross2(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn turn(a: Point, b: Point, c: Point) -> f64 {
    cross2(delta(b, a), delta(c, a))
}

fn twice_signed_area<E>(
    points: &[Point],
    mut poll: impl FnMut() -> Result<(), E>,
) -> Result<f64, E> {
    let mut area = 0.0;
    for (i, edge) in points[1..].windows(2).enumerate() {
        poll_periodically(i, &mut poll)?;
        area += turn(points[0], edge[0], edge[1]);
    }
    Ok(area)
}

fn edges(points: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}

fn validate_loops(
    outer: &[Point],
    holes: &[Vec<Point>],
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    validate_loop(outer, true, control)?;
    for (index, hole) in holes.iter().enumerate() {
        validate_loop(hole, false, control)?;
        if loops_intersect(outer, hole, control)? || !contains_point(outer, hole[0], control)? {
            return Err(invalid_profile(format!(
                "hole {index} is not strictly inside the outer loop"
            )));
        }
        for (other_index, other) in holes[..index].iter().enumerate() {
            if loops_intersect(other, hole, control)?
                || contains_point(other, hole[0], control)?
                || contains_point(hole, other[0], control)?
            {
                return Err(invalid_profile(format!(
                    "holes {other_index} and {index} overlap or touch"
                )));
            }
        }
    }
    control.check()
}

fn validate_loop(points: &[Point], outer: bool, control: CsgControl<'_>) -> Result<(), ModelError> {
    control.check()?;
    if points.len() < 3 || points.iter().flatten().any(|value| !value.is_finite()) {
        return Err(invalid_profile(
            "each loop requires at least three finite points",
        ));
    }
    let area = twice_signed_area(points, || control.check())?;
    if !positive(if outer { area } else { -area }) {
        return Err(invalid_profile(
            "outer loop must be counterclockwise and holes clockwise, with nonzero area",
        ));
    }
    for (index, (a, b)) in edges(points).enumerate() {
        control.check()?;
        let c = points[(index + 2) % points.len()];
        if a == b || (turn(a, b, c) == 0.0 && dot2(delta(a, b), delta(c, b)) > 0.0) {
            return Err(invalid_profile(
                "loop contains a zero-length or overlapping adjacent edge",
            ));
        }
        let end = points.len() - usize::from(index == 0);
        for other in index + 2..end {
            if other.is_multiple_of(POLL_INTERVAL) {
                control.check()?;
            }
            if intersects(a, b, points[other], points[(other + 1) % points.len()]) {
                return Err(invalid_profile(
                    "loop contains intersecting nonadjacent edges",
                ));
            }
        }
    }
    Ok(())
}

fn loops_intersect(a: &[Point], b: &[Point], control: CsgControl<'_>) -> Result<bool, ModelError> {
    for (x, y) in edges(a) {
        for (index, (z, w)) in edges(b).enumerate() {
            if index.is_multiple_of(POLL_INTERVAL) {
                control.check()?;
            }
            if intersects(x, y, z, w) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn intersects(a: Point, b: Point, c: Point, d: Point) -> bool {
    if (0..2).any(|axis| {
        a[axis].max(b[axis]) < c[axis].min(d[axis]) || c[axis].max(d[axis]) < a[axis].min(b[axis])
    }) {
        return false;
    }
    fn straddles(first: f64, second: f64) -> bool {
        (first <= 0.0 && second >= 0.0) || (first >= 0.0 && second <= 0.0)
    }
    straddles(turn(a, b, c), turn(a, b, d)) && straddles(turn(c, d, a), turn(c, d, b))
}

fn contains_point(
    points: &[Point],
    point: Point,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    let mut inside = false;
    for (index, (a, b)) in edges(points).enumerate() {
        if index.is_multiple_of(POLL_INTERVAL) {
            control.check()?;
        }
        if (a[1] > point[1]) != (b[1] > point[1]) && ((turn(a, b, point) > 0.0) == (b[1] > a[1])) {
            inside = !inside;
        }
    }
    Ok(inside)
}

pub(crate) fn triangulate_loops(
    points: &[Point],
    holes: &[usize],
) -> Result<Vec<[usize; 3]>, &'static str> {
    triangulate_loops_polling(points, holes, || Ok(()), |message| message)
}

pub(crate) fn triangulate_loops_with_control(
    points: &[Point],
    holes: &[usize],
    control: CsgControl<'_>,
    invalid: impl Fn(&'static str) -> ModelError,
) -> Result<Vec<[usize; 3]>, ModelError> {
    triangulate_loops_polling(points, holes, || control.check(), invalid)
}

fn triangulate_loops_polling<E>(
    points: &[Point],
    holes: &[usize],
    mut poll: impl FnMut() -> Result<(), E>,
    invalid: impl Fn(&'static str) -> E,
) -> Result<Vec<[usize; 3]>, E> {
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
    poll()?;
    let mut indices = Vec::new();
    Earcut::<f64>::new().earcut(
        points.iter().map(|&point| delta(point, points[0])),
        holes,
        &mut indices,
    );
    poll()?;
    let (triangles, remainder) = indices.as_chunks::<3>();
    if triangles.is_empty() || !remainder.is_empty() {
        return Err(invalid("no complete triangulation returned"));
    }
    let edges = ranges().flat_map(|(start, end)| (start..end).zip((start + 1..end).chain([start])));
    let mut boundaries = DirectedEdges::new();
    for (i, edge) in edges.enumerate() {
        poll_periodically(i, &mut poll)?;
        boundaries.insert(edge);
    }
    let (mut oriented, mut directed) =
        oriented_triangles(points, triangles, expected, &mut poll, &invalid)?;
    if any_edge(&boundaries, &mut poll, |edge| !directed.contains(&edge))?
        || any_edge(&directed, &mut poll, |(a, b)| {
            !directed.contains(&(b, a)) && !boundaries.contains(&(a, b))
        })?
    {
        // Earcut can bridge aligned holes by spanning several collinear edges.
        // Split those edges at the original vertices before checking the mesh.
        let refined = split_unpaired_edges(points, &oriented, &directed, &boundaries, &mut poll)?;
        (oriented, directed) = oriented_triangles(points, &refined, expected, &mut poll, &invalid)?;
    }
    for (i, (a, b)) in boundaries.into_iter().enumerate() {
        poll_periodically(i, &mut poll)?;
        if !directed.remove(&(a, b)) || directed.contains(&(b, a)) {
            return Err(invalid(
                "triangulation does not preserve a directed boundary edge",
            ));
        }
    }
    if any_edge(&directed, &mut poll, |(a, b)| !directed.contains(&(b, a)))? {
        return Err(invalid("triangulation contains an unpaired interior edge"));
    }
    poll()?;
    Ok(oriented)
}

type DirectedEdges = BTreeSet<(usize, usize)>;

fn poll_periodically<E>(index: usize, poll: &mut impl FnMut() -> Result<(), E>) -> Result<(), E> {
    if index.is_multiple_of(POLL_INTERVAL) {
        poll()?;
    }
    Ok(())
}

fn any_edge<E>(
    edges: &DirectedEdges,
    poll: &mut impl FnMut() -> Result<(), E>,
    predicate: impl Fn((usize, usize)) -> bool,
) -> Result<bool, E> {
    for (i, &edge) in edges.iter().enumerate() {
        poll_periodically(i, poll)?;
        if predicate(edge) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn oriented_triangles<E>(
    points: &[Point],
    triangles: &[[usize; 3]],
    expected: f64,
    poll: &mut impl FnMut() -> Result<(), E>,
    invalid: &impl Fn(&'static str) -> E,
) -> Result<(Vec<[usize; 3]>, DirectedEdges), E> {
    let mut oriented = Vec::with_capacity(triangles.len());
    let mut directed = DirectedEdges::new();
    let mut covered = 0.0;
    for (i, &indices) in triangles.iter().enumerate() {
        poll_periodically(i, poll)?;
        let [a, b, c] = indices;
        let area = turn(points[a], points[b], points[c]);
        if !positive(area.abs()) {
            return Err(invalid("triangulation contains a degenerate triangle"));
        }
        let [a, b, c] = if area > 0.0 { [a, b, c] } else { [a, c, b] };
        if !directed.insert((a, b)) || !directed.insert((b, c)) || !directed.insert((c, a)) {
            return Err(invalid("a directed edge occurs in multiple triangles"));
        }
        oriented.push([a, b, c]);
        covered += area.abs();
    }
    if !covered.is_finite() || (covered - expected).abs() > expected * 1e-8 {
        return Err(invalid("triangles do not cover the signed polygon area"));
    }
    Ok((oriented, directed))
}

fn split_unpaired_edges<E>(
    points: &[Point],
    triangles: &[[usize; 3]],
    directed: &DirectedEdges,
    boundaries: &DirectedEdges,
    poll: &mut impl FnMut() -> Result<(), E>,
) -> Result<Vec<[usize; 3]>, E> {
    let mut splits = BTreeMap::new();
    for (i, &(a, b)) in directed.iter().enumerate() {
        poll_periodically(i, poll)?;
        if directed.contains(&(b, a)) || boundaries.contains(&(a, b)) {
            continue;
        }
        let [from, to] = [points[a], points[b]];
        let [dx, dy] = delta(to, from);
        let axis = usize::from(dy.abs() > dx.abs());
        let min = from[axis].min(to[axis]);
        let max = from[axis].max(to[axis]);
        let mut middle = Vec::new();
        for (index, &point) in points.iter().enumerate() {
            poll_periodically(index, poll)?;
            if min < point[axis] && point[axis] < max && turn(from, to, point) == 0.0 {
                middle.push(index);
            }
        }
        if middle.is_empty() {
            continue;
        }
        middle.sort_unstable_by(|&left, &right| points[left][axis].total_cmp(&points[right][axis]));
        poll()?;
        if from[axis] > to[axis] {
            middle.reverse();
        }
        splits.insert((a, b), middle);
    }
    let mut refined = Vec::with_capacity(triangles.len());
    let mut pending = Vec::new();
    for &triangle in triangles {
        pending.push(triangle);
        while let Some(triangle) = pending.pop() {
            poll()?;
            if let Some((a, b, c, middle)) = (0..3).find_map(|i| {
                let [a, b, c] = [triangle[i], triangle[(i + 1) % 3], triangle[(i + 2) % 3]];
                splits.get(&(a, b)).map(|middle| (a, b, c, middle))
            }) {
                let segments = std::iter::once(a)
                    .chain(middle.iter().copied())
                    .zip(middle.iter().copied().chain([b]));
                for (i, (start, end)) in segments.enumerate() {
                    poll_periodically(i, poll)?;
                    pending.push([start, end, c]);
                }
            } else {
                refined.push(triangle);
            }
        }
    }
    Ok(refined)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn unpaired_edge_scan_returns_interruptions_verbatim() {
        let mut points = vec![[1.0, 1.0]; 2 * POLL_INTERVAL];
        points.extend([[0.0, 0.0], [2.0, 0.0]]);
        let directed = DirectedEdges::from([(points.len() - 2, points.len() - 1)]);
        let token = baozi_core::CancellationToken::new();
        token.cancel();
        for (cancel, deadline) in [(Some(&token), None), (None, Some(Instant::now()))] {
            let control = CsgControl { cancel, deadline };
            let mut polls = 0;
            let mut poll = || {
                polls += 1;
                if polls >= 3 { control.check() } else { Ok(()) }
            };
            let result =
                split_unpaired_edges(&points, &[], &directed, &DirectedEdges::new(), &mut poll);
            assert_eq!(result.unwrap_err(), control.check().unwrap_err());
        }
    }

    #[test]
    fn profile_scan_returns_deadline_before_a_late_crossing() {
        const POINTS: usize = 32_768;
        let mut outer: Vec<_> = (0..POINTS)
            .map(|i| {
                let angle = TAU * (i as f64 + 0.5) / POINTS as f64;
                [angle.cos(), angle.sin()]
            })
            .collect();
        // Crossing near the middle of the ring keeps it away from the first edges scanned.
        outer.swap(POINTS / 2, POINTS / 2 + 1);
        let profile = Profile2D {
            outer,
            holes: Vec::new(),
        };
        let budget = ModelBudget {
            max_profile_points: POINTS,
            ..Default::default()
        };
        let control = CsgControl {
            deadline: Some(Instant::now() + Duration::from_millis(50)),
            ..Default::default()
        };
        control.check().unwrap();
        assert_eq!(
            profile
                .validate_with_control(&budget, control)
                .unwrap_err()
                .kind,
            ModelErrorKind::DeadlineExceeded
        );
    }
}
