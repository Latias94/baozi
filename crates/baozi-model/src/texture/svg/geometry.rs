use std::f64::consts::{FRAC_PI_2, TAU};

use crate::error::ModelError;

use super::syntax::{Affine, Bounds, Length, Numbers, Point};
use super::xml::Element;
use super::{Resources, invalid, limit};

const FLATNESS: f64 = 1.0 / 16.0;
const MAX_CURVE_DEPTH: u32 = 20;

pub(super) fn attributes(name: &str) -> &'static [&'static str] {
    match name {
        "path" => &["d"],
        "rect" => &["x", "y", "width", "height", "rx", "ry"],
        "circle" => &["cx", "cy", "r"],
        "ellipse" => &["cx", "cy", "rx", "ry"],
        "line" => &["x1", "y1", "x2", "y2"],
        "polygon" | "polyline" => &["points"],
        _ => &[],
    }
}

pub(super) fn length(
    element: &Element<'_>,
    name: &str,
    span: f64,
    default: f64,
) -> Result<f64, ModelError> {
    element
        .get(name)
        .map_or(Ok(default), |text| Ok(Length::parse(text)?.resolve(span)))
}

pub(super) fn diagonal(size: Point) -> f64 {
    size.length() / std::f64::consts::SQRT_2
}

pub(super) struct Contour {
    pub(super) points: Vec<Point>,
    pub(super) closed: bool,
}

#[derive(Default)]
pub(super) struct Geometry {
    pub(super) contours: Vec<Contour>,
    pub(super) bounds: Bounds,
}

impl Geometry {
    pub(super) fn parse(
        element: &Element<'_>,
        viewport: Point,
        matrix: Affine,
        resources: &mut Resources<'_, '_>,
    ) -> Result<Self, ModelError> {
        let mut builder = Builder {
            geometry: Self::default(),
            matrix,
            count: 0,
            resources,
        };
        let x = |name| length(element, name, viewport.x, 0.0);
        let y = |name| length(element, name, viewport.y, 0.0);
        match element.name {
            "path" => builder.path(element.get("d").unwrap_or_default())?,
            "polygon" | "polyline" => {
                let mut numbers = Numbers::path(element.get("points").unwrap_or_default());
                if !numbers.is_empty() {
                    let first = numbers.point()?;
                    builder.start(first)?;
                    while !numbers.is_empty() {
                        builder.line(numbers.point()?)?;
                    }
                    if element.name == "polygon" {
                        builder.close();
                    }
                }
            }
            "line" => {
                builder.start(Point::new(x("x1")?, y("y1")?))?;
                builder.line(Point::new(x("x2")?, y("y2")?))?;
            }
            "rect" => {
                let size = Point::new(x("width")?, y("height")?);
                let origin = Point::new(x("x")?, y("y")?);
                let (mut rx, mut ry) = (x("rx")?, y("ry")?);
                if element.get("rx").is_none() {
                    rx = ry;
                }
                if element.get("ry").is_none() {
                    ry = rx;
                }
                builder.rect(origin, size, Point::new(rx, ry))?;
            }
            "circle" | "ellipse" => {
                let center = Point::new(x("cx")?, y("cy")?);
                let radii = if element.name == "circle" {
                    let radius = length(element, "r", diagonal(viewport), 0.0)?;
                    Point::new(radius, radius)
                } else {
                    Point::new(x("rx")?, y("ry")?)
                };
                builder.ellipse(center, radii)?;
            }
            _ => {
                return Err(invalid(format_args!(
                    "unsupported shape <{}>",
                    element.name
                )));
            }
        }
        Ok(builder.geometry)
    }
}

struct Builder<'a, 'ledger, 'control> {
    geometry: Geometry,
    matrix: Affine,
    count: usize,
    resources: &'a mut Resources<'ledger, 'control>,
}

struct PathArc {
    radii: Point,
    rotation: f64,
    large: bool,
    sweep: bool,
    end: Point,
}

impl PathArc {
    fn parse(numbers: &mut Numbers<'_>, base: Point) -> Result<Self, ModelError> {
        let radii = numbers.point()?;
        let rotation = numbers.required()?;
        let (large, sweep, end) = numbers.arc_flags_and_endpoint()?;
        Ok(Self {
            radii,
            rotation,
            large,
            sweep,
            end: (base + end).checked()?,
        })
    }
}

