use baozi_core::ColorInterpretation;

use crate::error::ModelError;

use super::geometry::diagonal;
use super::gradient::{GradientPaint, Gradients};
use super::syntax::{Affine, Bounds, Length, Point, number_prefix, opacity, trim};
use super::xml::{Element, identifier};
use super::{invalid, limit};

pub(super) type Color = [f32; 4];

pub(super) fn linear(mut color: Color) -> Color {
    for channel in &mut color[..3] {
        *channel = ColorInterpretation::srgb_to_linear_channel(*channel);
    }
    color
}

pub(super) fn premultiply(color: Color) -> Color {
    [
        color[0] * color[3],
        color[1] * color[3],
        color[2] * color[3],
        color[3],
    ]
}

pub(super) fn scale(color: Color, opacity: f32) -> Color {
    color.map(|channel| channel * opacity)
}

pub(super) fn over(destination: &mut Color, source: Color) {
    let remainder = 1.0 - source[3];
    for i in 0..4 {
        destination[i] = source[i] + destination[i] * remainder;
    }
}

#[derive(Clone, Copy)]
pub(super) enum PaintSpec<'text> {
    None,
    Solid(Color),
    Gradient(&'text str),
}

impl<'text> PaintSpec<'text> {
    fn parse(text: &'text str) -> Result<Self, ModelError> {
        let text = trim(text);
        if text.eq_ignore_ascii_case("none") {
            return Ok(Self::None);
        }
        if let Some((name, arguments)) = text.split_once('(')
            && trim(name).eq_ignore_ascii_case("url")
        {
            let target = arguments
                .strip_suffix(')')
                .map(trim)
                .ok_or_else(|| invalid("malformed paint URL"))?;
            let target = target
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| target.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(target);
            let id = target
                .strip_prefix('#')
                .filter(|id| identifier(id))
                .ok_or_else(|| invalid("external paint URL is unsupported; expected url(#id)"))?;
            return Ok(Self::Gradient(id));
        }
        Ok(Self::Solid(color(text)?))
    }

    pub(super) fn prepare(
        self,
        opacity: f32,
        bounds: Bounds,
        viewport: Point,
        matrix: Affine,
        gradients: &Gradients<'_>,
    ) -> Result<Paint, ModelError> {
        Ok(match self {
            Self::None => Paint::None,
            Self::Solid(color) => Paint::solid(linear(color), opacity),
            Self::Gradient(id) => gradients.prepare(id, opacity, bounds, viewport, matrix)?,
        })
    }
}

pub(super) enum Paint {
    None,
    Solid(Color),
    Gradient(GradientPaint),
}

impl Paint {
    pub(super) fn solid(color: Color, opacity: f32) -> Self {
        let color = scale(premultiply(color), opacity);
        if color[3] == 0.0 {
            Self::None
        } else {
            Self::Solid(color)
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        matches!(self, Self::None)
    }
}

#[derive(Clone, Copy)]
pub(super) enum FillRule {
    NonZero,
    EvenOdd,
}

impl FillRule {
    pub(super) fn contains(self, winding: i64) -> bool {
        match self {
            Self::NonZero => winding != 0,
            Self::EvenOdd => winding % 2 != 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LineCap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LineJoin {
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Copy)]
pub(super) struct Stroke {
    pub(super) width: f64,
    pub(super) cap: LineCap,
    pub(super) join: LineJoin,
    pub(super) miter_limit: f64,
}

#[derive(Clone, Copy)]
pub(super) struct Style<'text> {
    pub(super) fill: PaintSpec<'text>,
    pub(super) stroke: PaintSpec<'text>,
    pub(super) fill_opacity: f32,
    pub(super) stroke_opacity: f32,
    pub(super) fill_rule: FillRule,
    pub(super) stroke_style: Stroke,
}

impl Default for Style<'_> {
    fn default() -> Self {
        Self {
            fill: PaintSpec::Solid([0.0, 0.0, 0.0, 1.0]),
            stroke: PaintSpec::None,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            fill_rule: FillRule::NonZero,
            stroke_style: Stroke {
                width: 1.0,
                cap: LineCap::Butt,
                join: LineJoin::Miter,
                miter_limit: 4.0,
            },
        }
    }
}

impl<'text> Style<'text> {
    pub(super) fn is_attribute(name: &str) -> bool {
        matches!(
            name,
            "fill"
                | "stroke"
                | "opacity"
                | "fill-opacity"
                | "stroke-opacity"
                | "stroke-width"
                | "fill-rule"
                | "stroke-linecap"
                | "stroke-linejoin"
                | "stroke-miterlimit"
                | "style"
        )
    }

