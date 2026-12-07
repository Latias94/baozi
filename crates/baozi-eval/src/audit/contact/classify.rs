use super::ContactAuditConfig;
use super::control::{Work, WorkResult};
use super::distance::{self, Witness};
use super::extract::Body;
use super::math::{Bounds, Point};
use super::mating::{Active, Relations};
use super::occupancy;
use super::report::{
    ContactAnalysis,
    ContactClassification::{self, Contact, Intersecting, NearGap, Unknown},
    ContactPairReport,
    ContactUnknownReason::{self, DegenerateGeometry, NumericIndeterminate},
};
use super::tri_tri::{self, Kind};

const FLUSH_PENETRATION_EPSILON_M: f64 = 1e-9;
const MAX_FLUSH_PENETRATION_EPSILON_M: f64 = 1e-8;

#[derive(Clone, Copy, Default)]
struct Observation {
    touched: bool,
    material_side: Option<Result<f64, ContactUnknownReason>>,
}

pub(super) fn workspace(body: &Body) -> [usize; 2] {
    // Component observations are freed before contact-zone attribution begins.
    [
        body.components.len() * size_of::<Observation>(),
        body.triangles.len(),
    ]
}

pub(super) fn is_candidate(a: &Body, b: &Body, threshold: f64) -> bool {
    a.unbounded
        || b.unbounded
        || a.bounds
            .zip(b.bounds)
            .is_some_and(|(a, b)| a.distance_lower(b) <= threshold)
}

pub(super) fn pair(
    report: &mut ContactPairReport,
    [a, b]: [&Body; 2],
    config: &ContactAuditConfig,
    analysis: &mut ContactAnalysis,
    relations: &mut Relations,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let identities = [
        analysis.report.bodies[report.body_a],
        analysis.report.bodies[report.body_b],
    ];
    report.error_bound_m = a
        .bounds
        .into_iter()
        .chain(b.bounds)
        .map(Bounds::error_bound)
        .fold(0.0, f64::max);
    let flush_epsilon = (FLUSH_PENETRATION_EPSILON_M + 4.0 * report.error_bound_m)
        .min(MAX_FLUSH_PENETRATION_EPSILON_M);
    let [a_components, b_components] = [observations(a, work)?, observations(b, work)?];
    let mut query = Query {
        report,
        bodies: [a, b],
        components: [a_components, b_components],
        analysis,
        surface_witness: None,
        crossing_witness: None,
        flush_epsilon,
    };
    query.surfaces(config.contact_tolerance_meters, work)?;
    if query.report.classification != Intersecting {
        query.occupancy(work)?;
    }
    let report = query.report;
    let analysis = query.analysis;
    for buffer in query.components {
        work.release(buffer);
    }
    if report.classification == Intersecting {
        return Ok(());
    }
    if let Some(reason) = a.problem.or(b.problem) {
        report.unknown(reason);
    }
    if report.classification == Unknown {
        return Ok(());
    }
    if let Some((_, point)) = query.surface_witness {
        record(
            report,
            Witness {
                a: point,
                b: point,
                distance: 0.0,
            },
        );
        report.classification = Contact;
    } else {
        let candidate = a.tree.nearest_pair(
            &b.tree,
            [&a.triangles, &b.triangles],
            config.near_gap_threshold_meters,
            work,
        )?;
        match candidate {
            Ok(None) => return Ok(()),
            Err(_) => {
                report.unknown(NumericIndeterminate);
                return Ok(());
            }
            Ok(Some(nearest)) => {
                record(report, nearest.witness);
                report.error_bound_m = report.error_bound_m.max(
                    (nearest.upper - nearest.witness.distance)
                        .max(nearest.witness.distance - nearest.lower),
                );
                if nearest.upper <= config.contact_tolerance_meters {
                    report.classification = Contact;
                } else if nearest.lower > config.contact_tolerance_meters {
                    report.classification = NearGap;
                } else {
                    report.unknown(NumericIndeterminate);
                    return Ok(());
                }
            }
        }
    }
    let mut active = relations.start_pair(
        identities,
        report.classification,
        [
            report.min_surface_distance_m.unwrap_or(0.0),
            config.contact_tolerance_meters,
        ],
        &mut analysis.report.diagnostics,
        work,
    )?;
    let limit = if report.classification == Contact {
        config.contact_tolerance_meters
    } else {
        config.near_gap_threshold_meters
    };
    attribute_zones(report, [a, b], limit, analysis, &mut active, work)
}