impl Builder<'_, '_, '_> {
    fn start(&mut self, point: Point) -> Result<(), ModelError> {
        self.resources.push(
            &mut self.geometry.contours,
            Contour {
                points: Vec::new(),
                closed: false,
            },
        )?;
        self.line(point)
    }

    fn line(&mut self, point: Point) -> Result<(), ModelError> {
        let point = point.checked()?;
        self.matrix.point(point).checked()?;
        let contour = self
            .geometry
            .contours
            .last_mut()
            .ok_or_else(|| invalid("path must start with a move"))?;
        self.resources.ledger.charge_work(1)?;
        self.count += 1;
        if self.count > self.resources.ledger.budget().max_profile_points {
            return Err(limit("shape has too many flattened points"));
        }
        if self.count.is_multiple_of(64) {
            self.resources.control.check()?;
        }
        // Coincident points do not introduce extra edge crossings or joins.
        if contour.points.last() != Some(&point) {
            self.resources.push(&mut contour.points, point)?;
            self.geometry.bounds.include(point);
        }
        Ok(())
    }

    fn close(&mut self) {
        if let Some(contour) = self.geometry.contours.last_mut() {
            contour.closed = true;
            if contour.points.len() > 1 && contour.points.first() == contour.points.last() {
                contour.points.pop();
            }
        }
    }

    fn path(&mut self, text: &str) -> Result<(), ModelError> {
        let mut numbers = Numbers::path(text);
        let mut current = Point::default();
        let mut start = current;
        let mut command = None;
        let mut needs_contour = true;
        while !numbers.is_empty() {
            if let Some(next) = numbers.command() {
                command = Some(next);
            }
            let op = command.ok_or_else(|| invalid("expected a path command"))?;
            let relative = op.is_ascii_lowercase();
            let op_upper = op.to_ascii_uppercase();
            let base = if relative { current } else { Point::default() };
            if op_upper == b'M' {
                current = (base + numbers.point()?).checked()?;
                start = current;
                self.start(current)?;
                needs_contour = false;
                command = Some(if relative { b'l' } else { b'L' });
                continue;
            }
            if self.geometry.contours.is_empty() {
                return Err(invalid("path must start with a move"));
            }
            if op_upper == b'Z' {
                self.close();
                current = start;
                needs_contour = true;
                command = None;
                continue;
            }
            let arc = if op_upper == b'A' {
                self.resources.control.check()?;
                self.resources.ledger.charge_work(1)?;
                let arc = PathArc::parse(&mut numbers, base)?;
                if arc.end == current {
                    continue;
                }
                Some(arc)
            } else {
                None
            };
            if needs_contour {
                self.start(current)?;
                start = current;
                needs_contour = false;
            }
            if let Some(arc) = arc {
                self.arc(current, &arc)?;
                current = arc.end;
                continue;
            }
            let mut segments = 0;
            let end = match op_upper {
                b'L' => base + numbers.point()?,
                b'H' => Point::new(base.x + numbers.required()?, current.y),
                b'V' => Point::new(current.x, base.y + numbers.required()?),
                b'C' => {
                    let a = (base + numbers.point()?).checked()?;
                    let b = (base + numbers.point()?).checked()?;
                    let end = (base + numbers.point()?).checked()?;
                    self.curve([current, a, b, end], &mut segments)?;
                    current = end;
                    continue;
                }
                b'Q' => {
                    let middle = (base + numbers.point()?).checked()?;
                    let end = (base + numbers.point()?).checked()?;
                    // Degree elevation preserves the quadratic exactly.
                    self.curve(
                        [
                            current,
                            current + (middle - current) * (2.0 / 3.0),
                            end + (middle - end) * (2.0 / 3.0),
                            end,
                        ],
                        &mut segments,
                    )?;
                    current = end;
                    continue;
                }
                _ => {
                    return Err(invalid(format_args!(
                        "unsupported path command {}",
                        char::from(op)
                    )));
                }
            };
            self.line(end)?;
            current = end;
        }
        Ok(())
    }

    fn arc(&mut self, start: Point, arc: &PathArc) -> Result<(), ModelError> {
        let PathArc {
            radii,
            rotation,
            large,
            sweep,
            end,
        } = *arc;
        let radii = Point::new(radii.x.abs(), radii.y.abs());
        if radii.x == 0.0 || radii.y == 0.0 {
            return self.line(end);
        }

        // SVG 1.1 F.6.5: work in the ellipse's unit-circle coordinates.
        let (radii, direction, distance) = correct_arc_radii(start - end, rotation, radii);
        let axes = Affine::rotate(rotation).compose(Affine::scale(radii));
        let sign = if large == sweep { -1.0 } else { 1.0 };
        let offset = (1.0 - distance * distance).sqrt() * sign;
        let center_offset = Point::new(direction.y, -direction.x) * offset;
        let center = (start + end) * 0.5 + axes.vector(center_offset);
        let start_radius = direction * distance - center_offset;
        let end_radius = direction * -distance - center_offset;

        // The chord length gives the minor sweep without subtracting nearly
        // equal endpoint angles. The flags pick its complement and direction.
        let minor = 2.0 * distance.asin();
        let span = if large { TAU - minor } else { minor };
        let cubics = (span / FRAC_PI_2).ceil().max(1.0) as u32;
        let step = span / f64::from(cubics) * if sweep { 1.0 } else { -1.0 };
        let tangent_scale = (4.0 / 3.0) * (step * 0.25).tan();
        let tangent = |radius: Point| axes.vector(Point::new(-radius.y, radius.x) * tangent_scale);

        let mut segments = 0;
        let mut point = start;
        let mut radius = start_radius;
        for index in 1..=cubics {
            let (next, next_radius) = if index == cubics {
                (end, end_radius)
            } else {
                let (sin, cos) = (f64::from(index) * step).sin_cos();
                let radius = Point::new(
                    cos * start_radius.x - sin * start_radius.y,
                    sin * start_radius.x + cos * start_radius.y,
                );
                (center + axes.vector(radius), radius)
            };
            let first = (point + tangent(radius)).checked()?;
            let second = (next - tangent(next_radius)).checked()?;
            self.curve([point, first, second, next.checked()?], &mut segments)?;
            point = next;
            radius = next_radius;
        }
        Ok(())
    }

    fn curve(&mut self, points: [Point; 4], segments: &mut u32) -> Result<(), ModelError> {
        for point in points {
            self.matrix.point(point).checked()?;
        }
        include_curve_bounds(&mut self.geometry.bounds, points);
        self.flatten(points, 0, segments)
    }

    fn flatten(
        &mut self,
        points: [Point; 4],
        depth: u32,
        segments: &mut u32,
    ) -> Result<(), ModelError> {
        self.resources.ledger.charge_work(1)?;
        self.resources.control.check()?;
        let [a, b, c, d] = points;
        let chord = self.matrix.vector(d - a);
        let deviation =
            |control: Point, t: f64| (self.matrix.vector(control - a) - chord * t).length();
        // Bound the deviation of the parametric curve from its linear chord. This
        // also subdivides collinear curves that double back along the chord.
        if deviation(b, 1.0 / 3.0).max(deviation(c, 2.0 / 3.0)) <= FLATNESS {
            *segments += 1;
            self.resources.ledger.check_segments(*segments)?;
            return self.line(d);
        }
        if depth == MAX_CURVE_DEPTH {
            return Err(limit("curve subdivision depth exceeded"));
        }
        let ab = (a + b) * 0.5;
        let bc = (b + c) * 0.5;
        let cd = (c + d) * 0.5;
        let abc = (ab + bc) * 0.5;
        let bcd = (bc + cd) * 0.5;
        let midpoint = (abc + bcd) * 0.5;
        self.flatten([a, ab, abc, midpoint], depth + 1, segments)?;
        self.flatten([midpoint, bcd, cd, d], depth + 1, segments)
    }

    fn ellipse(&mut self, center: Point, radii: Point) -> Result<(), ModelError> {
        center.checked()?;
        radii.checked()?;
        if radii.x < 0.0 || radii.y < 0.0 {
            return Err(invalid("ellipse radii must be nonnegative"));
        }
        if radii.x == 0.0 || radii.y == 0.0 {
            return Ok(());
        }
        let quarter = arc_steps(radii, self.matrix, self.resources)?;
        self.start(center + arc_vector(radii, 0, quarter))?;
        for step in 1..4 * quarter {
            self.line(center + arc_vector(radii, step, quarter))?;
        }
        self.close();
        Ok(())
    }

    fn rect(&mut self, origin: Point, size: Point, radii: Point) -> Result<(), ModelError> {
        origin.checked()?;
        size.checked()?;
        radii.checked()?;
        if [size.x, size.y, radii.x, radii.y]
            .into_iter()
            .any(|value| value < 0.0)
        {
            return Err(invalid(
                "rectangle dimensions and radii must be nonnegative",
            ));
        }
        if size.x == 0.0 || size.y == 0.0 {
            return Ok(());
        }
        let radii = Point::new(radii.x.min(size.x * 0.5), radii.y.min(size.y * 0.5));
        if radii.x == 0.0 || radii.y == 0.0 {
            self.start(origin)?;
            self.line(origin + Point::new(size.x, 0.0))?;
            self.line(origin + size)?;
            self.line(origin + Point::new(0.0, size.y))?;
        } else {
            let quarter = arc_steps(radii, self.matrix, self.resources)?;
            let centers = [
                origin + Point::new(size.x - radii.x, size.y - radii.y),
                origin + Point::new(radii.x, size.y - radii.y),
                origin + radii,
                origin + Point::new(size.x - radii.x, radii.y),
            ];
            self.start(centers[0] + arc_vector(radii, 0, quarter))?;
            for (corner, center) in centers.into_iter().enumerate() {
                for step in 0..=quarter {
                    self.line(center + arc_vector(radii, corner * quarter + step, quarter))?;
                }
            }
        }
        self.close();
        Ok(())
    }
}