    pub(super) fn cascade(
        mut self,
        element: &Element<'text>,
        viewport: Point,
    ) -> Result<(Self, f32), ModelError> {
        let mut element_opacity = 1.0;
        presentation(element, Self::is_attribute, |key, value| {
            self.set(key, value, viewport, &mut element_opacity)
        })?;
        Ok((self, element_opacity))
    }

    fn set(
        &mut self,
        key: &str,
        value: &'text str,
        viewport: Point,
        element_opacity: &mut f32,
    ) -> Result<(), ModelError> {
        let value = trim(value);
        match key {
            "fill" => self.fill = PaintSpec::parse(value)?,
            "stroke" => self.stroke = PaintSpec::parse(value)?,
            "opacity" => *element_opacity = opacity(value)?,
            "fill-opacity" => self.fill_opacity = opacity(value)?,
            "stroke-opacity" => self.stroke_opacity = opacity(value)?,
            "stroke-width" => {
                self.stroke_style.width = Length::parse(value)?.resolve(diagonal(viewport));
                if self.stroke_style.width < 0.0 || !self.stroke_style.width.is_finite() {
                    return Err(invalid("stroke-width must be finite and nonnegative"));
                }
            }
            "fill-rule" => {
                self.fill_rule = match value {
                    "nonzero" => FillRule::NonZero,
                    "evenodd" => FillRule::EvenOdd,
                    _ => return Err(invalid("unsupported fill-rule")),
                }
            }
            "stroke-linecap" => {
                self.stroke_style.cap = match value {
                    "butt" => LineCap::Butt,
                    "round" => LineCap::Round,
                    "square" => LineCap::Square,
                    _ => return Err(invalid("unsupported stroke-linecap")),
                }
            }
            "stroke-linejoin" => {
                self.stroke_style.join = match value {
                    "miter" => LineJoin::Miter,
                    "round" => LineJoin::Round,
                    "bevel" => LineJoin::Bevel,
                    _ => return Err(invalid("unsupported stroke-linejoin")),
                }
            }
            "stroke-miterlimit" => {
                let (value, suffix) = number_prefix(value)?;
                if !suffix.is_empty() || value < 1.0 {
                    return Err(invalid("stroke-miterlimit must be a number at least one"));
                }
                self.stroke_style.miter_limit = value;
            }
            _ => return Err(invalid(format_args!("unsupported style property {key}"))),
        }
        Ok(())
    }
}

/// Applies presentation attributes, then inline declarations in source order.
pub(super) fn presentation<'text>(
    element: &Element<'text>,
    permitted: impl Fn(&str) -> bool,
    mut set: impl FnMut(&str, &'text str) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    for &(key, value) in &element.attributes {
        if key != "style" && permitted(key) {
            set(key, value)?;
        }
    }
    if let Some(style) = element.get("style") {
        if style.len() > 8192 {
            return Err(limit("inline style is too long"));
        }
        for declaration in style.split(';').map(trim).filter(|s| !s.is_empty()) {
            let (key, value) = declaration
                .split_once(':')
                .ok_or_else(|| invalid("malformed inline style"))?;
            let key = trim(key);
            if key == "style" || !permitted(key) {
                return Err(invalid(format_args!("unsupported style property {key}")));
            }
            set(key, trim(value))?;
        }
    }
    Ok(())
}

