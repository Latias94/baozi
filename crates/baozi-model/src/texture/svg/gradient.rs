use crate::budget::product;
use crate::error::ModelError;

use super::geometry::diagonal;
use super::paint::{Color, Paint, color, linear, premultiply, presentation, scale};
use super::syntax::{Affine, Bounds, Length, Point, opacity, transform, trim};
use super::xml::{Document, Element};
use super::{Resources, invalid, sort_factor};

#[derive(Clone, Copy)]
enum Coordinates {
    Linear {
        start: [Length; 2],
        end: [Length; 2],
    },
    Radial {
        center: [Length; 2],
        focus: [Length; 2],
        radius: Length,
        inner: Length,
    },
}

#[derive(Clone, Copy)]
enum Spread {
    Pad,
    Reflect,
    Repeat,
}

impl Spread {
    fn position(self, t: f64) -> f32 {
        if !t.is_finite() {
            return if t.is_sign_negative() { 0.0 } else { 1.0 };
        }
        match self {
            Self::Pad => t.clamp(0.0, 1.0) as f32,
            Self::Repeat => t.rem_euclid(1.0) as f32,
            Self::Reflect => (1.0 - (t.rem_euclid(2.0) - 1.0).abs()) as f32,
        }
    }
}

struct Stop {
    offset: f32,
    color: Color,
}

struct Gradient<'text> {
    id: &'text str,
    object_bounds: bool,
    coordinates: Coordinates,
    transform: Affine,
    spread: Spread,
    linear_rgb: bool,
    stops: Vec<Stop>,
}

pub(super) struct Gradients<'text> {
    entries: Vec<Gradient<'text>>,
}

impl<'text> Gradients<'text> {
    pub(super) fn collect(
        document: &Document<'text>,
        resources: &mut Resources<'_, '_>,
    ) -> Result<Self, ModelError> {
        let mut entries = Vec::new();
        for (index, element) in document.elements.iter().enumerate() {
            resources.control.check()?;
            if element.name != "defs" {
                continue;
            }
            element.validate(|_| false)?;
            for child in document.children(index) {
                let gradient = Gradient::parse(document, child, resources)?;
                resources.push(&mut entries, gradient)?;
            }
        }
        resources
            .ledger
            .charge_work(product(entries.len(), sort_factor(entries.len()))?)?;
        entries.sort_unstable_by_key(|entry| entry.id);
        Ok(Self { entries })
    }

    pub(super) fn prepare(
        &self,
        id: &str,
        opacity: f32,
        bounds: Bounds,
        viewport: Point,
        matrix: Affine,
    ) -> Result<Paint, ModelError> {
        let index = self
            .entries
            .binary_search_by_key(&id, |gradient| gradient.id)
            .map_err(|_| invalid(format_args!("unknown gradient #{id}")))?;
        let gradient = &self.entries[index];
        let (matrix, viewport) = if gradient.object_bounds {
            let size = bounds.size();
            if size.x <= 0.0 || size.y <= 0.0 {
                return Ok(Paint::None);
            }
            let box_transform = Affine::translate(bounds.min).compose(Affine::scale(size));
            (matrix.compose(box_transform), Point::new(1.0, 1.0))
        } else {
            (matrix, viewport)
        };
        let Some(last) = gradient.stops.last() else {
            return Ok(Paint::None);
        };
        let equation = gradient.coordinates.resolve(viewport)?;
        let Some(inverse) = matrix.compose(gradient.transform).checked()?.inverse()? else {
            return Ok(Paint::None);
        };
        if opacity == 0.0 {
            return Ok(Paint::None);
        }
        match equation {
            Some(equation) if gradient.stops.len() > 1 => Ok(Paint::Gradient(GradientPaint {
                index,
                inverse,
                equation,
                opacity,
            })),
            _ => Ok(Paint::solid(gradient.to_linear(last.color), opacity)),
        }
    }
}