/// Apply SVG 1.1 F.6.6 and return the corrected radii, unit direction and
/// length of the half-chord in the normalized ellipse coordinates.
fn correct_arc_radii(chord: Point, rotation: f64, mut radii: Point) -> (Point, Point, f64) {
    const SCALE: f64 = 1e64;
    let inverse = Affine::rotate(-rotation);
    let normalized_chord = |radii: Point, half: f64| {
        let half_chord = inverse.vector(chord * half);
        Point::new(half_chord.x / radii.x, half_chord.y / radii.y)
    };
    let mut half_chord = normalized_chord(radii, 0.5);
    let mut distance = half_chord.length();
    if !distance.is_finite() {
        // Keep the ratio finite even for subnormal radii. Radius correction
        // multiplies these scaled radii by the correspondingly smaller ratio.
        radii = radii * SCALE;
        half_chord = normalized_chord(radii, 0.5);
        distance = half_chord.length();
    }

    // Recover the direction even when division underflows for a tiny chord.
    let (direction, distance) = if distance < f64::MIN_POSITIVE {
        let scaled = normalized_chord(radii, 0.5 * SCALE);
        let length = scaled.length();
        (
            Point::new(scaled.x / length, scaled.y / length),
            length / SCALE,
        )
    } else {
        (
            Point::new(half_chord.x / distance, half_chord.y / distance),
            distance,
        )
    };
    if distance > 1.0 {
        (radii * distance, direction, 1.0)
    } else {
        (radii, direction, distance)
    }
}

