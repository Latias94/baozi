//! Parametric sketches, tangent fillets, and transformations in meters.

use std::f64::consts::FRAC_PI_2;

use super::normalize::{VERTEX_TOLERANCE, charge_validation, clean_ring, orient_ring};
use super::{
    BevelCorner, Point, Profile2D, check_point_capacity, delta, invalid_bevel, invalid_profile,
    length2, positive,
};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

/// A planar sketch with zero or more filled regions. A pattern can overlap itself
/// and algebra operations treat its regions as a union.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileSet2D {
    /// Each connected region has its own outer boundary and any interior holes.
    pub regions: Vec<Profile2D>,
}

impl From<Profile2D> for ProfileSet2D {
    fn from(profile: Profile2D) -> Self {
        Self {
            regions: vec![profile],
        }
    }
}

impl ProfileSet2D {
    /// Extracts the sole region for an operation such as extrusion.
    pub fn into_profile(mut self) -> Result<Profile2D, ModelError> {
        if self.regions.len() != 1 {
            return Err(invalid_profile(format!(
                "expected a single connected profile, found {} regions",
                self.regions.len()
            )));
        }
        Ok(self.regions.pop().expect("one region"))
    }
}

impl Profile2D {
    /// Creates a centered rectangle and bills validation and storage to `ledger`.
    pub fn rect_with_ledger(
        width: f64,
        height: f64,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        charge_points(ledger, 4, 0)?;
        charge_validation(ledger, 4)?;
        Self::rect(width, height)
    }

    /// Creates a regular polygon subject to the ledger's point and segment limits.
    pub fn regular_polygon_with_ledger(
        radius: f64,
        sides: u32,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        ledger.check_segments(sides)?;
        charge_points(ledger, sides as usize, 0)?;
        charge_validation(ledger, sides as usize)?;
        Self::regular_polygon(radius, sides)
    }

    /// Approximates a circle with a positive multiple of four subdivisions.
    pub fn circle_with_ledger(
        radius: f64,
        segments: u32,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if segments == 0 || !segments.is_multiple_of(4) {
            return Err(invalid_profile(
                "circle segments must be a positive multiple of four (for example: 8, 12, 16, 24, 32)",
            ));
        }
        Self::regular_polygon_with_ledger(radius, segments, ledger)
    }

    /// Creates a centered rectangle with independent top-left, top-right,
    /// bottom-right and bottom-left radii and `segments` chords per corner.
    pub fn rounded_rect_corners(
        width: f64,
        height: f64,
        [tl, tr, br, bl]: [f64; 4],
        segments: u32,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if !positive(width) || !positive(height) {
            return Err(invalid_profile(
                "rectangle dimensions must be finite and positive",
            ));
        }
        let [x, y] = [width / 2.0, height / 2.0];
        Self::polygon_rounded(
            &[[-x, -y, bl], [x, -y, br], [x, y, tr], [-x, y, tl]],
            segments,
            ledger,
        )
    }

    /// Creates a stadium slot along X with the given overall length and width.
    /// `segments` is the number of chords per semicircular end.
    pub fn slot(
        length: f64,
        width: f64,
        segments: u32,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if !positive(length) || !positive(width) || length < width || segments < 2 {
            return Err(invalid_profile(
                "slot requires a positive width, length at least as large as width, and at least two segments per end",
            ));
        }
        ledger.check_segments(segments)?;
        let centered = length == width;
        let count = product(segments as usize, 2)?
            .checked_add(if centered { 0 } else { 2 })
            .ok_or_else(overflow)?;
        charge_points(ledger, count, 0)?;
        charge_validation(ledger, count)?;
        let radius = width / 2.0;
        let center = (length - width) / 2.0;
        let mut outer = Vec::with_capacity(count);
        let first_quarter = segments / 2;
        for sign in [1.0, -1.0] {
            outer.push([sign * center, -sign * radius]);
            for step in 1..first_quarter {
                let angle = FRAC_PI_2 * f64::from(step) / f64::from(first_quarter);
                let (sin, cos) = angle.sin_cos();
                outer.push([sign * (center + radius * sin), -sign * radius * cos]);
            }
            outer.push([sign * (center + radius), 0.0]);
            for step in 1..segments - first_quarter {
                let angle = FRAC_PI_2 * f64::from(step) / f64::from(segments - first_quarter);
                let (sin, cos) = angle.sin_cos();
                outer.push([sign * (center + radius * cos), sign * radius * sin]);
            }
            if !centered {
                outer.push([sign * center, sign * radius]);
            }
        }
        Self::from_loops(outer, Vec::new())
    }

    /// Creates a centered annulus with equally subdivided outer and inner circles.
    pub fn annulus(
        outer_radius: f64,
        inner_radius: f64,
        segments: u32,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if !positive(outer_radius) || !positive(inner_radius) || inner_radius >= outer_radius {
            return Err(invalid_profile(
                "annulus requires 0 < inner radius < outer radius",
            ));
        }
        let count = product(2, segments as usize)?;
        check_points(ledger, count)?;
        charge_validation(ledger, count)?;
        let mut outer = Self::regular_polygon_with_ledger(outer_radius, segments, ledger)?;
        let mut hole = Self::regular_polygon_with_ledger(inner_radius, segments, ledger)?.outer;
        ledger.charge_buffer(1, size_of::<Vec<Point>>())?;
        hole[1..].reverse();
        outer.holes.push(hole);
        outer.validate(ledger.budget())?;
        Ok(outer)
    }

