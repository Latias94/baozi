use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::ops::invalid;
use crate::profile::Profile2D;
use crate::recipe::{DecalGradient, DecalPattern};

use super::pattern::{over_background, stroke_radius, validate_color};

type Point = [f64; 2];
type Color = [f32; 4];
const SAMPLES: usize = 4;

pub(super) struct Sketch<'a> {
    profile: &'a Profile2D,
    point_count: usize,
    extent: Point,
    bounds: [Point; 2],
    fill: Option<Color>,
    gradient: Option<&'a DecalGradient>,
    stroke: Option<(Color, f64)>,
    background: Option<Color>,
}

pub(crate) fn validate_pattern_paint(pattern: &DecalPattern) -> Result<(), ModelError> {
    match pattern {
        DecalPattern::Sketch {
            fill,
            gradient,
            stroke,
            stroke_width,
            background,
            ..
        } => {
            if fill.is_none() && gradient.is_none() && stroke.is_none() {
                return Err(invalid(
                    "sketch decal requires at least one of fill, gradient, or stroke",
                ));
            }
            for &color in fill.iter().chain(stroke).chain(background) {
                validate_color(color)?;
            }
            if let Some(width) = stroke_width {
                stroke_radius(*width)?;
            }
            if let Some(gradient) = gradient {
                validate_gradient(gradient)?;
            }
        }
        DecalPattern::Image { tint, .. } => {
            validate_color(*tint)?;
        }
        DecalPattern::Svg {
            tint, background, ..
        } => {
            validate_color(*tint)?;
            if let Some(color) = background {
                validate_color(*color)?;
            }
        }
        _ => {}
    }
    if pattern.image_ref().is_some_and(str::is_empty) {
        return Err(invalid("image decal requires a nonempty logical_ref"));
    }
    Ok(())
}

fn validate_gradient(gradient: &DecalGradient) -> Result<(), ModelError> {
    let uv = |point: &[f32; 2]| point.iter().all(|coord| (0.0..=1.0).contains(coord));
    let (a, b) = match gradient {
        DecalGradient::Linear {
            start,
            end,
            color_a,
            color_b,
        } => {
            if !uv(start) || !uv(end) || start == end {
                return Err(invalid(
                    "linear decal gradient needs distinct start and end UVs in [0, 1]",
                ));
            }
            (color_a, color_b)
        }
        DecalGradient::Radial {
            center,
            radius,
            color_a,
            color_b,
        } => {
            if !uv(center) || !radius.is_finite() || *radius <= 0.0 {
                return Err(invalid(
                    "radial decal gradient needs a center UV in [0, 1] and a positive finite radius",
                ));
            }
            (color_a, color_b)
        }
    };
    validate_color(*a)?;
    validate_color(*b)?;
    Ok(())
}

impl<'a> Sketch<'a> {
    pub(super) fn new(
        pattern: &'a DecalPattern,
        extent: Point,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let DecalPattern::Sketch {
            profile,
            fill,
            gradient,
            stroke,
            stroke_width,
            background,
        } = pattern
        else {
            unreachable!("sketch pattern")
        };
        if !extent
            .into_iter()
            .all(|size| size.is_finite() && size > 0.0)
        {
            return Err(invalid("sketch projection has no finite metric extent"));
        }
        let point_count = profile.point_count()?;
        ledger.charge_work(product(point_count, point_count)?)?;
        profile.validate_with_control(ledger.budget(), control)?;
        let mut bounds = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
        for point in &profile.outer {
            control.check()?;
            for axis in 0..2 {
                bounds[0][axis] = bounds[0][axis].min(point[axis]);
                bounds[1][axis] = bounds[1][axis].max(point[axis]);
            }
        }
        let stroke = stroke.map(|color| {
            let radius = f64::from(stroke_width.unwrap_or(0.02)) * 0.5 * extent[0].min(extent[1]);
            (color, radius)
        });
        Ok(Self {
            profile,
            point_count,
            extent,
            bounds,
            fill: *fill,
            gradient: gradient.as_ref(),
            stroke,
            background: *background,
        })
    }