/// Number of chords in one quarter of an ellipse, bounded in device space.
pub(super) fn arc_steps(
    radii: Point,
    matrix: Affine,
    resources: &Resources<'_, '_>,
) -> Result<usize, ModelError> {
    let radius = matrix.vector(Point::new(radii.x, 0.0)).length()
        + matrix.vector(Point::new(0.0, radii.y)).length();
    let quarter = (FRAC_PI_2 * (radius / (8.0 * FLATNESS)).sqrt())
        .ceil()
        .max(2.0);
    if !quarter.is_finite() || quarter > f64::from(resources.ledger.budget().max_segments / 4) {
        return Err(limit("ellipse subdivision exceeds the segment budget"));
    }
    let quarter = quarter as usize;
    resources.ledger.check_segments((4 * quarter) as u32)?;
    Ok(quarter)
}

pub(super) fn arc_vector(radii: Point, step: usize, quarter: usize) -> Point {
    if step.is_multiple_of(quarter) {
        return match (step / quarter) % 4 {
            0 => Point::new(radii.x, 0.0),
            1 => Point::new(0.0, radii.y),
            2 => Point::new(-radii.x, 0.0),
            _ => Point::new(0.0, -radii.y),
        };
    }
    let (sin, cos) = (step as f64 / quarter as f64 * FRAC_PI_2).sin_cos();
    Point::new(radii.x * cos, radii.y * sin)
}

/// Include exact cubic extrema for object-bounding-box paint coordinates.
fn include_curve_bounds(bounds: &mut Bounds, points: [Point; 4]) {
    let [a, b, c, d] = points;
    let first = b - a;
    let second = c - b;
    let third = d - c;
    let quadratic = first - second * 2.0 + third;
    let linear = (second - first) * 2.0;
    for (u, v, w) in [
        (quadratic.x, linear.x, first.x),
        (quadratic.y, linear.y, first.y),
    ] {
        let roots = if u == 0.0 {
            [-w / v, f64::NAN]
        } else {
            let discriminant = v * v - 4.0 * u * w;
            let q = -0.5 * (v + discriminant.sqrt().copysign(v));
            [q / u, w / q]
        };
        for t in roots {
            if t > 0.0 && t < 1.0 {
                let s = 1.0 - t;
                bounds.include(
                    a * (s * s * s)
                        + b * (3.0 * s * s * t)
                        + c * (3.0 * s * t * t)
                        + d * (t * t * t),
                );
            }
        }
    }
}