    /// Creates a centered trapezoid with its bottom edge at `-height / 2`.
    pub fn trapezoid(
        bottom_width: f64,
        top_width: f64,
        height: f64,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if ![bottom_width, top_width, height].into_iter().all(positive) {
            return Err(invalid_profile(
                "trapezoid dimensions must be finite and positive",
            ));
        }
        charge_points(ledger, 4, 0)?;
        charge_validation(ledger, 4)?;
        let [bottom, top, half_height] = [bottom_width, top_width, height].map(|v| v / 2.0);
        Self::from_loops(
            vec![
                [-bottom, -half_height],
                [bottom, -half_height],
                [top, half_height],
                [-top, half_height],
            ],
            Vec::new(),
        )
    }

    /// Builds a polygon from `[x, y, radius]` vertices. Zero radii leave sharp corners.
    /// Each rounded corner is a tangent circular arc with `segments` chords.
    pub fn polygon_rounded(
        points: &[[f64; 3]],
        segments: u32,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        check_points(ledger, points.len())?;
        ledger.charge_buffer(points.len(), size_of::<[f64; 3]>())?;
        ledger.charge_work(points.len())?;
        for (index, &[_, _, radius]) in points.iter().enumerate() {
            if !radius.is_finite() || radius < 0.0 {
                return Err(invalid_bevel(format!(
                    "corner {index} radius must be finite and nonnegative"
                )));
            }
        }
        let position = |[x, y, _]: [f64; 3]| [x, y];
        let mut points = points.to_vec();
        clean_ring(&mut points, position);
        orient_ring(&mut points, true, position);
        charge_points(ledger, points.len(), 0)?;
        charge_validation(ledger, points.len())?;
        let profile = Self::from_loops(points.iter().copied().map(position).collect(), Vec::new())?;
        profile.round_outer(points.iter().map(|point| point[2]), segments, ledger)
    }

    /// Fillets every non-collinear outer corner with the given radius and chord count.
    pub fn fillet_corners_2d(
        &self,
        radius: f64,
        segments: u32,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if !positive(radius) {
            return Err(invalid_bevel("fillet radius must be finite and positive"));
        }
        charge_validation(ledger, self.point_count()?)?;
        self.validate(ledger.budget())?;
        self.round_outer(
            std::iter::repeat_n(radius, self.outer.len()),
            segments,
            ledger,
        )
    }

    fn round_outer(
        &self,
        radii: impl Iterator<Item = f64>,
        segments: u32,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if segments == 0 {
            return Err(invalid_bevel("fillets require at least one segment"));
        }
        ledger.check_segments(segments)?;
        ledger.charge_buffer(self.outer.len(), size_of::<Option<CornerArc>>())?;
        let arcs = radii
            .enumerate()
            .map(|(index, radius)| {
                if radius == 0.0 || is_collinear_corner(&self.outer, index) {
                    return Ok(None);
                }
                let corner = self.corner(index)?;
                let setback = radius / (corner.wedge_angle / 2.0).tan();
                Ok(Some(CornerArc {
                    corner,
                    radius,
                    setback,
                }))
            })
            .collect::<Result<Vec<_>, ModelError>>()?;
        let len = self.outer.len();
        for (index, [a, b]) in super::edges(&self.outer).map(|(a, b)| [a, b]).enumerate() {
            let setback = |index: usize| arcs[index].as_ref().map_or(0.0, |arc| arc.setback);
            if setback(index) + setback((index + 1) % len) > length2(delta(b, a)) + VERTEX_TOLERANCE
            {
                return Err(invalid_bevel(format!(
                    "corner radii overlap along edge {index} ({a:?} to {b:?})"
                )));
            }
        }
        let extra = product(arcs.iter().flatten().count(), segments as usize)?;
        let total = self
            .point_count()?
            .checked_add(extra)
            .ok_or_else(overflow)?;
        charge_points(ledger, total, self.holes.len())?;
        let mut outer = Vec::with_capacity(len + extra);
        for (arc, &point) in arcs.into_iter().zip(&self.outer) {
            if let Some(arc) = arc {
                arc.corner
                    .append_arc(&mut outer, arc.radius, arc.setback, segments)?;
            } else {
                outer.push(point);
            }
        }
        Self {
            outer,
            holes: self.holes.clone(),
        }
        .normalize_with_ledger(ledger, CsgControl::default())
        .map_err(|error| match error.kind {
            ModelErrorKind::InvalidProfile => invalid_bevel(error.message),
            _ => error,
        })
    }

    /// Translates a profile by a displacement in sketch coordinates.
    pub fn translate_2d(
        &self,
        [dx, dy]: [f64; 2],
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        self.mapped(|[x, y]| [x + dx, y + dy], false, ledger)
    }

