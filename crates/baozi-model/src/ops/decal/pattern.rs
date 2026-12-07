//! Procedural fills and round-ended vector strokes in normalized projector coordinates.

use std::f64::consts::TAU;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::ops::invalid;
use crate::recipe::DecalPattern;

use super::font;

const MAX_GLYPHS: usize = 64;
const MAX_STROKE_SEGMENTS: usize = 512;
const TEXT_MARGIN: f64 = 0.1;
const BADGE_BORDER: f64 = 0.06;
const BADGE_TEXT_MARGIN: f64 = 0.16;
const BADGE_STROKE_RADIUS_GRID: f64 = 0.35;

type Point = [f64; 2];
type Segment = [Point; 2];
type Color = [f32; 4];

/// Frozen geometry in the unit projection rectangle.
pub(super) enum Pattern<'a> {
    Text {
        text: TextStrokes,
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
        text: TextStrokes,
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
}

impl<'a> Pattern<'a> {
    pub(super) fn new(
        pattern: &'a DecalPattern,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        match pattern {
            DecalPattern::Text {
                text,
                color,
                background,
                stroke_width,
            } => {
                let background = background.map(validate_color).transpose()?;
                let ink = over_background(validate_color(*color)?, background);
                let radius_squared = stroke_radius_squared(*stroke_width)?;
                let text =
                    TextStrokes::new(text, TEXT_MARGIN, Some(radius_squared), ledger, control)?;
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
                Ok(Self::CautionStripes {
                    direction: [cosine, sine],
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
            } => {
                let fill = validate_color(*fill_color)?;
                let border = validate_color(*border_color)?;
                let ink = over_background(validate_color(*text_color)?, Some(fill));
                let text = TextStrokes::new(text, BADGE_TEXT_MARGIN, None, ledger, control)?;
                Ok(Self::Badge {
                    text,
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
                    radius_squared: stroke_radius_squared(*stroke_width)?,
                    ink: validate_color(*color)?,
                })
            }
        }
    }

    pub(super) fn sample(
        &self,
        uv: Point,
        ledger: &mut ModelLedger,
    ) -> Result<Option<Color>, ModelError> {
        ledger.charge_work(1)?;
        Ok(match self {
            Self::Text {
                text,
                ink,
                background,
            } => {
                if text.hits(uv, ledger)? {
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
                border,
                fill,
                ink,
            } => {
                let interior = BADGE_BORDER..=1.0 - BADGE_BORDER;
                if !uv.iter().all(|coordinate| interior.contains(coordinate)) {
                    Some(*border)
                } else if text.hits(uv, ledger)? {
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
                ledger.charge_work(segment_count(points, *closed))?;
                let hits = |a: [f32; 2], b: [f32; 2]| {
                    hits_segment([a.map(f64::from), b.map(f64::from)], uv, *radius_squared)
                };
                let covered = points.windows(2).any(|pair| hits(pair[0], pair[1]))
                    || (*closed && hits(points[points.len() - 1], points[0]));
                covered.then_some(*ink)
            }
        })
    }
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

fn validate_color(color: Color) -> Result<Color, ModelError> {
    if color.iter().all(|value| (0.0..=1.0).contains(value)) {
        Ok(color)
    } else {
        Err(invalid(
            "decal RGBA components must be finite and in [0, 1]",
        ))
    }
}

fn stroke_radius_squared(width: f32) -> Result<f64, ModelError> {
    if !width.is_finite() || width <= 0.0 {
        return Err(invalid("decal stroke width must be finite and positive"));
    }
    Ok((0.5 * f64::from(width)).powi(2))
}

fn over_background(foreground: Color, background: Option<Color>) -> Color {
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
    segments: Vec<Segment>,
    radius_squared: f64,
}

impl TextStrokes {
    fn new(
        text: &str,
        margin: f64,
        radius_squared: Option<f64>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let mut glyph_count = 0;
        let mut segment_count = 0;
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
            segment_count += glyph(scalar)?.len();
            check_segment_limit(segment_count)?;
        }

        let mut segments = Vec::new();
        if segment_count == 0 {
            return Ok(Self {
                segments,
                radius_squared: 0.0,
            });
        }
        ledger.charge_work(glyph_count + segment_count)?;
        ledger.charge_buffer(segment_count, size_of::<Segment>())?;
        segments
            .try_reserve_exact(segment_count)
            .map_err(|error| ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string()))?;

        let width = (glyph_count - 1) as f64 * font::ADVANCE + font::WIDTH;
        let size = (1.0 - 2.0 * margin) / width.max(font::HEIGHT);
        let left = (1.0 - width * size) * 0.5;
        let bottom = (1.0 - font::HEIGHT * size) * 0.5;
        for (index, scalar) in text.chars().enumerate() {
            control.check()?;
            let x = left + index as f64 * font::ADVANCE * size;
            segments.extend(glyph(scalar)?.iter().map(|stroke| {
                stroke.map(|[u, v]| [x + f64::from(u) * size, bottom + f64::from(v) * size])
            }));
        }
        Ok(Self {
            segments,
            radius_squared: radius_squared.unwrap_or((BADGE_STROKE_RADIUS_GRID * size).powi(2)),
        })
    }

    fn hits(&self, uv: Point, ledger: &mut ModelLedger) -> Result<bool, ModelError> {
        ledger.charge_work(self.segments.len())?;
        Ok(self
            .segments
            .iter()
            .any(|stroke| hits_segment(*stroke, uv, self.radius_squared)))
    }
}

fn glyph(scalar: char) -> Result<&'static [[[u8; 2]; 2]], ModelError> {
    font::glyph(scalar).ok_or_else(|| {
        invalid(format!(
            "unsupported decal text scalar U+{:04X}",
            u32::from(scalar)
        ))
    })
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
