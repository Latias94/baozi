use super::control::{Work, WorkResult};
use super::distance::Witness;
use super::extract::Body;
use super::math::{Bounds, Point, Segment, add_scaled, max_abs, midpoint, sub};
use super::predicates::Indeterminate;
use super::report::ContactUnknownReason::{self, DegenerateGeometry, NumericIndeterminate};
use super::shells::Component;
use super::tri_tri::{self, line_hit, opposite, project, side_of_edges};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OccupancyMode {
    FlatSurface,
    Separated,
    PositiveUnion,
}

#[derive(Clone, Copy)]
enum ShellSelection {
    All,
    Except(usize),
    Only(usize),
}

impl ShellSelection {
    fn includes(self, component: usize) -> bool {
        match self {
            Self::All => true,
            Self::Except(index) => component != index,
            Self::Only(index) => component == index,
        }
    }

    fn bounds(self, body: &Body) -> Option<Bounds> {
        match self {
            Self::Only(index) => Some(body.components[index].bounds),
            Self::All | Self::Except(_) => body.bounds,
        }
    }
}

pub(super) fn material_side(
    body: &Body,
    component: usize,
    work: &mut Work<'_>,
) -> WorkResult<Result<f64, ContactUnknownReason>> {
    let shell = &body.components[component];
    match verify_occupancy(body, work)? {
        Ok(OccupancyMode::Separated) => {}
        Ok(OccupancyMode::PositiveUnion) => return Ok(Ok(shell.winding)),
        Ok(OccupancyMode::FlatSurface) => return Ok(Err(DegenerateGeometry)),
        Err(reason) => return Ok(Err(reason)),
    }
    let point = body.triangles[shell.triangles.start].points[0];
    Ok(
        parity(body, point, ShellSelection::Except(component), work)?
            .map(|nested| {
                if nested {
                    -shell.winding
                } else {
                    shell.winding
                }
            })
            .map_err(|_| NumericIndeterminate),
    )
}

pub(super) fn probe(
    shell: &Component,
    source: &Body,
    target: &Body,
    touching: bool,
    flush_epsilon: f64,
    work: &mut Work<'_>,
) -> WorkResult<Result<Option<Witness>, ContactUnknownReason>> {
    let Some(target_bounds) = target.bounds else {
        return Ok(Ok(None));
    };
    if !target_bounds.overlaps(shell.bounds) {
        return Ok(Ok(None));
    }
    if !target.closed && touching {
        return Ok(Err(DegenerateGeometry));
    }
    let mode = match verify_occupancy(target, work)? {
        Ok(OccupancyMode::FlatSurface) => return Ok(Ok(None)),
        Ok(mode) => mode,
        Err(reason) => return Ok(Err(reason)),
    };
    if !touching {
        // Disjoint surfaces can enclose a whole component. Test that containment strictly.
        let point = source.triangles[shell.triangles.start].points[0];
        return test_point(target, mode, point, 0.0, work);
    }
    let mut uncertain = None;
    for triangle in &source.triangles[shell.triangles.clone()] {
        work.step()?;
        if !target_bounds.overlaps(triangle.bounds) {
            continue;
        }
        let [a, b, c] = triangle.points;
        let centroid = add_scaled(midpoint(a, b), sub(c, midpoint(a, b)), 1.0 / 3.0);
        let bounded_interpolants = triangle.bounds.error_bound() <= flush_epsilon;
        for (index, point) in [
            a,
            b,
            c,
            midpoint(a, b),
            midpoint(b, c),
            midpoint(c, a),
            centroid,
        ]
        .into_iter()
        .enumerate()
        {
            work.step()?;
            if index >= 3
                && !bounded_interpolants
                && !triangle.contains_point(point).unwrap_or(false)
            {
                continue;
            }
            match test_point(target, mode, point, flush_epsilon, work)? {
                Ok(Some(witness)) => return Ok(Ok(Some(witness))),
                Err(reason) => uncertain = Some(reason),
                Ok(None) => {}
            }
        }
    }
    Ok(uncertain.map_or(Ok(None), Err))
}

