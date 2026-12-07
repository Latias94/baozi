use std::fmt::{self, Write};

use super::super::camera::{Basis, Rect};
use super::super::{CoverageReport, PreviewConfig};
use super::{BACKING, GAP, GLYPH_HEIGHT, INK, MARGIN, Overlay, Text};

const PAD: usize = 4;
const TICK: usize = 5;
const HEIGHT: usize = 2 * PAD + 2 * GLYPH_HEIGHT + TICK + 2 * GAP;

type Readout = Text<64>;
type ScaleLabel = Text<24>;

pub(super) const WORKING_BYTES: usize = size_of::<Readout>() + size_of::<ScaleLabel>();

#[derive(Clone, Copy)]
pub(in crate::preview) struct Dimensions([f64; 3]);

impl Dimensions {
    pub(in crate::preview) fn new(
        config: &PreviewConfig,
        coverage: &CoverageReport,
        basis: &Basis,
        units: f64,
    ) -> Option<Self> {
        if !config.show_dimensions || !units.is_finite() || units <= 0.0 {
            return None;
        }
        let (min, max) = (coverage.framed_bounds_min?, coverage.framed_bounds_max?);
        let extents_m: [f64; 3] = std::array::from_fn(|axis| {
            let span = max[axis] - min[axis];
            if span.is_finite() {
                span * units
            } else {
                max[axis] * units - min[axis] * units
            }
        });
        // The scene basis consists of signed coordinate axes. A reversed axis retains its span.
        let dimensions = [basis.right, basis.up, basis.front].map(|axis| {
            let index = axis
                .to_array()
                .iter()
                .position(|value| *value != 0.0)
                .expect("the scene basis uses coordinate axes");
            extents_m[index]
        });
        dimensions
            .iter()
            .all(|value| value.is_finite())
            .then_some(Self(dimensions))
    }

    pub(super) fn draw(
        self,
        overlay: &mut Overlay<'_>,
        title: Option<Rect>,
        triad: Option<Rect>,
        meters_per_pixel: f64,
    ) -> Option<Rect> {
        let panel = overlay.rect;
        if panel.height < HEIGHT + 2 * MARGIN || panel.width < 2 * MARGIN || meters_per_pixel <= 0.0
        {
            return None;
        }
        let left_limit = triad.map_or(panel.x + MARGIN, |triad| triad.right() + GAP);
        let right = panel.right() - MARGIN;
        let available = right.checked_sub(left_limit)?;
        let bar_limit = available.checked_sub(2 * PAD + 1)?.min(88);
        let distance = nice_distance(bar_limit as f64 * meters_per_pixel)?;
        let ruler_px = (distance / meters_per_pixel).round() as usize;
        if ruler_px < TICK || ruler_px > bar_limit {
            return None;
        }
        let (readout, label) = (self.readout().ok()?, scale_label(distance).ok()?);
        let content_width = readout.width().max(label.width()).max(ruler_px + 1);
        let width = content_width + 2 * PAD;
        if width > available {
            return None;
        }
        let rect = Rect {
            x: right - width,
            y: panel.bottom() - MARGIN - HEIGHT,
            width,
            height: HEIGHT,
        };
        if title.is_some_and(|title| rect.x < title.right() + GAP && rect.y < title.bottom() + GAP)
        {
            return None;
        }
        overlay.fill(rect, BACKING, 0.87);
        let text_top = (rect.y + PAD) as i64;
        let align = |width| (rect.x + PAD + (content_width - width) / 2) as i64;
        overlay.text([align(readout.width()), text_top], readout.bytes(), 1, INK);
        let start = align(ruler_px + 1);
        let end = start + ruler_px as i64;
        let ruler_top = text_top + (GLYPH_HEIGHT + GAP) as i64;
        let baseline = ruler_top + (TICK / 2) as i64;
        overlay.line([start, baseline], [end, baseline], INK);
        for x in [start, end] {
            overlay.line([x, ruler_top], [x, ruler_top + TICK as i64 - 1], INK);
        }
        overlay.text(
            [align(label.width()), ruler_top + (TICK + GAP) as i64],
            label.bytes(),
            1,
            INK,
        );
        Some(rect)
    }

    fn readout(self) -> Result<Readout, fmt::Error> {
        let millimeters = self.0.into_iter().fold(0.0_f64, f64::max) < 1.0;
        let (factor, unit) = if millimeters {
            (1000.0, " MM")
        } else {
            (1.0, " M")
        };
        let [width, height, depth] = self.0.map(|value| value * factor);
        let mut text = Readout::new();
        decimal(&mut text, width, false)?;
        text.write_char('X')?;
        decimal(&mut text, height, false)?;
        text.write_char('X')?;
        decimal(&mut text, depth, false)?;
        text.write_str(unit)?;
        Ok(text)
    }
}

fn nice_distance(limit: f64) -> Option<f64> {
    if !limit.is_finite() || limit <= 0.0 {
        return None;
    }
    let decade = 10_f64.powf(limit.log10().floor());
    [5.0, 2.0, 1.0, 0.5]
        .into_iter()
        .map(|step| step * decade)
        .find(|distance| *distance > 0.0 && *distance <= limit)
}

fn scale_label(distance: f64) -> Result<ScaleLabel, fmt::Error> {
    let mut text = ScaleLabel::new();
    if distance >= 0.1 {
        decimal(&mut text, distance, true)?;
        text.write_char('M')?;
    } else {
        decimal(&mut text, distance * 1000.0, false)?;
        text.write_str("MM")?;
    }
    Ok(text)
}

fn decimal<const N: usize>(text: &mut Text<N>, value: f64, keep_fraction: bool) -> fmt::Result {
    if value != 0.0 && !(0.001..1e7).contains(&value) {
        return write!(text, "{value:.2E}");
    }
    let start = text.len;
    write!(text, "{value:.3}")?;
    while text.buffer[text.len - 1] == b'0' {
        text.len -= 1;
    }
    if text.buffer[text.len - 1] == b'.' {
        if keep_fraction {
            text.len += 1;
        } else {
            text.len -= 1;
        }
    }
    debug_assert!(text.len > start);
    Ok(())
}
