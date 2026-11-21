//! Private, allocation-free triangulation of one simple polygon without holes.
//!
//! Ear maintenance follows the quadratic algorithm in David Eberly, "Triangulation by
//! Ear Clipping", section 2 (2024-08-03):
//! <https://www.geometrictools.com/Documentation/TriangulationByEarClipping.pdf>.
//! Dominant-normal projection is also used by Assimp's TriangulateProcess.cpp.
//! Strictly convex rings can emit the clipping order directly. Both paths preserve
//! all corners of a single simple ring.

// Coordinates are translated and divided by the largest displacement component.
// Thus every component is in [-1, 1]. Tolerances below are in that normalized space:
// distance is relative to that extent, and determinants are relative to its square.
// They deliberately exceed the roundoff of the fixed-size f64 predicates. Uncertain
// intersections/ears are rejected conservatively; these are not exact predicates.
const DISTANCE_TOLERANCE: f64 = 128.0 * f64::EPSILON;
const DETERMINANT_TOLERANCE: f64 = 512.0 * f64::EPSILON;
pub(crate) const PLANAR_TOLERANCE_F64: f64 = 1.0e-10;
// F32 rounding can introduce a small thickness into an originally planar ring.
pub(crate) const PLANAR_TOLERANCE_F32: f64 = 2.0 * f32::EPSILON as f64;

/// One caller-admitted scratch slot per input corner. Its contents are disposable.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CornerScratch {
    // Normalized 3D point during plane admission; then [projected_x, projected_y, 0].
    point: [f64; 3],
    // Links into the remaining boundary ring.
    previous: usize,
    next: usize,
    turn: f64,
    // Membership in the remaining ring and eligibility as an ear.
    active: bool,
    ear: bool,
}

/// Diagnostic indices are input ring ordinals; the caller resolves their source owners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolygonError {
    TooFewCorners,
    InsufficientScratch,
    InsufficientOutput,
    NonFinite {
        corner: usize,
    },
    CoincidentCorners {
        first: usize,
        second: usize,
    },
    Degenerate,
    NonPlanar {
        corner: usize,
    },
    NonSimple {
        first_edge: usize,
        second_edge: usize,
    },
    NumericallyUnresolved,
    InvalidTriangulation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TriangulationError<C> {
    Polygon(PolygonError),
    Control(C),
}

impl<C> From<PolygonError> for TriangulationError<C> {
    fn from(value: PolygonError) -> Self {
        Self::Polygon(value)
    }
}

/// One physical bounded leaf, or a full control poll outside every leaf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkEvent {
    /// Admit one leaf before its physical work; rejection prevents that work.
    Begin,
    /// Complete a normally returned leaf, including a semantic error.
    Complete,
    /// Poll immediately without charging physical work.
    Checkpoint,
}

fn run_action<C, T>(
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
    action: impl FnOnce() -> Result<T, TriangulationError<C>>,
) -> Result<T, TriangulationError<C>> {
    control(WorkEvent::Begin).map_err(TriangulationError::Control)?;
    let result = action();
    // Semantic rejection completed the leaf; an unwinding leaf must not complete.
    control(WorkEvent::Complete).map_err(TriangulationError::Control)?;
    result
}