    /// Rotates a profile counterclockwise about the origin by an angle in degrees.
    pub fn rotate_2d(&self, angle_deg: f64, ledger: &mut ModelLedger) -> Result<Self, ModelError> {
        self.mapped(rotation(angle_deg), false, ledger)
    }

    /// Scales a profile about the origin. Negative factors reflect an axis.
    pub fn scale_2d(
        &self,
        [sx, sy]: [f64; 2],
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if !sx.is_finite() || !sy.is_finite() || sx == 0.0 || sy == 0.0 {
            return Err(invalid_profile("scale factors must be finite and nonzero"));
        }
        self.mapped(
            |[x, y]| [x * sx, y * sy],
            sx.is_sign_negative() != sy.is_sign_negative(),
            ledger,
        )
    }

    fn mapped(
        &self,
        map: impl Fn(Point) -> Point,
        reverse: bool,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        let count = self.point_count()?;
        charge_points(ledger, count, self.holes.len())?;
        charge_validation(ledger, count)?;
        let ring = |points: &[Point]| {
            let mut result: Vec<_> = points.iter().copied().map(&map).collect();
            if reverse && !result.is_empty() {
                result[1..].reverse();
            }
            result
        };
        Self::from_loops(
            ring(&self.outer),
            self.holes.iter().map(|hole| ring(hole)).collect(),
        )
    }

    /// Repeats input regions at multiples of `step`, starting at the original locations.
    pub fn pattern_linear_2d(
        profiles: &[Self],
        count: u32,
        step: [f64; 2],
        ledger: &mut ModelLedger,
    ) -> Result<ProfileSet2D, ModelError> {
        if !step.into_iter().all(f64::is_finite) {
            return Err(invalid_profile("pattern step must be finite"));
        }
        pattern(profiles, count, ledger, |profile, index, ledger| {
            profile.translate_2d(step.map(|v| v * f64::from(index)), ledger)
        })
    }

    /// Repeats input regions counterclockwise about the origin. Partial spans include
    /// both endpoints. A full turn omits the coincident endpoint.
    pub fn pattern_polar_2d(
        profiles: &[Self],
        count: u32,
        span_deg: f64,
        ledger: &mut ModelLedger,
    ) -> Result<ProfileSet2D, ModelError> {
        if !span_deg.is_finite() {
            return Err(invalid_profile("pattern angle span must be finite"));
        }
        let intervals = if span_deg.abs() == 360.0 {
            count
        } else {
            count.saturating_sub(1)
        };
        pattern(profiles, count, ledger, |profile, index, ledger| {
            profile.rotate_2d(
                f64::from(index) / f64::from(intervals.max(1)) * span_deg,
                ledger,
            )
        })
    }
}

struct CornerArc {
    corner: BevelCorner,
    radius: f64,
    setback: f64,
}

fn is_collinear_corner(ring: &[Point], index: usize) -> bool {
    let len = ring.len();
    let a = ring[(index + len - 1) % len];
    let b = ring[index];
    let c = ring[(index + 1) % len];
    super::turn(a, b, c) == 0.0
}

fn rotation(angle: f64) -> impl Fn(Point) -> Point {
    let (sin, cos) = (angle % 360.0).to_radians().sin_cos();
    move |[x, y]| [x * cos - y * sin, x * sin + y * cos]
}

fn pattern(
    profiles: &[Profile2D],
    count: u32,
    ledger: &mut ModelLedger,
    transform: impl Fn(&Profile2D, u32, &mut ModelLedger) -> Result<Profile2D, ModelError>,
) -> Result<ProfileSet2D, ModelError> {
    if count == 0 {
        return Err(invalid_profile("pattern count must be positive"));
    }
    let points = profiles.iter().try_fold(0usize, |sum, profile| {
        sum.checked_add(profile.point_count()?).ok_or_else(overflow)
    })?;
    check_points(ledger, product(points, count as usize)?)?;
    let copies = product(profiles.len(), count as usize)?;
    ledger.charge_instances(copies)?;
    ledger.charge_buffer(copies, size_of::<Profile2D>())?;
    let mut regions = Vec::with_capacity(copies);
    if copies != 0 {
        for index in 0..count {
            for profile in profiles {
                regions.push(transform(profile, index, ledger)?);
            }
        }
    }
    Ok(ProfileSet2D { regions })
}

pub(super) fn check_points(ledger: &ModelLedger, count: usize) -> Result<(), ModelError> {
    check_point_capacity(count)?;
    let limit = ledger.budget().max_profile_points;
    if count > limit {
        return Err(ModelError::new(
            ModelErrorKind::BudgetExceeded,
            format!("sketch has {count} points, limit is {limit}"),
        ));
    }
    Ok(())
}

pub(super) fn charge_points(
    ledger: &mut ModelLedger,
    count: usize,
    holes: usize,
) -> Result<(), ModelError> {
    check_points(ledger, count)?;
    ledger.charge_buffer(count, size_of::<Point>())?;
    ledger.charge_buffer(holes, size_of::<Vec<Point>>())
}