fn verify_occupancy(
    body: &Body,
    work: &mut Work<'_>,
) -> WorkResult<Result<OccupancyMode, ContactUnknownReason>> {
    if let Some(result) = body.occupancy.get() {
        return Ok(result);
    }
    let result = if body.closed {
        match separated_shells(body, work)? {
            Ok(true) => Ok(OccupancyMode::Separated),
            Ok(false) if body.all_shells_outward => Ok(OccupancyMode::PositiveUnion),
            Ok(false) => Err(DegenerateGeometry),
            Err(_) => Err(NumericIndeterminate),
        }
    } else {
        flat_surface(body, work)?.map(|()| OccupancyMode::FlatSurface)
    };
    body.occupancy.set(Some(result));
    Ok(result)
}

fn flat_surface(body: &Body, work: &mut Work<'_>) -> WorkResult<Result<(), ContactUnknownReason>> {
    if body.bounds.is_none_or(|bounds| !bounds.has_volume()) {
        return Ok(Ok(()));
    }
    let Some(plane) = body.triangles.first().filter(|_| body.problem.is_none()) else {
        return Ok(Err(DegenerateGeometry));
    };
    for triangle in &body.triangles[1..] {
        work.check_triangle()?;
        for point in triangle.points {
            match plane.plane_side(point) {
                Ok(0.0) => {}
                Ok(_) => return Ok(Err(DegenerateGeometry)),
                Err(_) => return Ok(Err(NumericIndeterminate)),
            }
        }
    }
    Ok(Ok(()))
}

fn separated_shells(body: &Body, work: &mut Work<'_>) -> WorkResult<Result<bool, Indeterminate>> {
    if body.components.len() < 2 {
        return Ok(Ok(true));
    }
    for (index, triangle) in body.triangles.iter().enumerate() {
        work.step()?;
        let mut separated = Ok(true);
        let clear = body.tree.visit_region(
            |bounds| triangle.bounds.overlaps(bounds),
            work,
            |other, work| {
                work.step()?;
                let other_triangle = &body.triangles[other];
                if other <= index
                    || triangle.component == other_triangle.component
                    || !triangle.bounds.overlaps(other_triangle.bounds)
                {
                    return Ok(true);
                }
                work.check_triangle()?;
                separated =
                    tri_tri::intersect(triangle, other_triangle, 0.0).map(|hit| hit.is_none());
                Ok(matches!(separated, Ok(true)))
            },
        )?;
        if !clear {
            return Ok(separated);
        }
    }
    Ok(Ok(true))
}

fn test_point(
    target: &Body,
    mode: OccupancyMode,
    point: Point,
    surface_epsilon: f64,
    work: &mut Work<'_>,
) -> WorkResult<Result<Option<Witness>, ContactUnknownReason>> {
    if !target
        .bounds
        .is_some_and(|bounds| bounds.contains_point(point))
    {
        return Ok(Ok(None));
    }
    if mode == OccupancyMode::Separated {
        return test_shells(target, ShellSelection::All, point, surface_epsilon, work);
    }
    let mut uncertain = None;
    for (index, shell) in target.components.iter().enumerate() {
        work.step()?;
        if !shell.bounds.contains_point(point) {
            continue;
        }
        // Another shell can enclose this point even when it lies on an internal face.
        match test_shells(
            target,
            ShellSelection::Only(index),
            point,
            surface_epsilon,
            work,
        )? {
            Ok(Some(witness)) => return Ok(Ok(Some(witness))),
            Ok(None) => {}
            Err(reason) => uncertain = Some(reason),
        }
    }
    Ok(uncertain.map_or(Ok(None), Err))
}

