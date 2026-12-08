//! Procedural fills and round-ended vector strokes in normalized projector coordinates.

use std::f64::consts::TAU;
use std::ops::Range;
use std::sync::Arc;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::ResolvedImageSource;
use crate::ops::invalid;
use crate::ops::surface_atlas::buffer;
use crate::recipe::DecalPattern;
use crate::texture::{baked::BakedPixels, external::sample_rgba};

use super::{font, projection::Projection, sketch::Sketch, supports_char, validate_pattern_paint};

const MAX_GLYPHS: usize = 64;
const MAX_STROKE_SEGMENTS: usize = 512;
const TEXT_MARGIN: f64 = 0.1;
const BADGE_BORDER: f64 = 0.06;
const BADGE_TEXT_MARGIN: f64 = 0.16;
const BADGE_STROKE_RADIUS_GRID: f64 = 0.35;
const LINE_SPACING: f64 = 1.35;

type Point = [f64; 2];
type Segment = [Point; 2];
type Color = [f32; 4];

/// Frozen geometry in the unit projection rectangle.
pub(super) enum Pattern<'a> {
    Text {
        text: Option<TextStrokes>,
        ink: Color,
        background: Option<Color>,
    },
    CautionStripes {
        direction: Point,
        pairs: f64,
        colors: [Color; 2],
    },
    RadialDial {
        ticks: u32,
        major_every: u32,
        min_radius_squared: f64,
        minor_radius_squared: f64,
        max_radius_squared: f64,
        ink: Color,
        background: Option<Color>,
    },
    Badge {
        text: Option<TextStrokes>,
        inset_uv: Point,
        border: Color,
        fill: Color,
        ink: Color,
    },
    Polyline {
        points: &'a [[f32; 2]],
        closed: bool,
        radius_squared: f64,
        ink: Color,
    },
    Sketch(Sketch<'a>),
    Image {
        source: Arc<ResolvedImageSource>,
        tint: Color,
    },
    Svg {
        pixels: BakedPixels,
        tint: Color,
    },
}