pub(super) fn color(text: &str) -> Result<Color, ModelError> {
    let text = trim(text);
    if let Some(hex) = text.strip_prefix('#') {
        return hex_color(hex);
    }
    if let Some((name, arguments)) = text.split_once('(') {
        if trim(name).eq_ignore_ascii_case("rgb") || trim(name).eq_ignore_ascii_case("rgba") {
            let arguments = arguments
                .strip_suffix(')')
                .ok_or_else(|| invalid("unclosed rgb() color"))?;
            return rgb_color(arguments, trim(name).eq_ignore_ascii_case("rgba"));
        }
        return Err(invalid("unsupported color function or external URL"));
    }
    if text.len() > 32 {
        return Err(invalid("unsupported color name"));
    }
    if text.eq_ignore_ascii_case("transparent") {
        return Ok([0.0; 4]);
    }
    let rgb: u32 = match text.to_ascii_lowercase().as_str() {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "blue" => 0x0000ff,
        "lime" => 0x00ff00,
        "yellow" => 0xffff00,
        "cyan" | "aqua" => 0x00ffff,
        "magenta" | "fuchsia" => 0xff00ff,
        "gray" | "grey" => 0x808080,
        "silver" => 0xc0c0c0,
        "maroon" => 0x800000,
        "purple" => 0x800080,
        "navy" => 0x000080,
        "olive" => 0x808000,
        "teal" => 0x008080,
        "orange" => 0xffa500,
        "rebeccapurple" => 0x663399,
        _ => return Err(invalid("unsupported color name")),
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    Ok([r, g, b, 255].map(|channel| f32::from(channel) / 255.0))
}

fn hex_color(text: &str) -> Result<Color, ModelError> {
    let bytes = text.as_bytes();
    let digit = |byte| match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(invalid("invalid hexadecimal color")),
    };
    let mut rgba = [255; 4];
    match bytes.len() {
        3 | 4 => {
            for (channel, &byte) in rgba.iter_mut().zip(bytes) {
                *channel = digit(byte)? * 17;
            }
        }
        6 | 8 => {
            for (channel, pair) in rgba.iter_mut().zip(bytes.as_chunks::<2>().0) {
                *channel = digit(pair[0])? * 16 + digit(pair[1])?;
            }
        }
        _ => return Err(invalid("hex color needs three, four, six or eight digits")),
    }
    Ok(rgba.map(|channel| f32::from(channel) / 255.0))
}

fn rgb_color(arguments: &str, require_alpha: bool) -> Result<Color, ModelError> {
    if arguments.len() > 512 {
        return Err(limit("rgb() color is too long"));
    }
    let component = |text, alpha| {
        if alpha {
            return opacity(text);
        }
        let (value, suffix) = number_prefix(trim(text))?;
        let value = match suffix {
            "" => value / 255.0,
            "%" => value / 100.0,
            _ => return Err(invalid("RGB component must be a number or percentage")),
        };
        Ok(value.clamp(0.0, 1.0) as f32)
    };
    let mut rgba = [0.0, 0.0, 0.0, 1.0];
    let missing = || invalid("RGB color requires three components and an optional alpha");
    if arguments.contains(',') {
        let mut parts = arguments.split(',');
        for channel in &mut rgba[..3] {
            *channel = component(parts.next().ok_or_else(missing)?, false)?;
        }
        if let Some(alpha) = parts.next() {
            rgba[3] = component(alpha, true)?;
        } else if require_alpha {
            return Err(missing());
        }
        if parts.next().is_some() {
            return Err(missing());
        }
    } else {
        let (rgb, alpha) = arguments
            .split_once('/')
            .map_or((arguments, None), |(rgb, alpha)| (rgb, Some(alpha)));
        let mut parts = rgb.split_ascii_whitespace();
        for channel in &mut rgba[..3] {
            *channel = component(parts.next().ok_or_else(missing)?, false)?;
        }
        if parts.next().is_some() || (require_alpha && alpha.is_none()) {
            return Err(missing());
        }
        if let Some(alpha) = alpha {
            rgba[3] = component(alpha, true)?;
        }
    }
    Ok(rgba)
}