fn test_shells(
    target: &Body,
    shells: ShellSelection,
    point: Point,
    surface_epsilon: f64,
    work: &mut Work<'_>,
) -> WorkResult<Result<Option<Witness>, ContactUnknownReason>> {
    if surface_epsilon > 0.0 {
        let mut uncertain = false;
        let clear = target.tree.visit_region(
            |bounds| bounds.contains_point(point),
            work,
            |index, work| {
                work.step()?;
                let triangle = &target.triangles[index];
                if !shells.includes(triangle.component) || !triangle.bounds.contains_point(point) {
                    return Ok(true);
                }
                work.check_triangle()?;
                match triangle.contains_point(point) {
                    Ok(on_surface) => Ok(!on_surface),
                    Err(_) => {
                        uncertain = true;
                        Ok(true)
                    }
                }
            },
        )?;
        if !clear {
            return Ok(Ok(None));
        }
        if uncertain {
            return Ok(Err(NumericIndeterminate));
        }
    }
    let inside = match parity(target, point, shells, work)? {
        Ok(false) => return Ok(Ok(None)),
        Ok(true) => true,
        Err(_) if surface_epsilon > 0.0 => false,
        Err(_) => return Ok(Err(NumericIndeterminate)),
    };
    let horizon = if inside {
        f64::INFINITY
    } else {
        surface_epsilon
    };
    Ok(
        match target.tree.nearest_point(
            &target.triangles,
            point,
            horizon,
            |triangle| shells.includes(triangle.component),
            work,
        )? {
            Ok(Some(witness)) if witness.distance < surface_epsilon => Ok(None),
            Ok(Some(witness)) if inside && witness.distance > 0.0 => Ok(Some(witness)),
            _ => Err(NumericIndeterminate),
        },
    )
}

fn parity(
    body: &Body,
    point: Point,
    shells: ShellSelection,
    work: &mut Work<'_>,
) -> WorkResult<Result<bool, Indeterminate>> {
    let Some(bounds) = shells
        .bounds(body)
        .filter(|bounds| bounds.contains_point(point))
    else {
        return Ok(Ok(false));
    };
    let span = max_abs(sub(bounds.max, bounds.min));
    if !span.is_finite() {
        return Ok(Err(Indeterminate));
    }
    let mut certified = None;
    for axis in 0..3 {
        for [first, second] in [[0.371, 0.173], [-0.284, 0.437], [0.149, -0.329]] {
            work.step()?;
            let mut end = point;
            end[axis] = (bounds.max[axis] + span).max(bounds.max[axis].next_up());
            end[(axis + 1) % 3] = span.mul_add(first, point[(axis + 1) % 3]);
            end[(axis + 2) % 3] = span.mul_add(second, point[(axis + 2) % 3]);
            if !end.into_iter().all(f64::is_finite) {
                continue;
            }
            let ray = Segment::new(point, end);
            let mut odd = false;
            let clear_ray = body.tree.visit_region(
                |bounds| ray.overlaps(bounds),
                work,
                |index, work| {
                    work.step()?;
                    let triangle = &body.triangles[index];
                    if !shells.includes(triangle.component) || !ray.overlaps(triangle.bounds) {
                        return Ok(true);
                    }
                    work.check_triangle()?;
                    match ray_triangle(point, end, triangle) {
                        Ok(hit) => {
                            odd ^= hit;
                            Ok(true)
                        }
                        Err(_) => Ok(false),
                    }
                },
            )?;
            if clear_ray {
                if let Some(previous) = certified {
                    return Ok(if previous == odd {
                        Ok(odd)
                    } else {
                        Err(Indeterminate)
                    });
                }
                certified = Some(odd);
            }
        }
    }
    Ok(certified.ok_or(Indeterminate))
}

fn ray_triangle(
    start: Point,
    end: Point,
    triangle: &super::tri_tri::Triangle,
) -> Result<bool, Indeterminate> {
    let from = triangle.plane_side(start)?;
    let to = triangle.plane_side(end)?;
    if opposite(from, to) {
        return match line_hit(start, end, triangle)? {
            Some(true) => Ok(true),
            Some(false) => Err(Indeterminate),
            None => Ok(false),
        };
    }
    if from == 0.0 && to == 0.0 {
        return Err(Indeterminate);
    }
    for (side, point) in [(from, start), (to, end)] {
        if side == 0.0 {
            let axis = triangle.axis();
            if side_of_edges(
                triangle.points.map(|point| project(point, axis)),
                project(point, axis),
                triangle.normal[axis],
            )? {
                return Err(Indeterminate);
            }
        }
    }
    Ok(false)
}