impl<'a> Pattern<'a> {
    pub(super) fn new(
        pattern: &'a DecalPattern,
        projection: &Projection,
        raster: ([u32; 2], Option<Arc<ResolvedImageSource>>),
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        validate_pattern_paint(pattern)?;
        let short_side_uv = projection.short_side_uv();
        let (size, source) = raster;
        match pattern {
            DecalPattern::Text {
                text,
                color,
                background,
                stroke_width,
            } => {
                let background = background.map(validate_color).transpose()?;
                let ink = over_background(validate_color(*color)?, background);
                let text = TextStrokes::new(
                    text,
                    TEXT_MARGIN,
                    short_side_uv,
                    Some(stroke_radius(*stroke_width)?),
                    ledger,
                    control,
                )?;
                Ok(Self::Text {
                    text,
                    ink,
                    background,
                })
            }
            DecalPattern::CautionStripes {
                color_a,
                color_b,
                count,
                angle_deg,
            } => {
                if *count == 0 || !angle_deg.is_finite() {
                    return Err(invalid(
                        "caution stripes require a positive count and finite angle",
                    ));
                }
                let (sine, cosine) = (f64::from(*angle_deg) % 360.0).to_radians().sin_cos();
                let [width, height] = projection.metric_extent();
                let mut direction = [cosine, sine];
                if width != height {
                    let longest = width.max(height);
                    let [u, v] = if width.is_finite() && width > 0.0 {
                        [width / longest, height / longest]
                    } else {
                        // The unwrapped cylindrical width may overflow or underflow.
                        [short_side_uv[1], short_side_uv[0]]
                    };
                    let [x, y] = [cosine * u, sine * v];
                    let span = x.abs() + y.abs();
                    if span > 0.0 {
                        // Preserve the phase span between the two farthest corners.
                        let prior_span = cosine.abs() + sine.abs();
                        direction = [prior_span * (x / span), prior_span * (y / span)];
                    }
                }
                Ok(Self::CautionStripes {
                    direction,
                    pairs: f64::from(*count),
                    colors: [validate_color(*color_a)?, validate_color(*color_b)?],
                })
            }
            DecalPattern::RadialDial {
                ticks,
                major_every,
                color,
                background,
                inner_radius,
                outer_radius,
            } => {
                if *ticks == 0 || *major_every == 0 {
                    return Err(invalid(
                        "radial decal requires positive ticks and major_every",
                    ));
                }
                let inner = f64::from(*inner_radius);
                let outer = f64::from(*outer_radius);
                if !inner.is_finite() || !outer.is_finite() || inner < 0.0 || inner >= outer {
                    return Err(invalid(
                        "radial decal requires 0 <= inner_radius < outer_radius with finite radii",
                    ));
                }
                let background = background.map(validate_color).transpose()?;
                Ok(Self::RadialDial {
                    ticks: *ticks,
                    major_every: *major_every,
                    min_radius_squared: inner * inner,
                    minor_radius_squared: ((inner + outer) * 0.5).powi(2),
                    max_radius_squared: outer * outer,
                    ink: over_background(validate_color(*color)?, background),
                    background,
                })
            }
            DecalPattern::Badge {
                border_color,
                fill_color,
                text,
                text_color,
                stroke_width,
            } => {
                let fill = validate_color(*fill_color)?;
                let border = validate_color(*border_color)?;
                let ink = over_background(validate_color(*text_color)?, Some(fill));
                let text = TextStrokes::new(
                    text,
                    BADGE_TEXT_MARGIN,
                    short_side_uv,
                    stroke_width.map(stroke_radius).transpose()?,
                    ledger,
                    control,
                )?;
                Ok(Self::Badge {
                    text,
                    inset_uv: short_side_uv.map(|scale| scale * BADGE_BORDER),
                    border,
                    fill,
                    ink,
                })
            }
            DecalPattern::Polyline {
                points,
                closed,
                color,
                stroke_width,
            } => {
                if points.len() < 2 {
                    return Err(invalid("polyline decal requires at least two points"));
                }
                check_segment_limit(segment_count(points, *closed))?;
                ledger.charge_work(points.len())?;
                for point in points {
                    control.check()?;
                    if !point.iter().all(|value| (0.0..=1.0).contains(value)) {
                        return Err(invalid("polyline decal points must be in [0, 1]"));
                    }
                }
                Ok(Self::Polyline {
                    points,
                    closed: *closed,
                    radius_squared: stroke_radius(*stroke_width)?.powi(2),
                    ink: validate_color(*color)?,
                })
            }
            DecalPattern::Sketch { .. } => {
                Sketch::new(pattern, projection.metric_extent(), ledger, control).map(Self::Sketch)
            }
            DecalPattern::Image { tint, .. } => {
                let source = source
                    .filter(|source| matches!(source.as_ref(), ResolvedImageSource::Rgba8 { .. }))
                    .ok_or_else(|| invalid("image decal requires RGBA8 image pixels"))?;
                Ok(Self::Image {
                    source,
                    tint: *tint,
                })
            }
            DecalPattern::Svg {
                tint, background, ..
            } => {
                let Some(ResolvedImageSource::Svg(text)) = source.as_deref() else {
                    return Err(invalid("svg decal requires SVG source text"));
                };
                let pixels = crate::texture::svg::rasterize(
                    text,
                    size[0],
                    size[1],
                    *background,
                    ledger,
                    control,
                )?;
                Ok(Self::Svg {
                    pixels,
                    tint: *tint,
                })
            }
        }
    }

    pub(super) fn has_filtered_alpha(&self) -> bool {
        matches!(
            self,
            Self::Sketch(_) | Self::Image { .. } | Self::Svg { .. }
        )
    }

    pub(super) fn discard(self, ledger: &mut ModelLedger) {
        if let Self::Svg { pixels, .. } = self {
            pixels.discard(ledger);
        }
    }

    pub(super) fn cap_height_uv(&self) -> Option<f64> {
        match self {
            Self::Text { text, .. } | Self::Badge { text, .. } => {
                text.as_ref().map(|text| font::HEIGHT / text.uv_to_grid[1])
            }
            _ => None,
        }
    }