fn observations(body: &Body, work: &mut Work<'_>) -> WorkResult<Vec<Observation>> {
    let mut observations = work.vec(body.components.len())?;
    for _ in &body.components {
        work.step()?;
        observations.push(Observation::default());
    }
    Ok(observations)
}

struct Query<'a> {
    report: &'a mut ContactPairReport,
    bodies: [&'a Body; 2],
    components: [Vec<Observation>; 2],
    analysis: &'a mut ContactAnalysis,
    surface_witness: Option<([usize; 2], Point)>,
    crossing_witness: Option<[usize; 2]>,
    flush_epsilon: f64,
}

impl Query<'_> {
    fn surfaces(&mut self, tolerance: f64, work: &mut Work<'_>) -> WorkResult<()> {
        let [a, b] = self.bodies;
        a.tree
            .visit_pairs(&b.tree, tolerance, work, |left, right, work| {
                let (a, b) = (&a.triangles[left], &b.triangles[right]);
                if !a.bounds.overlaps(b.bounds) {
                    return Ok(());
                }
                work.check_triangle()?;
                let hit = match tri_tri::intersect(a, b, self.flush_epsilon) {
                    Ok(Some(hit)) => hit,
                    Ok(None) => return Ok(()),
                    Err(_) => {
                        self.report.unknown(NumericIndeterminate);
                        return Ok(());
                    }
                };
                let ids = [a.attribution, b.attribution];
                let point = hit.points[0];
                let before = self.surface_witness;
                if before.is_none_or(|(key, _)| ids < key) {
                    self.surface_witness = Some((ids, point));
                }
                self.components[0][a.component].touched = true;
                self.components[1][b.component].touched = true;
                let overlap = match hit.kind {
                    Kind::Crossing => true,
                    Kind::CoplanarArea { aligned } => {
                        if self.bodies[0].closed && self.bodies[1].closed {
                            let left = self.material_side(0, a.component, work)?;
                            let right = self.material_side(1, b.component, work)?;
                            match (left, right) {
                                (Ok(left), Ok(right)) => aligned == (left == right),
                                (Err(reason), _) | (_, Err(reason)) => {
                                    self.report.unknown(reason);
                                    false
                                }
                            }
                        } else {
                            false
                        }
                    }
                    Kind::Touch => false,
                };
                if overlap {
                    if self.crossing_witness.is_none_or(|key| ids < key) {
                        self.crossing_witness = Some(ids);
                        record(
                            self.report,
                            Witness {
                                a: point,
                                b: point,
                                distance: 0.0,
                            },
                        );
                        self.report.unknown_reason = None;
                        self.report.classification = Intersecting;
                    }
                    for id in ids {
                        self.analysis.mark_triangle(id, Intersecting);
                    }
                } else if !self.bodies[0].closed || !self.bodies[1].closed {
                    self.report.unknown(DegenerateGeometry);
                }
                Ok(())
            })
    }

    fn material_side(
        &mut self,
        side: usize,
        component: usize,
        work: &mut Work<'_>,
    ) -> WorkResult<Result<f64, ContactUnknownReason>> {
        let observed = &mut self.components[side][component].material_side;
        if let Some(orientation) = *observed {
            return Ok(orientation);
        }
        let orientation = occupancy::material_side(self.bodies[side], component, work)?;
        *observed = Some(orientation);
        Ok(orientation)
    }

    fn occupancy(&mut self, work: &mut Work<'_>) -> WorkResult<()> {
        for side in [0, 1] {
            let (source, target) = (self.bodies[side], self.bodies[1 - side]);
            for (index, component) in source.components.iter().enumerate() {
                work.step()?;
                let touched = self.components[side][index].touched;
                match occupancy::probe(
                    component,
                    source,
                    target,
                    touched,
                    self.flush_epsilon,
                    work,
                )? {
                    Ok(Some(witness)) if !touched || source.closed => {
                        self.report.classification = Intersecting;
                        self.report.unknown_reason = None;
                        self.report.min_surface_distance_m = self.surface_witness.map(|_| 0.0);
                        self.report.containment_clearance_m = Some(witness.distance);
                        let witness = if side == 0 { witness } else { witness.flip() };
                        self.report.witness_a = Some(witness.a);
                        self.report.witness_b = Some(witness.b);
                        if self.surface_witness.is_none() {
                            self.analysis.mark_body(self.report.body_a, Intersecting);
                            self.analysis.mark_body(self.report.body_b, Intersecting);
                        } else {
                            for triangle in &source.triangles[component.triangles.clone()] {
                                work.step()?;
                                self.analysis
                                    .mark_triangle(triangle.attribution, Intersecting);
                            }
                            self.analysis.mark_body(
                                [self.report.body_b, self.report.body_a][side],
                                Intersecting,
                            );
                        }
                        return Ok(());
                    }
                    Ok(Some(_)) => self.report.unknown(DegenerateGeometry),
                    Err(reason) => self.report.unknown(reason),
                    Ok(None) => {}
                }
            }
        }
        if self.report.classification != Intersecting
            && let Some((_, point)) = self.surface_witness
        {
            record(
                self.report,
                Witness {
                    a: point,
                    b: point,
                    distance: 0.0,
                },
            );
        }
        Ok(())
    }
}

