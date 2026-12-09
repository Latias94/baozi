//! Wire representation of paths used by recipe sweeps.

use serde::{Deserialize, Serialize};

use crate::budget::{ModelLedger, overflow, product};
use crate::builder::normalize_numbers;
use crate::csg::CsgControl;
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, sub};
use crate::path::{MIN_SEGMENT_LENGTH, segment, station_buffer};
use crate::{ModelError, ModelErrorKind, Path3D};

fn default_segments_per_bend() -> u32 {
    8
}

/// A sampled polyline or a curve sampled with the model build's resource limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum PathSpec {
    /// A signed circular arc. Exactly one revolution produces a closed path.
    Arc {
        /// Center position in meters.
        center: Vec3D,
        /// Radius in meters.
        radius: f64,
        /// Axis normal to the arc's plane.
        normal: Vec3D,
        /// Direction to the start, projected onto the arc's plane.
        start_dir: Vec3D,
        /// Signed sweep angle in degrees.
        angle_deg: f64,
        /// Number of subdivisions along the arc.
        segments: u32,
        /// Preferred first profile axis, projected onto the initial normal plane.
        #[serde(default)]
        up_hint: Option<Vec3D>,
        /// Total profile rotation in degrees, distributed by path length.
        #[serde(default)]
        twist_deg: f64,
    },
    /// A cubic Bézier sampled at equal parameter intervals, including both endpoints.
    CubicBezier {
        /// Start position in meters.
        p0: Vec3D,
        /// First interior control point in meters.
        p1: Vec3D,
        /// Second interior control point in meters.
        p2: Vec3D,
        /// End position in meters.
        p3: Vec3D,
        /// Number of subdivisions along the curve.
        segments: u32,
        /// Preferred first profile axis, projected onto the initial normal plane.
        #[serde(default)]
        up_hint: Option<Vec3D>,
        /// Total profile rotation in degrees, distributed by path length.
        #[serde(default)]
        twist_deg: f64,
    },
    /// A uniform Catmull–Rom spline. Open endpoint tangents repeat the end controls.
    CatmullRom {
        /// Positions interpolated by the spline, in meters.
        control_points: Vec<Vec3D>,
        /// Whether to include a span from the last control to the first.
        #[serde(default)]
        closed: bool,
        /// Number of subdivisions in each span between controls.
        segments_per_span: u32,
        /// Preferred first profile axis, projected onto the initial normal plane.
        #[serde(default)]
        up_hint: Option<Vec3D>,
        /// Total profile rotation in degrees, distributed by path length.
        #[serde(default)]
        twist_deg: f64,
    },
    /// A polyline whose corners can be replaced with metric circular arcs.
    #[serde(rename = "polyline_3d")]
    Polyline3d {
        /// Ordered control points in meters. Closed paths omit the repeated endpoint.
        points: Vec<Vec3D>,
        /// Bend radius in meters. Zero keeps the sharp joints.
        bend_radius_m: f64,
        /// Number of chords per bend. Defaults to eight.
        #[serde(default = "default_segments_per_bend")]
        segments_per_bend: u32,
        /// Connects the last control point back to the first.
        #[serde(default)]
        closed: bool,
        /// Preferred first profile axis, projected onto the initial normal plane.
        #[serde(default)]
        up_hint: Option<Vec3D>,
        /// Total profile rotation in degrees, distributed by path length.
        #[serde(default)]
        twist_deg: f64,
    },
    /// A polyline using the original untagged [`Path3D`] representation.
    #[serde(untagged)]
    Polyline(Path3D),
}

impl From<Path3D> for PathSpec {
    fn from(path: Path3D) -> Self {
        Self::Polyline(path)
    }
}

impl PathSpec {
    pub(crate) fn normalize_floats(&mut self) -> Result<(), ModelError> {
        match self {
            Self::Polyline(path) => normalize_numbers(
                path.points
                    .iter_mut()
                    .chain(&mut path.up_hint)
                    .flatten()
                    .chain([&mut path.twist_deg]),
            ),
            Self::Arc {
                center,
                radius,
                normal,
                start_dir,
                angle_deg,
                up_hint,
                twist_deg,
                ..
            } => normalize_numbers(
                [center, normal, start_dir]
                    .into_iter()
                    .chain(up_hint)
                    .flatten()
                    .chain([radius, angle_deg, twist_deg]),
            ),
            Self::CubicBezier {
                p0,
                p1,
                p2,
                p3,
                up_hint,
                twist_deg,
                ..
            } => normalize_numbers(
                [p0, p1, p2, p3]
                    .into_iter()
                    .chain(up_hint)
                    .flatten()
                    .chain([twist_deg]),
            ),
            Self::CatmullRom {
                control_points,
                up_hint,
                twist_deg,
                ..
            } => normalize_numbers(
                control_points
                    .iter_mut()
                    .chain(up_hint)
                    .flatten()
                    .chain([twist_deg]),
            ),
            Self::Polyline3d {
                points,
                bend_radius_m,
                up_hint,
                twist_deg,
                ..
            } => normalize_numbers(
                points
                    .iter_mut()
                    .chain(up_hint)
                    .flatten()
                    .chain([bend_radius_m, twist_deg]),
            ),
        }
    }
}