impl<'text> Gradient<'text> {
    fn parse(
        document: &Document<'text>,
        index: usize,
        resources: &mut Resources<'_, '_>,
    ) -> Result<Self, ModelError> {
        resources.control.check()?;
        let element = &document.elements[index];
        let coordinates = Coordinates::parse(element)?;
        let coordinate_keys: &[&str] = match coordinates {
            Coordinates::Linear { .. } => &["x1", "y1", "x2", "y2"],
            Coordinates::Radial { .. } => &["cx", "cy", "fx", "fy", "r", "fr"],
        };
        element.validate(|key| {
            coordinate_keys.contains(&key)
                || matches!(
                    key,
                    "gradientUnits" | "gradientTransform" | "spreadMethod" | "color-interpolation"
                )
        })?;
        let id = element
            .get("id")
            .ok_or_else(|| invalid("gradient requires an id"))?;
        let object_bounds = match element
            .get("gradientUnits")
            .map(trim)
            .unwrap_or("objectBoundingBox")
        {
            "objectBoundingBox" => true,
            "userSpaceOnUse" => false,
            _ => return Err(invalid("unsupported gradientUnits")),
        };
        let transform = element
            .get("gradientTransform")
            .map_or(Ok(Affine::IDENTITY), transform)?;
        let spread = match element.get("spreadMethod").map(trim).unwrap_or("pad") {
            "pad" => Spread::Pad,
            "reflect" => Spread::Reflect,
            "repeat" => Spread::Repeat,
            _ => return Err(invalid("unsupported gradient spreadMethod")),
        };
        let linear_rgb = match element
            .get("color-interpolation")
            .map(trim)
            .unwrap_or("sRGB")
        {
            "sRGB" | "auto" => false,
            "linearRGB" => true,
            _ => return Err(invalid("unsupported gradient color-interpolation")),
        };
        let mut stops = Vec::new();
        let mut previous = 0.0_f32;
        for child in document.children(index) {
            resources.control.check()?;
            let element = &document.elements[child];
            if element.name != "stop" || document.children(child).next().is_some() {
                return Err(invalid("gradients may only contain empty <stop> elements"));
            }
            let stop = parse_stop(element, previous, linear_rgb)?;
            previous = stop.offset;
            resources.push(&mut stops, stop)?;
        }
        Ok(Self {
            id,
            object_bounds,
            coordinates,
            transform,
            spread,
            linear_rgb,
            stops,
        })
    }

    fn to_linear(&self, color: Color) -> Color {
        if self.linear_rgb {
            color
        } else {
            linear(color)
        }
    }

    fn sample(&self, t: f64, opacity: f32) -> Color {
        let t = self.spread.position(t);
        let after = self.stops.partition_point(|stop| stop.offset <= t);
        let color = if after == 0 {
            self.stops[0].color
        } else if after == self.stops.len() {
            self.stops[after - 1].color
        } else {
            let a = &self.stops[after - 1];
            let b = &self.stops[after];
            let factor = (t - a.offset) / (b.offset - a.offset);
            std::array::from_fn(|i| a.color[i] + factor * (b.color[i] - a.color[i]))
        };
        scale(premultiply(self.to_linear(color)), opacity)
    }
}

fn parse_stop(element: &Element<'_>, previous: f32, linear_rgb: bool) -> Result<Stop, ModelError> {
    let permitted = |key: &str| matches!(key, "stop-color" | "stop-opacity" | "style");
    element.validate(|key| key == "offset" || permitted(key))?;
    let offset = element
        .get("offset")
        .map_or(Ok(0.0), opacity)?
        .max(previous);
    let mut rgba = [0.0, 0.0, 0.0, 1.0];
    let mut alpha = 1.0;
    presentation(element, permitted, |key, value| {
        match key {
            "stop-color" => rgba = color(value)?,
            "stop-opacity" => alpha = opacity(value)?,
            _ => return Err(invalid("unsupported stop property")),
        }
        Ok(())
    })?;
    rgba[3] *= alpha;
    Ok(Stop {
        offset,
        color: if linear_rgb { linear(rgba) } else { rgba },
    })
}