fn attribute_zones(
    report: &mut ContactPairReport,
    [a, b]: [&Body; 2],
    limit: f64,
    analysis: &mut ContactAnalysis,
    active: &mut Active<'_>,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let mut marked_a = zone_marks(a, work)?;
    let mut marked_b = zone_marks(b, work)?;
    let mut found = false;
    let proof_radius = active.proof_radius;
    a.tree
        .visit_pairs(&b.tree, limit, work, |left, right, work| {
            let (a, b) = (&a.triangles[left], &b.triangles[right]);
            let lower = a.bounds.distance_lower(b.bounds);
            if lower > limit {
                return Ok(());
            }
            let prove = active.is_active() && lower <= proof_radius;
            work.check_triangle()?;
            let hit = match tri_tri::intersect(a, b, 0.0) {
                Ok(hit) => hit,
                Err(_) => {
                    if prove {
                        active.reject();
                    }
                    return Ok(());
                }
            };
            let mut marked = hit.is_some();
            if let Some(hit) = &hit {
                for &point in &hit.points[..hit.len] {
                    active.observe(
                        Witness {
                            a: point,
                            b: point,
                            distance: 0.0,
                        },
                        work,
                    )?;
                }
            }
            if !marked || prove {
                match distance::triangles(a, b) {
                    Ok(zone) => {
                        marked |= zone.upper <= limit;
                        if prove {
                            active.observe_features(&zone, [a, b], work)?;
                        }
                    }
                    Err(_) if prove => active.reject(),
                    Err(_) => (),
                }
            }
            if marked {
                marked_a[left] = 1;
                marked_b[right] = 1;
                found = true;
            }
            Ok(())
        })?;
    if limit < proof_radius && active.is_active() {
        // Proof can include zones beyond the reporting limit for a tightly scoped query.
        a.tree
            .visit_pairs_while(&b.tree, proof_radius, work, |left, right, work| {
                if !active.check_candidate(work)? {
                    return Ok(false);
                }
                let (a, b) = (&a.triangles[left], &b.triangles[right]);
                let lower = a.bounds.distance_lower(b.bounds);
                if lower > limit && lower <= proof_radius {
                    match distance::triangles(a, b) {
                        Ok(zone) => active.observe_features(&zone, [a, b], work)?,
                        Err(_) => active.reject(),
                    }
                }
                Ok(active.is_active())
            })?;
    }
    report.exempted_mating = found && active.is_active();
    let mark = if report.exempted_mating {
        Contact
    } else {
        report.classification
    };
    apply_zone_marks(a, &marked_a, mark, analysis, work)?;
    apply_zone_marks(b, &marked_b, mark, analysis, work)?;
    work.release(marked_a);
    work.release(marked_b);
    Ok(())
}

fn zone_marks(body: &Body, work: &mut Work<'_>) -> WorkResult<Vec<u8>> {
    let mut marks = work.vec(body.triangles.len())?;
    for _ in &body.triangles {
        work.step()?;
        marks.push(0);
    }
    Ok(marks)
}

fn apply_zone_marks(
    body: &Body,
    marks: &[u8],
    mark: ContactClassification,
    analysis: &mut ContactAnalysis,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    for (triangle, &marked) in body.triangles.iter().zip(marks) {
        work.step()?;
        if marked != 0 {
            analysis.mark_triangle(triangle.attribution, mark);
        }
    }
    Ok(())
}

fn record(report: &mut ContactPairReport, witness: Witness) {
    report.min_surface_distance_m = Some(witness.distance);
    report.witness_a = Some(witness.a);
    report.witness_b = Some(witness.b);
}