    pub(super) fn sample(
        &self,
        uv: Point,
        steps: impl FnOnce() -> [Point; 2],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<Color>, ModelError> {
        ledger.charge_bake_work(1)?;
        Ok(match self {
            Self::Text {
                text,
                ink,
                background,
            } => {
                if let Some(text) = text
                    && text.hits(uv, ledger)?
                {
                    Some(*ink)
                } else {
                    *background
                }
            }
            Self::CautionStripes {
                direction: [x, y],
                pairs,
                colors,
            } => {
                let along = 0.5 + (uv[0] - 0.5) * x + (uv[1] - 0.5) * y;
                let odd_band = (along * pairs).rem_euclid(1.0) >= 0.5;
                Some(colors[usize::from(odd_band)])
            }
            Self::RadialDial {
                ticks,
                major_every,
                min_radius_squared,
                minor_radius_squared,
                max_radius_squared,
                ink,
                background,
            } => {
                let [x, y] = uv.map(|coordinate| coordinate - 0.5);
                let radius_squared = x * x + y * y;
                if radius_squared == 0.0
                    || !(*min_radius_squared..=*max_radius_squared).contains(&radius_squared)
                {
                    return Ok(*background);
                }

                // Tick zero is on +U. Major ticks span the full annulus and
                // minor ticks span its outer half. Width is a fraction of angular spacing.
                let tick = y.atan2(x) / TAU * f64::from(*ticks);
                let nearest = tick.round();
                let index = (nearest as i64).rem_euclid(i64::from(*ticks)) as u32;
                let major = index.is_multiple_of(*major_every);
                let half_width = if major { 0.12 } else { 0.08 };
                if (tick - nearest).abs() <= half_width
                    && (major || radius_squared >= *minor_radius_squared)
                {
                    Some(*ink)
                } else {
                    *background
                }
            }
            Self::Badge {
                text,
                inset_uv,
                border,
                fill,
                ink,
            } => {
                if !uv
                    .into_iter()
                    .zip(inset_uv)
                    .all(|(point, &inset)| (inset..=1.0 - inset).contains(&point))
                {
                    Some(*border)
                } else if let Some(text) = text
                    && text.hits(uv, ledger)?
                {
                    Some(*ink)
                } else {
                    Some(*fill)
                }
            }
            Self::Polyline {
                points,
                closed,
                radius_squared,
                ink,
            } => {
                ledger.charge_bake_work(segment_count(points, *closed))?;
                let hits = |a: [f32; 2], b: [f32; 2]| {
                    hits_segment([a.map(f64::from), b.map(f64::from)], uv, *radius_squared)
                };
                let covered = points.windows(2).any(|pair| hits(pair[0], pair[1]))
                    || (*closed && hits(points[points.len() - 1], points[0]));
                covered.then_some(*ink)
            }
            Self::Sketch(sketch) => Some(sketch.sample(uv, steps(), ledger, control)?),
            Self::Image { source, tint } => {
                let ResolvedImageSource::Rgba8 {
                    width,
                    height,
                    pixels,
                } = source.as_ref()
                else {
                    unreachable!("validated image pattern");
                };
                Some(tinted(sample_rgba(pixels, [*width, *height], uv), *tint))
            }
            Self::Svg { pixels, tint } => Some(tinted(
                sample_rgba(pixels.data.as_flattened(), pixels.size(), uv),
                *tint,
            )),
        })
    }
}

fn tinted(color: Color, tint: Color) -> Color {
    std::array::from_fn(|i| color[i] * tint[i])
}

fn segment_count(points: &[[f32; 2]], closed: bool) -> usize {
    points.len() - 1 + usize::from(closed)
}

fn check_segment_limit(count: usize) -> Result<(), ModelError> {
    if count > MAX_STROKE_SEGMENTS {
        return Err(ModelError::new(
            ModelErrorKind::BudgetExceeded,
            format!("decal strokes exceed the limit of {MAX_STROKE_SEGMENTS} segments"),
        ));
    }
    Ok(())
}

pub(super) fn validate_color(color: Color) -> Result<Color, ModelError> {
    if color.iter().all(|value| (0.0..=1.0).contains(value)) {
        Ok(color)
    } else {
        Err(invalid(
            "decal RGBA components must be finite and in [0, 1]",
        ))
    }
}

pub(super) fn stroke_radius(width: f32) -> Result<f64, ModelError> {
    if !width.is_finite() || width <= 0.0 {
        return Err(invalid("decal stroke width must be finite and positive"));
    }
    Ok(0.5 * f64::from(width))
}

pub(super) fn over_background(foreground: Color, background: Option<Color>) -> Color {
    let Some(background) = background else {
        return foreground;
    };
    let front = f64::from(foreground[3]);
    let back = f64::from(background[3]) * (1.0 - front);
    let alpha = front + back;
    if alpha == 0.0 {
        return [0.0; 4];
    }
    let mut color = [0.0; 4];
    for channel in 0..3 {
        color[channel] = ((f64::from(foreground[channel]) * front
            + f64::from(background[channel]) * back)
            / alpha) as f32;
    }
    color[3] = alpha as f32;
    color
}

pub(super) struct TextStrokes {
    glyphs: Vec<&'static [font::GridStroke]>,
    lines: Vec<TextLine>,
    uv_to_grid: Point,
    center_y: f64,
    pitch: f64,
    radius: f64,
}

struct TextLine {
    glyphs: Range<usize>,
    width: f64,
    descent: f64,
}

impl TextStrokes {
    fn new(
        text: &str,
        margin: f64,
        short_side_uv: Point,
        radius: Option<f64>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<Self>, ModelError> {
        let mut glyph_count = 0;
        let mut segment_count = 0;
        let mut line_count = 1;
        for scalar in text.chars() {
            control.check()?;
            ledger.charge_work(1)?;
            glyph_count += 1;
            if glyph_count > MAX_GLYPHS {
                return Err(ModelError::new(
                    ModelErrorKind::BudgetExceeded,
                    format!("decal text exceeds the limit of {MAX_GLYPHS} glyphs"),
                ));
            }
            if !supports_char(scalar) {
                return Err(invalid(format!(
                    "unsupported decal text character {scalar:?} (U+{:04X})",
                    u32::from(scalar),
                )));
            }
            line_count += usize::from(scalar == '\n');
            segment_count += font::glyph(scalar).len();
            check_segment_limit(segment_count)?;
        }

        if segment_count == 0 {
            return Ok(None);
        }
        ledger.charge_work(glyph_count + segment_count)?;
        let mut glyphs = buffer(glyph_count + 1 - line_count, ledger)?;
        let mut lines = buffer(line_count, ledger)?;
        let mut width: f64 = 0.0;
        let mut descent: f64 = 0.0;
        for line in text.split('\n') {
            control.check()?;
            let first = glyphs.len();
            glyphs.extend(line.chars().map(font::glyph));
            let range = first..glyphs.len();
            let line_descent = f64::from(
                glyphs[range.clone()]
                    .iter()
                    .flat_map(|glyph| glyph.iter().flatten())
                    .fold(0_i8, |lowest, point| lowest.min(point[1])),
            );
            let line_width = if range.is_empty() {
                0.0
            } else {
                (range.len() - 1) as f64 * font::ADVANCE + font::WIDTH
            };
            width = width.max(line_width);
            descent = descent.min(line_descent);
            lines.push(TextLine {
                glyphs: range,
                width: line_width,
                descent: line_descent,
            });
        }
        let pitch = LINE_SPACING * (font::HEIGHT - descent);
        let bottom = lines[line_count - 1].descent - (line_count - 1) as f64 * pitch;
        let height = font::HEIGHT - bottom;
        let size = (1.0 - 2.0 * margin) / (width * short_side_uv[0]).max(height * short_side_uv[1]);
        Ok(Some(Self {
            glyphs,
            lines,
            // Keep the reciprocal finite even for extreme projector aspect ratios.
            uv_to_grid: short_side_uv.map(|scale| (scale * size).max(f64::MIN_POSITIVE).recip()),
            center_y: (font::HEIGHT + bottom) * 0.5,
            pitch,
            radius: radius.map_or(BADGE_STROKE_RADIUS_GRID, |radius| radius / size),
        }))
    }

    fn hits(&self, [u, v]: Point, ledger: &mut ModelLedger) -> Result<bool, ModelError> {
        let x = (u - 0.5) * self.uv_to_grid[0];
        let y = (v - 0.5) * self.uv_to_grid[1] + self.center_y;
        ledger.charge_bake_work(self.lines.len() - 1)?;
        for (index, line) in self.lines.iter().enumerate() {
            let point = [x + line.width * 0.5, y + index as f64 * self.pitch];
            if self.hits_line(line, point, ledger)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn hits_line(
        &self,
        line: &TextLine,
        [x, y]: Point,
        ledger: &mut ModelLedger,
    ) -> Result<bool, ModelError> {
        let radius = self.radius;
        if !(line.descent - radius..=font::HEIGHT + radius).contains(&y) {
            return Ok(false);
        }
        // Glyph cells start at multiples of ADVANCE. Include neighbors whose
        // strokes could reach this sample, even when the stroke spans cells.
        let first = ((x - radius - font::WIDTH) / font::ADVANCE).ceil() as usize;
        let end = ((x + radius) / font::ADVANCE).floor() + 1.0;
        let Some(glyphs) =
            self.glyphs[line.glyphs.clone()].get(first..(end as usize).min(line.glyphs.len()))
        else {
            return Ok(false);
        };
        let radius_squared = radius * radius;
        for (index, glyph) in (first..).zip(glyphs) {
            ledger.charge_bake_work(1 + glyph.len())?;
            let point = [x - index as f64 * font::ADVANCE, y];
            if glyph
                .iter()
                .any(|stroke| hits_segment(stroke.map(|p| p.map(f64::from)), point, radius_squared))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn hits_segment([[ax, ay], [bx, by]]: Segment, [x, y]: Point, radius_squared: f64) -> bool {
    let dx = bx - ax;
    let dy = by - ay;
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared == 0.0 {
        0.0
    } else {
        (((x - ax) * dx + (y - ay) * dy) / length_squared).clamp(0.0, 1.0)
    };
    let dx = x - (ax + t * dx);
    let dy = y - (ay + t * dy);
    dx * dx + dy * dy <= radius_squared
}