#[derive(Clone, Copy)]
struct Bend {
    along: Vec3D,
    inward: Vec3D,
    angle: f64,
    setback: f64,
}

pub(crate) fn rounded_polyline_points(
    points: &[Vec3D],
    radius: f64,
    steps: u32,
    closed: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<Vec3D>, ModelError> {
    let invalid = |message| ModelError::new(ModelErrorKind::InvalidRecipe, message);
    if !radius.is_finite() || radius < 0.0 || steps == 0 {
        return Err(invalid(
            "polyline_3d requires a finite nonnegative bend_radius_m and segments_per_bend >= 1",
        ));
    }
    let count = points.len();
    let open = usize::from(!closed);
    if count < 3 - open {
        return Err(invalid("too few polyline_3d control points"));
    }
    let edges = count - open;
    ledger.check_segments(u32::try_from(edges).map_err(|_| overflow())?)?;
    ledger.charge_work(count)?;
    if radius == 0.0 {
        ledger.charge_buffer(count, size_of::<Vec3D>())?;
        return Ok(points.to_vec());
    }

    ledger.charge_buffer(edges, size_of::<(Vec3D, f64)>() + size_of::<bool>())?;
    ledger.charge_buffer(count, size_of::<Option<Bend>>())?;
    let mut chords = station_buffer(edges)?;
    for i in 0..edges {
        control.check()?;
        chords.push(
            segment(points[i], points[(i + 1) % count]).map_err(|error| {
                ModelError::new(
                    error.kind,
                    format!("polyline_3d segment {i}: {}", error.message),
                )
            })?,
        );
    }
    let mut bends = station_buffer(count)?;
    let mut arcs = 0;
    for i in 0..count {
        control.check()?;
        if !closed && (i == 0 || i == count - 1) {
            bends.push(None);
            continue;
        }
        let incoming = chords[(i + edges - 1) % edges].0;
        let outgoing = chords[i].0;
        let axis = cross(incoming, outgoing);
        let sine = length(axis);
        let cosine = dot(incoming, outgoing);
        if sine <= 32.0 * f64::EPSILON {
            if cosine <= 0.0 {
                return Err(ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    format!("polyline_3d corner {i} reverses direction and has no circular bend"),
                ));
            }
            bends.push(None);
            continue;
        }
        let angle = sine.atan2(cosine);
        arcs += 1;
        bends.push(Some(Bend {
            along: incoming,
            inward: cross(mul_scalar(axis, sine.recip()), incoming),
            angle,
            setback: radius * (angle * 0.5).tan(),
        }));
    }

    let mut joined = station_buffer(edges)?;
    let mut shared = 0;
    for (i, &(_, length)) in chords.iter().enumerate() {
        control.check()?;
        let distances =
            [bends[i], bends[(i + 1) % count]].map(|bend| bend.map_or(0.0, |b| b.setback));
        let gap = length - distances[0] - distances[1];
        let tolerance = 16.0 * f64::EPSILON * length;
        if !gap.is_finite() || gap < -tolerance {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                format!(
                    "polyline_3d bend_radius_m is too large for segment {i} (control points {i} and {})",
                    (i + 1) % count
                ),
            ));
        }
        let touches = gap <= MIN_SEGMENT_LENGTH.max(tolerance);
        shared += usize::from(touches);
        joined.push(touches);
    }
    let stations = count
        .checked_add(product(arcs, steps as usize)?)
        .ok_or_else(overflow)?
        - shared;
    ledger.check_segments(u32::try_from(stations - open).map_err(|_| overflow())?)?;
    ledger.charge_buffer(stations, size_of::<Vec3D>())?;
    ledger.charge_work(stations.checked_add(edges).ok_or_else(overflow)?)?;
    let mut sampled = station_buffer(stations)?;
    for (i, &point) in points.iter().enumerate() {
        control.check()?;
        let previous = (i + edges - 1) % edges;
        let skip_start = (closed || i > 0) && joined[previous];
        if let Some(bend) = bends[i] {
            let start = sub(point, mul_scalar(bend.along, bend.setback));
            for step in u32::from(skip_start)..steps {
                control.check()?;
                let angle = bend.angle * f64::from(step) / f64::from(steps);
                let (sin, cos) = angle.sin_cos();
                sampled.push(add(
                    start,
                    add(
                        mul_scalar(bend.along, radius * sin),
                        mul_scalar(bend.inward, radius * (1.0 - cos)),
                    ),
                ));
            }
            sampled.push(add(point, mul_scalar(chords[i].0, bend.setback)));
        } else if !skip_start {
            sampled.push(point);
        }
    }
    // The closed path uses a single station where the last and first bends meet.
    debug_assert_eq!(sampled.len(), stations);
    Ok(sampled)
}