impl Coordinates {
    fn parse(element: &Element<'_>) -> Result<Self, ModelError> {
        let attr = |key, default| element.get(key).map_or(Ok(default), Length::parse);
        let pair = |x, y, default: [Length; 2]| {
            Ok::<_, ModelError>([attr(x, default[0])?, attr(y, default[1])?])
        };
        let zero = Length::Fraction(0.0);
        let half = Length::Fraction(0.5);
        match element.name {
            "linearGradient" => Ok(Self::Linear {
                start: pair("x1", "y1", [zero, zero])?,
                end: pair("x2", "y2", [Length::Fraction(1.0), zero])?,
            }),
            "radialGradient" => {
                let center = pair("cx", "cy", [half, half])?;
                let focus = pair("fx", "fy", center)?;
                let radius = attr("r", half)?;
                let inner = attr("fr", zero)?;
                if radius.resolve(1.0) < 0.0 || inner.resolve(1.0) < 0.0 {
                    return Err(invalid("gradient radii must be nonnegative"));
                }
                Ok(Self::Radial {
                    center,
                    focus,
                    radius,
                    inner,
                })
            }
            _ => Err(invalid(format_args!(
                "unsupported element <{}> in defs",
                element.name
            ))),
        }
    }

    fn resolve(self, viewport: Point) -> Result<Option<Equation>, ModelError> {
        let point = |[x, y]: [Length; 2]| {
            Point::new(x.resolve(viewport.x), y.resolve(viewport.y)).checked()
        };
        match self {
            Self::Linear { start, end } => {
                let origin = point(start)?;
                let v = point(end)? - origin;
                let length = v.length();
                if length == 0.0 {
                    return Ok(None);
                }
                let unit = Point::new(v.x / length, v.y / length);
                Ok(Some(Equation::Linear {
                    origin,
                    unit,
                    length,
                }))
            }
            Self::Radial {
                center,
                focus,
                radius,
                inner,
            } => {
                let center = point(center)?;
                let focus = point(focus)?;
                let radius = radius.resolve(diagonal(viewport));
                let inner = inner.resolve(diagonal(viewport));
                if inner > radius {
                    return Err(invalid("inner gradient radius exceeds outer radius"));
                }
                if radius == 0.0 || inner == radius {
                    return Ok(None);
                }
                let displacement = focus - center;
                let distance = displacement.length();
                let maximum = (radius - inner) * (1.0 - 1e-9);
                let focus = if distance > maximum {
                    center
                        + Point::new(displacement.x / distance, displacement.y / distance) * maximum
                } else {
                    focus
                };
                let offset = center - focus;
                let offset = Point::new(offset.x / radius, offset.y / radius);
                let inner = inner / radius;
                let growth = 1.0 - inner;
                let quadratic = growth * growth - offset.dot(offset);
                if quadratic <= 0.0 || !quadratic.is_finite() {
                    return Ok(None);
                }
                Ok(Some(Equation::Radial {
                    focus,
                    radius,
                    offset,
                    inner,
                    growth,
                    quadratic,
                }))
            }
        }
    }
}

enum Equation {
    Linear {
        origin: Point,
        unit: Point,
        length: f64,
    },
    Radial {
        focus: Point,
        radius: f64,
        offset: Point,
        inner: f64,
        growth: f64,
        quadratic: f64,
    },
}

impl Equation {
    fn position(&self, point: Point) -> f64 {
        match *self {
            Self::Linear {
                origin,
                unit,
                length,
            } => (point - origin).dot(unit) / length,
            Self::Radial {
                focus,
                radius,
                offset,
                inner,
                growth,
                quadratic,
            } => {
                // Solve the intersection of the sample and the interpolated circle.
                let q = point - focus;
                let q = Point::new(q.x / radius, q.y / radius);
                if q.x.abs().max(q.y.abs()) > 1e140 {
                    return f64::INFINITY;
                }
                let constant = q.dot(q) - inner * inner;
                if constant <= 0.0 {
                    return 0.0;
                }
                let half_linear = q.dot(offset) + inner * growth;
                let root = (half_linear * half_linear + quadratic * constant).sqrt();
                if half_linear >= 0.0 {
                    constant / (root + half_linear)
                } else {
                    (root - half_linear) / quadratic
                }
            }
        }
    }
}

pub(super) struct GradientPaint {
    index: usize,
    inverse: Affine,
    equation: Equation,
    opacity: f32,
}

impl GradientPaint {
    pub(super) fn cost(&self, gradients: &Gradients<'_>) -> usize {
        // Include coordinate evaluation, stop search and color conversion.
        16 + sort_factor(gradients.entries[self.index].stops.len())
    }

    pub(super) fn sample(&self, point: Point, gradients: &Gradients<'_>) -> Color {
        let position = self.equation.position(self.inverse.point(point));
        gradients.entries[self.index].sample(position, self.opacity)
    }
}