/// Triangulates an ordered ring, returning `positions.len() - 2` source-corner triples.
///
/// Every output corner is an ordinal into `positions`. The caller applies its face offset.
/// Every input corner is retained, including corners on straight boundary chains.
/// Each triangle follows the original ring's winding. Repeating the closing corner is
/// invalid, and this interface cannot represent holes.
///
/// The caller admits and initializes at least `n` scratch slots and `n - 2` output
/// slots before entry. This function allocates nothing. Strict convex rings take O(n)
/// time. General rings take O(n^2) time. Both use O(n) scratch.
/// Each fixed-size leaf emits Begin before its physical work and Complete after
/// normal return, including semantic rejection. Unwinding emits no Complete. No
/// leaf encloses another leaf, an input-dependent loop, or a checkpoint. The caller
/// owns control cadence; entry and final checkpoints poll regardless of cadence.
/// Control errors propagate unchanged, including after the last output write.
///
/// Both writable slices MUST remain private candidate storage until `Ok`. On ANY
/// error, including control failure, their contents are unspecified and must be
/// discarded by the caller's edit transaction. Input slices are never modified.
/// Capacity/shape errors precede all writes. Slice tails beyond the required lengths
/// are untouched, even on failure.
pub(crate) fn triangulate_polygon<C>(
    positions: &[[f64; 3]],
    plane_tolerance: f64,
    scratch: &mut [CornerScratch],
    output: &mut [[usize; 3]],
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<usize, TriangulationError<C>> {
    let count = positions.len();
    if count < 3 {
        return Err(PolygonError::TooFewCorners.into());
    }
    let scratch = scratch
        .get_mut(..count)
        .ok_or(PolygonError::InsufficientScratch)?;
    let output = output
        .get_mut(..count - 2)
        .ok_or(PolygonError::InsufficientOutput)?;

    control(WorkEvent::Checkpoint).map_err(TriangulationError::Control)?;
    project(positions, scratch, plane_tolerance, control)?;
    let convex = if count >= 5 {
        convex_area(scratch, control)?
    } else {
        None
    };
    if let Some(signed_area) = convex {
        emit_convex_fan(scratch, output, signed_area, control)?;
    } else {
        let signed_area = admit_ring(scratch, control)?;
        clip_ears(scratch, output, signed_area, control)?;
        validate_output_geometry(scratch, output, signed_area.signum(), control)?;
    }
    control(WorkEvent::Checkpoint).map_err(TriangulationError::Control)?;
    Ok(output.len())
}

fn clip_ears<C>(
    scratch: &mut [CornerScratch],
    output: &mut [[usize; 3]],
    signed_area: f64,
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<(), TriangulationError<C>> {
    let count = scratch.len();
    let winding = signed_area.signum();
    for index in 0..count {
        let ear = is_ear(index, scratch, winding, control)?;
        run_action(control, || {
            scratch[index].ear = ear;
            Ok(())
        })?;
    }

    let mut remaining = count;
    let mut cursor = 0;
    let mut written = 0;
    let mut area = AreaSum::default();
    while remaining > 3 {
        let mut tip = None;
        for _ in 0..remaining {
            if run_action(control, || Ok(scratch[cursor].ear))? {
                // Recheck before emitting: tolerance-based caching may conservatively
                // retain a stale classification, but must never admit a stale ear.
                if is_ear(cursor, scratch, winding, control)? {
                    tip = Some(cursor);
                    break;
                }
                run_action(control, || {
                    scratch[cursor].ear = false;
                    Ok(())
                })?;
            }
            cursor = run_action(control, || Ok(scratch[cursor].next))?;
        }
        let [previous, next] = run_action(control, || {
            let tip = tip.ok_or(PolygonError::NumericallyUnresolved)?;
            let previous = scratch[tip].previous;
            let next = scratch[tip].next;
            output[written] = [previous, tip, next];
            area.add(scratch[tip].turn);
            written += 1;
            scratch[previous].next = next;
            scratch[next].previous = previous;
            scratch[tip].active = false;
            scratch[tip].ear = false;
            remaining -= 1;
            cursor = next;

            // Both turns must be current before either ear test examines reflex corners.
            for index in [previous, next] {
                scratch[index].turn = corner_turn(index, scratch);
            }
            Ok([previous, next])
        })?;
        if remaining > 3 {
            for index in [previous, next] {
                let ear = is_ear(index, scratch, winding, control)?;
                run_action(control, || {
                    scratch[index].ear = ear;
                    Ok(())
                })?;
            }
        }
    }
    // Joining the removed ears to this last triangle in reverse order establishes
    // corner coverage, directed edge incidence and one connected disk.
    run_action(control, || {
        let last_area = scratch[cursor].turn;
        if winding * last_area <= DETERMINANT_TOLERANCE {
            return Err(PolygonError::InvalidTriangulation.into());
        }
        output[written] = [scratch[cursor].previous, cursor, scratch[cursor].next];
        area.add(last_area);
        Ok(())
    })?;
    check_area_agreement(area, signed_area, count, control)
}

fn emit_convex_fan<C>(
    scratch: &[CornerScratch],
    output: &mut [[usize; 3]],
    signed_area: f64,
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<(), TriangulationError<C>> {
    // Cutting successive ears from corner zero leaves the last corner as their
    // common anchor. In a strictly convex ring the fan stays inside the boundary,
    // and consecutive triangles share exactly one oppositely directed edge.
    let anchor = scratch.len() - 1;
    let mut area = AreaSum::default();
    for (index, triangle) in output.iter_mut().enumerate() {
        run_action(control, || {
            let ordinals = [anchor, index, index + 1];
            let [a, b, c] = ordinals.map(|corner| scratch[corner].point);
            let oriented = orient(a, b, c);
            if signed_area.signum() * oriented <= DETERMINANT_TOLERANCE {
                return Err(PolygonError::InvalidTriangulation.into());
            }
            area.add(oriented);
            *triangle = ordinals;
            Ok(())
        })?;
    }
    check_area_agreement(area, signed_area, scratch.len(), control)
}

/// Independently checks corner ordinals against one ordered simple polygon.
///
/// This check admits the source with the general ring test before reading the output.
/// It uses `n` caller scratch slots and O(n^2) time for `n - 2` triangles.
///
/// Checks include winding, nonzero area, coverage, area agreement, directed boundary
/// and opposite interior incidence, connected disk topology, crossings, T-junctions,
/// collinear edge overlap, and triangle containment. Float predicates use the same
/// conservative normalized tolerances as clipping; near contacts can be rejected.
///
/// Uses the same non-nested leaf events as clipping. A leaf performs at most nine
/// edge pairs and six point tests. A conservative bound for this entry point is
/// `12*n*n + 32*n + 1` actions, separate from entry/final checkpoints. Scratch is
/// disposable on any result, and its tail beyond `n` is untouched. Input and candidate
/// slices are always unchanged, including abort.
#[cfg(test)]
fn validate_polygon_triangulation<C>(
    positions: &[[f64; 3]],
    triangles: &[[usize; 3]],
    scratch: &mut [CornerScratch],
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<(), TriangulationError<C>> {
    let count = positions.len();
    if count < 3 {
        return Err(PolygonError::TooFewCorners.into());
    }
    if triangles.len() != count - 2 {
        return Err(PolygonError::InvalidTriangulation.into());
    }
    let scratch = scratch
        .get_mut(..count)
        .ok_or(PolygonError::InsufficientScratch)?;
    control(WorkEvent::Checkpoint).map_err(TriangulationError::Control)?;
    project(positions, scratch, PLANAR_TOLERANCE_F64, control)?;
    let signed_area = admit_ring(scratch, control)?;
    validate_projected_triangulation(scratch, triangles, signed_area, control)?;
    control(WorkEvent::Checkpoint).map_err(TriangulationError::Control)
}

fn project<C>(
    positions: &[[f64; 3]],
    scratch: &mut [CornerScratch],
    plane_tolerance: f64,
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<(), TriangulationError<C>> {
    let mut magnitude = 0.0_f64;
    let mut origin = positions[0];
    for (index, point) in positions.iter().enumerate() {
        run_action(control, || {
            if !point[0].is_finite() || !point[1].is_finite() || !point[2].is_finite() {
                return Err(PolygonError::NonFinite { corner: index }.into());
            }
            if *point < origin {
                origin = *point;
            }
            magnitude = magnitude.max(point[0].abs().max(point[1].abs()).max(point[2].abs()));
            Ok(())
        })?;
    }

    // A power-of-two prescale avoids overflowing opposite-sign extreme coordinates.
    // Subtract the lexicographic minimum first to preserve small offsets and give
    // cyclic rotations the same projection.
    let (prescale, origin) = run_action(control, || {
        let prescale = if magnitude > f64::MAX / 4.0 {
            0.25
        } else {
            1.0
        };
        Ok((prescale, origin.map(|value| value * prescale)))
    })?;
    let mut extent = 0.0_f64;
    let count = positions.len();
    for (index, point) in positions.iter().enumerate() {
        run_action(control, || {
            let point = subtract3(point.map(|value| value * prescale), origin);
            extent = extent.max(point[0].abs().max(point[1].abs()).max(point[2].abs()));
            scratch[index] = CornerScratch {
                point,
                previous: if index == 0 { count - 1 } else { index - 1 },
                next: if index == count - 1 { 0 } else { index + 1 },
                active: true,
                ..CornerScratch::default()
            };
            Ok(())
        })?;
    }
    run_action(control, || {
        if extent == 0.0 {
            return Err(PolygonError::Degenerate.into());
        }
        Ok(())
    })?;

    let mut baseline = [0.0; 3];
    let mut longest = 0.0;
    for corner in scratch.iter_mut() {
        run_action(control, || {
            corner.point = corner.point.map(|value| value / extent);
            let length = dot3(corner.point, corner.point);
            if length > longest || length == longest && corner.point < baseline {
                longest = length;
                baseline = corner.point;
            }
            Ok(())
        })?;
    }
    // The widest triangle using the longest origin baseline avoids cancellation of
    // an area-sum normal on crossing rings; simplicity is checked independently below.
    let mut normal = [0.0; 3];
    let mut widest = 0.0;
    for corner in scratch.iter() {
        run_action(control, || {
            let candidate = cross3(baseline, corner.point);
            let area = dot3(candidate, candidate);
            if area > widest || area == widest && candidate < normal {
                widest = area;
                normal = candidate;
            }
            Ok(())
        })?;
    }
    let axes = run_action(control, || {
        let normal_length = widest.sqrt();
        if normal_length <= DETERMINANT_TOLERANCE {
            return Err(PolygonError::Degenerate.into());
        }
        normal = normal.map(|value| value / normal_length);
        Ok(
            if normal[0].abs() >= normal[1].abs() && normal[0].abs() >= normal[2].abs() {
                [1, 2]
            } else if normal[1].abs() >= normal[2].abs() {
                [2, 0]
            } else {
                [0, 1]
            },
        )
    })?;
    for (index, corner) in scratch.iter_mut().enumerate() {
        run_action(control, || {
            if dot3(normal, corner.point).abs() > plane_tolerance {
                return Err(PolygonError::NonPlanar { corner: index }.into());
            }
            corner.point = [corner.point[axes[0]], corner.point[axes[1]], 0.0];
            Ok(())
        })?;
    }
    Ok(())
}

fn convex_area<C>(
    scratch: &[CornerScratch],
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<Option<f64>, TriangulationError<C>> {
    // Near the cutoff, three epsilon times the absolute product sum covers
    // roundoff from two differences and a multiply per product and the final
    // subtraction. Normalized differences are at most two, so the sum is at most eight.
    const ORIENT_ERROR_FACTOR: f64 = 3.0 * f64::EPSILON;
    const MAX_ORIENT_ERROR: f64 = 8.0 * ORIENT_ERROR_FACTOR;
    const FAN_TURN_FLOOR: f64 = DETERMINANT_TOLERANCE + MAX_ORIENT_ERROR;
    let mut area = AreaSum::default();
    let mut winding = 0.0;
    let mut wraps = 0_usize;
    for (index, corner) in scratch.iter().enumerate() {
        let accepted = run_action(control, || {
            let previous = scratch[corner.previous].point;
            let current = corner.point;
            let next = scratch[corner.next].point;
            let [left, right] = orient_products(previous, current, next);
            let turn = left - right;
            if index == 0 {
                winding = turn.signum();
            }
            let signed_turn = winding * turn;
            if signed_turn <= FAN_TURN_FLOOR + MAX_ORIENT_ERROR
                && signed_turn <= FAN_TURN_FLOOR + ORIENT_ERROR_FACTOR * (left.abs() + right.abs())
            {
                return Ok(false);
            }
            // After reflecting clockwise rings, every turn advances by less than pi.
            // Count wraps across +X using half-plane membership without angle arithmetic.
            let upper = |from: [f64; 3], to: [f64; 3]| {
                let vertical = winding * (to[1] - from[1]);
                vertical > 0.0 || vertical == 0.0 && to[0] > from[0]
            };
            wraps += usize::from(!upper(previous, current) && upper(current, next));
            area.add(current[0] * next[1] - current[1] * next[0]);
            Ok(wraps <= 1)
        })?;
        if !accepted {
            return Ok(None);
        }
    }
    run_action(control, || {
        // A closed chain whose edge directions rotate once with strict turns bounds
        // a convex polygon. For each edge, the signed distances along the remaining
        // chain increase then decrease, so all other corners lie on the same side.
        // The least absolute determinant among triples of a convex ring occurs on
        // adjacent turns, by applying the same distance argument to chords. The
        // turn floor reserves the worst-case roundoff for any fan triangle. The
        // local allowance covers the turn itself. The bound also separates corners
        // by more than the distance tolerance. Stars wind more than once and reach
        // the general ring checks.
        let area = area.total();
        Ok(
            (wraps == 1 && winding * area > DETERMINANT_TOLERANCE * scratch.len() as f64)
                .then_some(area),
        )
    })
}

fn admit_ring<C>(
    scratch: &mut [CornerScratch],
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<f64, TriangulationError<C>> {
    let count = scratch.len();
    let mut area = AreaSum::default();
    for first in 0..count {
        let (a, b) = run_action(control, || {
            let a = scratch[first].point;
            let b = scratch[scratch[first].next].point;
            area.add(a[0] * b[1] - a[1] * b[0]);
            let turn = corner_turn(first, scratch);
            scratch[first].turn = turn;
            let previous = scratch[scratch[first].previous].point;
            if turn.abs() <= DETERMINANT_TOLERANCE
                && dot3(subtract3(a, previous), subtract3(b, a)) <= 0.0
            {
                return Err(PolygonError::NonSimple {
                    first_edge: scratch[first].previous,
                    second_edge: first,
                }
                .into());
            }
            Ok((a, b))
        })?;

        for second in first + 1..count {
            run_action(control, || {
                let c = scratch[second].point;
                let distance = subtract3(a, c);
                if dot3(distance, distance) <= DISTANCE_TOLERANCE * DISTANCE_TOLERANCE {
                    return Err(PolygonError::CoincidentCorners { first, second }.into());
                }
                if second == first + 1 || (first == 0 && second == count - 1) {
                    return Ok(());
                }
                let d = scratch[scratch[second].next].point;
                if segments_may_intersect(a, b, c, d) {
                    return Err(PolygonError::NonSimple {
                        first_edge: first,
                        second_edge: second,
                    }
                    .into());
                }
                Ok(())
            })?;
        }
    }
    run_action(control, || {
        let area = area.total();
        if area.abs() <= DETERMINANT_TOLERANCE * count as f64 {
            return Err(PolygonError::Degenerate.into());
        }
        Ok(area)
    })
}

fn is_ear<C>(
    index: usize,
    scratch: &[CornerScratch],
    winding: f64,
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<bool, TriangulationError<C>> {
    let Some([a, b, c]) = run_action(control, || {
        let corner = &scratch[index];
        if winding * corner.turn <= DETERMINANT_TOLERANCE {
            return Ok(None);
        }
        Ok(Some([
            scratch[corner.previous].point,
            corner.point,
            scratch[corner.next].point,
        ]))
    })?
    else {
        return Ok(false);
    };
    let corner = &scratch[index];
    for (other_index, other) in scratch.iter().enumerate() {
        if run_action(control, || {
            if !other.active
                || other_index == index
                || other_index == corner.previous
                || other_index == corner.next
                || winding * other.turn > DETERMINANT_TOLERANCE
            {
                return Ok(false);
            }
            // Reflex AND flat corners block an ear, including points on its diagonal.
            // Keeping flat blockers retains every source corner on boundary chains.
            Ok(
                winding * orient(a, b, other.point) >= -DETERMINANT_TOLERANCE
                    && winding * orient(b, c, other.point) >= -DETERMINANT_TOLERANCE
                    && winding * orient(c, a, other.point) >= -DETERMINANT_TOLERANCE,
            )
        })? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Uses only projected points and candidate triples, independent of the ear links.
/// For n slots this phase takes at most `6*n*n + 16*n + 1` bounded actions.
#[cfg(test)]
fn validate_projected_triangulation<C>(
    scratch: &mut [CornerScratch],
    triangles: &[[usize; 3]],
    signed_area: f64,
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<(), TriangulationError<C>> {
    let count = scratch.len();
    run_action(control, || {
        if count < 3 || triangles.len() != count - 2 {
            return Err(PolygonError::InvalidTriangulation.into());
        }
        Ok(())
    })?;
    for corner in scratch.iter_mut() {
        run_action(control, || {
            corner.ear = false;
            corner.active = false;
            corner.next = 0;
            Ok(())
        })?;
    }
    let mut area = AreaSum::default();
    for triangle in triangles {
        run_action(control, || {
            let [a, b, c] = *triangle;
            if a >= count || b >= count || c >= count || a == b || b == c || c == a {
                return Err(PolygonError::InvalidTriangulation.into());
            }
            let triangle_area = orient(scratch[a].point, scratch[b].point, scratch[c].point);
            if signed_area.signum() * triangle_area <= DETERMINANT_TOLERANCE {
                return Err(PolygonError::InvalidTriangulation.into());
            }
            area.add(triangle_area);
            scratch[a].ear = true;
            scratch[b].ear = true;
            scratch[c].ear = true;
            Ok(())
        })?;
    }
    for corner in scratch.iter() {
        run_action(control, || {
            if !corner.ear {
                return Err(PolygonError::InvalidTriangulation.into());
            }
            Ok(())
        })?;
    }
    check_area_agreement(area, signed_area, count, control)?;

    validate_output_geometry(scratch, triangles, signed_area.signum(), control)?;
    let edges = validate_edge_incidence(scratch, triangles, control)?;
    // All retained vertices are boundary vertices of this one no-hole ring. Euler
    // and dual connectivity are checked separately from geometric embedding/incidence.
    run_action(control, || {
        if count
            .checked_add(triangles.len())
            .and_then(|value| value.checked_sub(edges))
            != Some(1)
        {
            return Err(PolygonError::InvalidTriangulation.into());
        }
        Ok(())
    })?;
    validate_disk_connectivity(scratch, triangles, control)
}

fn validate_output_geometry<C>(
    scratch: &[CornerScratch],
    triangles: &[[usize; 3]],
    winding: f64,
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<(), TriangulationError<C>> {
    for (first, triangle) in triangles.iter().enumerate() {
        let a = run_action(control, || Ok(*triangle))?;
        for triangle in &triangles[first + 1..] {
            run_action(control, || {
                let b = *triangle;
                for first_edge in triangle_edges(a) {
                    for second_edge in triangle_edges(b) {
                        if edges_improperly_intersect(first_edge, second_edge, scratch) {
                            return Err(PolygonError::InvalidTriangulation.into());
                        }
                    }
                }
                // Edge tests alone miss strict containment. Skip equal source vertices,
                // but treat every other near-boundary point conservatively as contact.
                for (inner, outer) in [(a, b), (b, a)] {
                    for index in inner {
                        if !outer.contains(&index)
                            && point_may_be_in_triangle(
                                scratch[index].point,
                                outer,
                                scratch,
                                winding,
                            )
                        {
                            return Err(PolygonError::InvalidTriangulation.into());
                        }
                    }
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
fn validate_edge_incidence<C>(
    scratch: &mut [CornerScratch],
    triangles: &[[usize; 3]],
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<usize, TriangulationError<C>> {
    let mut edges = 0_usize;
    let count = scratch.len();
    for triangle in triangles {
        let triangle = run_action(control, || Ok(*triangle))?;
        for [a, b] in triangle_edges(triangle) {
            let interior = run_action(control, || {
                if ring_next(a, count) == b {
                    if scratch[a].next != 0 {
                        return Err(PolygonError::InvalidTriangulation.into());
                    }
                    scratch[a].next = 1;
                    return Ok(false);
                }
                if ring_next(b, count) == a {
                    return Err(PolygonError::InvalidTriangulation.into());
                }
                Ok(true)
            })?;
            let mut same = 0;
            let mut opposite = 0;
            if interior {
                for other in triangles {
                    run_action(control, || {
                        for [c, d] in triangle_edges(*other) {
                            same += usize::from(a == c && b == d);
                            opposite += usize::from(a == d && b == c);
                        }
                        if same > 1 || opposite > 1 {
                            return Err(PolygonError::InvalidTriangulation.into());
                        }
                        Ok(())
                    })?;
                }
            }
            run_action(control, || {
                if interior {
                    if same != 1 || opposite != 1 {
                        return Err(PolygonError::InvalidTriangulation.into());
                    }
                    if a > b {
                        return Ok(()); // Count each opposite interior pair once.
                    }
                }
                edges = edges
                    .checked_add(1)
                    .ok_or(PolygonError::InvalidTriangulation)?;
                Ok(())
            })?;
        }
    }
    for corner in scratch {
        run_action(control, || {
            if corner.next != 1 {
                return Err(PolygonError::InvalidTriangulation.into());
            }
            Ok(())
        })?;
    }
    Ok(edges)
}

#[cfg(test)]
fn validate_disk_connectivity<C>(
    scratch: &mut [CornerScratch],
    triangles: &[[usize; 3]],
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<(), TriangulationError<C>> {
    // Queue entries occupy the unused ear-link field in the same n scratch slots.
    // Each triangle is enqueued once; scanning its possible neighbors costs O(n).
    run_action(control, || {
        scratch[0].previous = 0;
        scratch[0].active = true;
        Ok(())
    })?;
    let mut head = 0;
    let mut tail = 1;
    while head < tail {
        let triangle = run_action(control, || {
            let triangle = triangles[scratch[head].previous];
            head += 1;
            Ok(triangle)
        })?;
        for (other, neighbor) in triangles.iter().enumerate() {
            run_action(control, || {
                if scratch[other].active {
                    return Ok(());
                }
                let adjacent = triangle_edges(triangle).iter().any(|&[a, b]| {
                    triangle_edges(*neighbor)
                        .iter()
                        .any(|&[c, d]| a == d && b == c)
                });
                if adjacent {
                    scratch[other].active = true;
                    scratch[tail].previous = other;
                    tail += 1;
                }
                Ok(())
            })?;
        }
    }
    run_action(control, || {
        if tail != triangles.len() {
            return Err(PolygonError::InvalidTriangulation.into());
        }
        Ok(())
    })
}

fn triangle_edges([a, b, c]: [usize; 3]) -> [[usize; 2]; 3] {
    [[a, b], [b, c], [c, a]]
}

#[cfg(test)]
fn ring_next(index: usize, count: usize) -> usize {
    if index == count - 1 { 0 } else { index + 1 }
}

fn edges_improperly_intersect(
    [a, b]: [usize; 2],
    [c, d]: [usize; 2],
    scratch: &[CornerScratch],
) -> bool {
    if (a == c && b == d) || (a == d && b == c) {
        return false; // Joining the ears establishes the opposite incidence of shared edges.
    }
    let shared = if a == c {
        Some((a, b, d))
    } else if a == d {
        Some((a, b, c))
    } else if b == c {
        Some((b, a, d))
    } else if b == d {
        Some((b, a, c))
    } else {
        None
    };
    if let Some((origin, first, second)) = shared {
        let origin = scratch[origin].point;
        let first = scratch[first].point;
        let second = scratch[second].point;
        return orient(origin, first, second).abs() <= DETERMINANT_TOLERANCE
            && dot3(subtract3(first, origin), subtract3(second, origin)) >= 0.0;
    }
    segments_may_intersect(
        scratch[a].point,
        scratch[b].point,
        scratch[c].point,
        scratch[d].point,
    )
}

fn point_may_be_in_triangle(
    point: [f64; 3],
    [a, b, c]: [usize; 3],
    scratch: &[CornerScratch],
    winding: f64,
) -> bool {
    winding * orient(scratch[a].point, scratch[b].point, point) >= -DETERMINANT_TOLERANCE
        && winding * orient(scratch[b].point, scratch[c].point, point) >= -DETERMINANT_TOLERANCE
        && winding * orient(scratch[c].point, scratch[a].point, point) >= -DETERMINANT_TOLERANCE
}

fn corner_turn(index: usize, scratch: &[CornerScratch]) -> f64 {
    let corner = &scratch[index];
    orient(
        scratch[corner.previous].point,
        corner.point,
        scratch[corner.next].point,
    )
}

fn orient(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let [left, right] = orient_products(a, b, c);
    left - right
}

fn orient_products(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 2] {
    [(b[0] - a[0]) * (c[1] - a[1]), (b[1] - a[1]) * (c[0] - a[0])]
}

fn segments_may_intersect(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> bool {
    for axis in [0, 1] {
        if a[axis].max(b[axis]) + DISTANCE_TOLERANCE < c[axis].min(d[axis])
            || c[axis].max(d[axis]) + DISTANCE_TOLERANCE < a[axis].min(b[axis])
        {
            return false;
        }
    }
    // For overlapping boxes, accept separation only with a confident same-side
    // predicate. Treating uncertain determinants as ordinary collinearity plus an
    // endpoint test could miss a crossing between two very short segments.
    !same_side(orient(a, b, c), orient(a, b, d)) && !same_side(orient(c, d, a), orient(c, d, b))
}

fn same_side(first: f64, second: f64) -> bool {
    (first > DETERMINANT_TOLERANCE && second > DETERMINANT_TOLERANCE)
        || (first < -DETERMINANT_TOLERANCE && second < -DETERMINANT_TOLERANCE)
}

fn subtract3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[derive(Default)]
struct AreaSum {
    sum: f64,
    correction: f64,
}

impl AreaSum {
    fn add(&mut self, value: f64) {
        let next = self.sum + value;
        self.correction += if self.sum.abs() >= value.abs() {
            (self.sum - next) + value
        } else {
            (value - next) + self.sum
        };
        self.sum = next;
    }

    fn total(&self) -> f64 {
        self.sum + self.correction
    }
}

fn check_area_agreement<C>(
    area: AreaSum,
    signed_area: f64,
    count: usize,
    control: &mut impl FnMut(WorkEvent) -> Result<(), C>,
) -> Result<(), TriangulationError<C>> {
    run_action(control, || {
        if (area.total() - signed_area).abs() > DETERMINANT_TOLERANCE * count as f64 {
            return Err(PolygonError::InvalidTriangulation.into());
        }
        Ok(())
    })
}

#[cfg(test)]
#[path = "triangulation/action_tests.rs"]
mod action_tests;

#[cfg(test)]
#[path = "triangulation/postflight_tests.rs"]
mod postflight_tests;

#[cfg(test)]
#[path = "triangulation/semantic_tests.rs"]
mod semantic_tests;

#[cfg(test)]
#[path = "triangulation/cancellation_tests.rs"]
mod cancellation_tests;

#[cfg(test)]
mod tests {
    use super::action_tests::record_event;
    use super::*;
    use std::collections::BTreeMap;

    const CONCAVE: [[f64; 3]; 5] = [
        [0.0, 0.0, 0.0],
        [3.0, 0.0, 0.0],
        [3.0, 3.0, 0.0],
        [1.5, 1.0, 0.0],
        [0.0, 3.0, 0.0],
    ];
    const CORNERS: [usize; 5] = [17, 4, 90, 2, 31];
    const CONVEX: [[f64; 3]; 5] = [
        [7.0, 0.0, 0.0],
        [7.0, 2.0, 0.0],
        [7.0, 3.0, 1.0],
        [7.0, 1.0, 3.0],
        [7.0, -1.0, 1.0],
    ];

    fn run(positions: &[[f64; 3]], corners: &[usize]) -> Vec<[usize; 3]> {
        let mut scratch = vec![CornerScratch::default(); positions.len()];
        let mut output = vec![[usize::MAX; 3]; positions.len() - 2];
        let mut events = Vec::new();
        let count = triangulate_polygon(
            positions,
            PLANAR_TOLERANCE_F64,
            &mut scratch,
            &mut output,
            &mut |event| {
                record_event(&mut events, event);
                Ok::<_, ()>(())
            },
        )
        .expect("valid simple ring");
        assert_eq!(count, positions.len() - 2);
        assert_eq!(events.first(), Some(&WorkEvent::Checkpoint));
        assert_eq!(events.last(), Some(&WorkEvent::Checkpoint));
        output
            .into_iter()
            .map(|row| row.map(|i| corners[i]))
            .collect()
    }

    fn verify(positions: &[[f64; 3]], corners: &[usize], triangles: &[[usize; 3]]) {
        let mut polygon_normal = [0.0; 3];
        for index in 1..positions.len() - 1 {
            let normal = cross3(
                subtract3(positions[index], positions[0]),
                subtract3(positions[index + 1], positions[0]),
            );
            polygon_normal = std::array::from_fn(|axis| polygon_normal[axis] + normal[axis]);
        }
        let mut triangle_normal = [0.0; 3];
        let mut edges = BTreeMap::<(usize, usize), usize>::new();
        let mut used = vec![false; corners.len()];
        for triangle in triangles {
            let [a, b, c] = triangle.map(|corner| {
                let index = corners.iter().position(|&value| value == corner).unwrap();
                used[index] = true;
                index
            });
            assert!(a != b && b != c && c != a);
            let normal = cross3(
                subtract3(positions[b], positions[a]),
                subtract3(positions[c], positions[a]),
            );
            assert!(dot3(normal, polygon_normal) > 0.0, "source winding");
            triangle_normal = std::array::from_fn(|axis| triangle_normal[axis] + normal[axis]);
            for edge in [(a, b), (b, c), (c, a)] {
                *edges.entry(edge).or_default() += 1;
            }
        }
        for axis in 0..3 {
            assert!((triangle_normal[axis] - polygon_normal[axis]).abs() < 1.0e-10);
        }
        assert!(
            used.into_iter().all(|used| used),
            "all source corners retained"
        );
        for index in 0..corners.len() {
            let next = (index + 1) % corners.len();
            assert_eq!(edges.remove(&(index, next)), Some(1), "directed boundary");
            assert!(!edges.contains_key(&(next, index)), "no reversed boundary");
        }
        for (&(a, b), &count) in &edges {
            assert_eq!(count, 1);
            assert_eq!(edges.get(&(b, a)), Some(&1), "opposite interior pair");
        }
        assert_eq!(
            corners.len() + triangles.len(),
            corners.len() + edges.len() / 2 + 1
        );
    }

    #[test]
    fn concave_area_winding_and_source_corner_mapping() {
        verify(
            &CONCAVE[..3],
            &CORNERS[..3],
            &run(&CONCAVE[..3], &CORNERS[..3]),
        );
        let triangles = run(&CONCAVE, &CORNERS);
        verify(&CONCAVE, &CORNERS, &triangles);
        assert_eq!(triangles, run(&CONCAVE, &CORNERS), "deterministic");
        let mut reversed_positions = CONCAVE;
        let mut reversed_corners = CORNERS;
        reversed_positions.reverse();
        reversed_corners.reverse();
        verify(
            &reversed_positions,
            &reversed_corners,
            &run(&reversed_positions, &reversed_corners),
        );
    }

    #[test]
    fn convex_ring_emits_exact_ear_order_with_bounded_fan_actions() {
        let mut reversed_positions = CONVEX;
        reversed_positions.reverse();

        // Projection takes 28 leaves, convex admission 6, and emission 4.
        let mut expected_events = vec![WorkEvent::Checkpoint];
        expected_events.extend([WorkEvent::Begin, WorkEvent::Complete].repeat(38));
        expected_events.push(WorkEvent::Checkpoint);
        for positions in [CONVEX, reversed_positions] {
            let mut scratch = [CornerScratch::default(); 5];
            let mut output = [[usize::MAX; 3]; 3];
            let mut events = Vec::new();
            let written = triangulate_polygon(
                &positions,
                PLANAR_TOLERANCE_F64,
                &mut scratch,
                &mut output,
                &mut |event| {
                    record_event(&mut events, event);
                    Ok::<_, ()>(())
                },
            )
            .expect("strictly convex ring");
            assert_eq!(written, 3);
            assert_eq!(output, [[4, 0, 1], [4, 1, 2], [4, 2, 3]]);
            assert_eq!(events, expected_events);

            let mut postflight_scratch = [CornerScratch::default(); 5];
            validate_polygon_triangulation(
                &positions,
                &output,
                &mut postflight_scratch,
                &mut |_| Ok::<_, ()>(()),
            )
            .expect("independent postflight accepts the convex fan");
        }
    }

    #[test]
    fn arbitrary_3d_plane_and_dominant_projection_axes() {
        for positions in [
            CONCAVE.map(|[x, y, _]| [7.0, x, y]),
            CONCAVE.map(|[x, y, _]| [x, 7.0, y]),
            CONCAVE.map(|[x, y, _]| [x + 5.0, y - 4.0, 2.0 * x - 3.0 * y + 8.0]),
        ] {
            verify(&positions, &CORNERS, &run(&positions, &CORNERS));
        }
    }

    #[test]
    fn collinear_boundary_corners_are_retained() {
        let positions = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [3.0, 3.0, 0.0],
            [0.0, 3.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let corners = [9, 8, 7, 6, 5, 4, 3];
        verify(&positions, &corners, &run(&positions, &corners));
        let reversed = positions.into_iter().rev().collect::<Vec<_>>();
        verify(&reversed, &corners, &run(&reversed, &corners));

        let concave_chain = [
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 4.0, 0.0],
            [3.0, 4.0, 0.0],
            [3.0, 1.0, 0.0],
            [2.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 4.0, 0.0],
            [0.0, 4.0, 0.0],
        ];
        let corners = [0, 1, 2, 3, 4, 5, 6, 7, 8];
        verify(&concave_chain, &corners, &run(&concave_chain, &corners));
    }

    #[test]
    fn multiple_reflex_corners_update_neighbor_ears() {
        // Eberly's section 2 example exercises successive reflex-to-convex changes.
        let positions = [
            [3.0, 48.0, 0.0],
            [52.0, 8.0, 0.0],
            [99.0, 50.0, 0.0],
            [138.0, 25.0, 0.0],
            [175.0, 77.0, 0.0],
            [131.0, 72.0, 0.0],
            [111.0, 113.0, 0.0],
            [72.0, 43.0, 0.0],
            [26.0, 55.0, 0.0],
            [29.0, 100.0, 0.0],
        ];
        let corners = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        verify(&positions, &corners, &run(&positions, &corners));
        let reversed = positions.into_iter().rev().collect::<Vec<_>>();
        verify(&reversed, &corners, &run(&reversed, &corners));
    }

    #[test]
    fn normalization_avoids_overflow_and_preserves_small_offsets() {
        let square = [
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ];
        let corners = [0, 1, 2, 3];
        let expected = run(&square, &corners);
        for scale in [1.0e-310, 1.0e-200, 1.0e200, f64::MAX] {
            let positions = square.map(|point| point.map(|value| value * scale));
            assert_eq!(run(&positions, &corners), expected);
        }
        let translated = square.map(|[x, y, z]| [1.0e15 + x, -1.0e15 + y, z]);
        assert_eq!(run(&translated, &corners), expected);
    }

    fn reject(positions: &[[f64; 3]]) -> PolygonError {
        let mut scratch = vec![CornerScratch::default(); positions.len()];
        let mut output = vec![[usize::MAX; 3]; positions.len().saturating_sub(2)];
        let mut events = Vec::new();
        match triangulate_polygon(
            positions,
            PLANAR_TOLERANCE_F64,
            &mut scratch,
            &mut output,
            &mut |event| {
                record_event(&mut events, event);
                Ok::<_, ()>(())
            },
        ) {
            Err(TriangulationError::Polygon(error)) => {
                if positions.len() >= 3 {
                    assert_eq!(events.last(), Some(&WorkEvent::Complete));
                } else {
                    assert!(events.is_empty(), "shape rejection precedes kernel entry");
                }
                error
            }
            other => panic!("expected geometry rejection, got {other:?}"),
        }
    }

    #[test]
    fn malformed_and_unsupported_rings_are_rejected() {
        assert_eq!(reject(&CONCAVE[..2]), PolygonError::TooFewCorners);
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut positions = CONCAVE;
            positions[2][1] = value;
            assert_eq!(reject(&positions), PolygonError::NonFinite { corner: 2 });
        }
        let mut positions = CONCAVE;
        positions[4] = positions[0];
        assert!(matches!(
            reject(&positions),
            PolygonError::CoincidentCorners { .. } | PolygonError::NonSimple { .. }
        ));
        let collinear = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
        assert_eq!(reject(&collinear), PolygonError::Degenerate);
        let mut positions = CONCAVE;
        positions[3][2] = 1.0e-4;
        assert!(matches!(reject(&positions), PolygonError::NonPlanar { .. }));
    }

    #[test]
    fn crossing_touching_and_overlapping_boundaries_are_rejected() {
        for positions in [
            vec![
                [0.0, 0.0, 0.0],
                [3.0, 3.0, 0.0],
                [0.0, 3.0, 0.0],
                [3.0, 0.0, 0.0],
            ],
            vec![
                [0.0, 0.0, 0.0],
                [3.0, 0.0, 0.0],
                [3.0, 3.0, 0.0],
                [1.5, 0.0, 0.0],
                [0.0, 3.0, 0.0],
            ],
            vec![
                [0.0, 0.0, 0.0],
                [3.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 3.0, 0.0],
                [0.0, 3.0, 0.0],
            ],
            // A star also has consistent nonzero local turns. The ring must be simple.
            vec![
                [0.0, 3.0, 0.0],
                [2.0, -2.0, 0.0],
                [-3.0, 1.0, 0.0],
                [3.0, 1.0, 0.0],
                [-2.0, -2.0, 0.0],
            ],
        ] {
            assert!(matches!(reject(&positions), PolygonError::NonSimple { .. }));
        }
        assert!(segments_may_intersect(
            [0.0, 0.0, 0.0],
            [1.0e-10, 0.0, 0.0],
            [0.5e-10, -1.0e-4, 0.0],
            [0.5e-10, 1.0e-4, 0.0],
        ));
    }

    #[test]
    fn insufficient_capacity_does_not_touch_output() {
        let sentinel = [usize::MAX; 3];
        let mut output = [sentinel; 4];
        let mut short_scratch = [CornerScratch::default(); 4];
        let mut control = |_| Ok::<_, ()>(());
        assert_eq!(
            triangulate_polygon(
                &CONCAVE,
                PLANAR_TOLERANCE_F64,
                &mut short_scratch,
                &mut output,
                &mut control
            ),
            Err(TriangulationError::Polygon(
                PolygonError::InsufficientScratch
            )),
        );
        assert_eq!(output, [sentinel; 4]);
        let mut scratch = [CornerScratch::default(); 6];
        assert_eq!(
            triangulate_polygon(
                &CONCAVE,
                PLANAR_TOLERANCE_F64,
                &mut scratch,
                &mut output[..2],
                &mut control
            ),
            Err(TriangulationError::Polygon(
                PolygonError::InsufficientOutput
            )),
        );
        assert_eq!(output, [sentinel; 4]);
        triangulate_polygon(
            &CONCAVE,
            PLANAR_TOLERANCE_F64,
            &mut scratch,
            &mut output,
            &mut control,
        )
        .unwrap();
        assert_eq!(output[3], sentinel);
        assert!(!scratch[5].active);
    }

    #[test]
    fn every_control_abort_withholds_a_successful_candidate() {
        for positions in [CONCAVE, CONVEX] {
            let mut scratch = [CornerScratch::default(); 5];
            let mut output = [[usize::MAX; 3]; 3];
            let mut baseline = Vec::new();
            triangulate_polygon(
                &positions,
                PLANAR_TOLERANCE_F64,
                &mut scratch,
                &mut output,
                &mut |event| {
                    record_event(&mut baseline, event);
                    Ok::<_, usize>(())
                },
            )
            .unwrap();
            let original = positions;
            for stop in 0..baseline.len() {
                let mut events = Vec::new();
                let result = triangulate_polygon(
                    &positions,
                    PLANAR_TOLERANCE_F64,
                    &mut scratch,
                    &mut output,
                    &mut |event| {
                        record_event(&mut events, event);
                        if events.len() == stop + 1 {
                            Err(stop)
                        } else {
                            Ok(())
                        }
                    },
                );
                assert_eq!(result, Err(TriangulationError::Control(stop)));
                assert_eq!(events, baseline[..=stop], "exact admitted/completed prefix");
                assert_eq!(positions, original);
            }
        }
    }
}