    pub(super) fn sample(
        &self,
        uv: Point,
        uv_steps: [Point; 2],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Color, ModelError> {
        let metric = |uv: Point| std::array::from_fn(|axis| (uv[axis] - 0.5) * self.extent[axis]);
        let steps = uv_steps
            .map(|step| std::array::from_fn::<_, 2, _>(|axis| step[axis] * self.extent[axis]));
        let reach = 0.5 * (steps[0][0].hypot(steps[0][1]) + steps[1][0].hypot(steps[1][1]));
        let radius = self.stroke.map_or(0.0, |(_, radius)| radius);
        let p = metric(uv);
        if (0..2).any(|i| {
            p[i] < self.bounds[0][i] - radius - reach || p[i] > self.bounds[1][i] + radius + reach
        }) {
            return Ok(self.background.unwrap_or_default());
        }
        ledger.charge_bake_work(self.point_count)?;
        let (inside, distance) = self.classify(p, control)?;
        if reach == 0.0 || distance > radius + reach {
            return Ok(self.paint(uv, inside, f32::from(distance <= radius)));
        }

        ledger.charge_bake_work(product(self.point_count, SAMPLES * SAMPLES)?)?;
        let mut sum = [0.0; 4];
        for y in 0..SAMPLES {
            for x in 0..SAMPLES {
                let [x, y] = [x, y].map(|sample| (sample as f64 + 0.5) / SAMPLES as f64 - 0.5);
                let at = std::array::from_fn(|i| uv[i] + x * uv_steps[0][i] + y * uv_steps[1][i]);
                let (inside, distance) = self.classify(metric(at), control)?;
                let half_cell = reach / SAMPLES as f64;
                // Integrate the signed-distance band across this subcell. Differencing both
                // edges keeps strokes narrower than a subcell proportional to their width.
                let ramp = |offset: f64| (0.5 + offset / (2.0 * half_cell)).clamp(0.0, 1.0);
                let coverage = ramp(radius - distance) - ramp(-radius - distance);
                let color = self.paint(at, inside, coverage as f32).map(f64::from);
                for i in 0..3 {
                    sum[i] += color[i] * color[3];
                }
                sum[3] += color[3];
            }
        }
        if sum[3] == 0.0 {
            return Ok([0.0; 4]);
        }
        Ok(std::array::from_fn(|i| {
            if i < 3 {
                (sum[i] / sum[3]) as f32
            } else {
                (sum[3] / (SAMPLES * SAMPLES) as f64) as f32
            }
        }))
    }

    fn paint(&self, uv: Point, inside: bool, coverage: f32) -> Color {
        let mut color = self.background.unwrap_or_default();
        if inside {
            if let Some(fill) = self.fill {
                color = over_background(fill, Some(color));
            }
            if let Some(gradient) = self.gradient {
                color = over_background(gradient_at(gradient, uv), Some(color));
            }
        }
        if let Some((mut stroke, _)) = self.stroke {
            stroke[3] *= coverage;
            color = over_background(stroke, Some(color));
        }
        color
    }

    fn classify(&self, [x, y]: Point, control: CsgControl<'_>) -> Result<(bool, f64), ModelError> {
        let mut inside = false;
        let mut nearest = f64::INFINITY;
        for ring in std::iter::once(&self.profile.outer).chain(&self.profile.holes) {
            for (i, (&[ax, ay], &[bx, by])) in
                ring.iter().zip(ring.iter().cycle().skip(1)).enumerate()
            {
                if i.is_multiple_of(128) {
                    control.check()?;
                }
                let dx = bx - ax;
                let dy = by - ay;
                if (ay > y) != (by > y) && x < ax + ((y - ay) / dy) * dx {
                    inside = !inside;
                }
                let length = dx.hypot(dy);
                let [ux, uy] = [dx / length, dy / length];
                let [px, py] = [x - ax, y - ay];
                let t = (px * ux + py * uy).clamp(0.0, length);
                nearest = nearest.min((px - t * ux).hypot(py - t * uy));
            }
        }
        Ok((inside, nearest))
    }
}

fn gradient_at(gradient: &DecalGradient, uv: Point) -> Color {
    let (t, a, b) = match *gradient {
        DecalGradient::Linear {
            start,
            end,
            color_a,
            color_b,
        } => {
            let [x, y] = start.map(f64::from);
            let [dx, dy] = [f64::from(end[0]) - x, f64::from(end[1]) - y];
            let t = ((uv[0] - x) * dx + (uv[1] - y) * dy) / (dx * dx + dy * dy);
            (t, color_a, color_b)
        }
        DecalGradient::Radial {
            center,
            radius,
            color_a,
            color_b,
        } => {
            let [x, y] = center.map(f64::from);
            let t = (uv[0] - x).hypot(uv[1] - y) / f64::from(radius);
            (t, color_a, color_b)
        }
    };
    let t = t.clamp(0.0, 1.0) as f32;
    std::array::from_fn(|i| a[i] * (1.0 - t) + b[i] * t)
}
