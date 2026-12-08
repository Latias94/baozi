use std::fmt::{self, Write};

use super::super::camera::{Basis, Rect};
use super::super::{CoverageReport, PreviewConfig};
use super::{BACKING, GAP, GLYPH_HEIGHT, INK, MARGIN, Overlay, Text, text_width};

const PAD: usize = 4;
const TICK: usize = 5;
const HEIGHT: usize = 2 * PAD + 2 * GLYPH_HEIGHT + TICK + 2 * GAP;
const HUD_MARGIN: usize = 4;
const GEOMETRY_CLEARANCE: usize = 4;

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
        if !config.displays_dimensions() || !units.is_finite() || units <= 0.0 {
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
        let dimensions = if config.show_vlm_hud {
            extents_m
        } else {
            // The ordinary dimension guide uses width, height, and depth in the scene basis.
            [basis.right, basis.up, basis.front].map(|axis| {
                let index = axis
                    .to_array()
                    .iter()
                    .position(|value| *value != 0.0)
                    .expect("the scene basis uses coordinate axes");
                extents_m[index]
            })
        };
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

    pub(super) fn draw_hud_scale(
        overlay: &mut Overlay<'_>,
        guides: &[Option<Rect>],
        left: usize,
        bottom: usize,
        meters_per_pixel: f64,
    ) -> Option<Rect> {
        let panel = overlay.rect;
        let scale = overlay.text_scale();
        let pad = 2 * scale;
        let glyph_height = GLYPH_HEIGHT * scale;
        let right = panel.right().checked_sub(HUD_MARGIN)?;
        let available = right.checked_sub(left + 2 * pad)?;
        let bar_limit = (available / 3).min(72);
        let distance = nice_distance(bar_limit as f64 * meters_per_pixel)?;
        let bar = (distance / meters_per_pixel).round() as usize;
        if bar < 3 || bar > bar_limit {
            return None;
        }
        let label = scale_label(distance).ok()?;
        let scale_width = bar + 1 + GAP + label.width() * scale;
        let rect = footer_rect(
            overlay,
            guides,
            left,
            bottom,
            [scale_width + 2 * pad, glyph_height + 2 * pad],
        )?;
        overlay.fill(rect, BACKING, 0.87);
        let top = (rect.y + pad) as i64;
        let start = (rect.x + pad) as i64;
        let end = start + bar as i64;
        let baseline = top + (glyph_height / 2) as i64;
        overlay.line([start, baseline], [end, baseline], INK);
        for x in [start, end] {
            overlay.line([x, baseline - 2], [x, baseline + 2], INK);
        }
        overlay.text(
            [end + 1 + GAP as i64, top],
            label.bytes(),
            scale as i64,
            INK,
        );
        Some(rect)
    }

    pub(super) fn draw_hud_footer(
        self,
        overlay: &mut Overlay<'_>,
        guides: &[Option<Rect>],
        left: usize,
        bottom: usize,
    ) -> Option<Rect> {
        let scale = overlay.text_scale();
        let pad = 2 * scale;
        let right = overlay.rect.right().checked_sub(HUD_MARGIN)?;
        let available = right.checked_sub(left + 2 * pad)?;
        let readout = self.readout().ok()?;
        let bytes = readout.bytes();
        let split = if readout.width() * scale > available {
            bytes.iter().rposition(|&byte| byte == b'X')?
        } else {
            bytes.len()
        };
        let lines = [&bytes[..split], &bytes[split..]];
        let content_width = lines.map(|line| text_width(line.len())).into_iter().max()? * scale;
        let rows = 1 + usize::from(split < bytes.len());
        let line_height = (GLYPH_HEIGHT + 1) * scale;
        let width = content_width + 2 * pad;
        let height = (rows - 1) * line_height + GLYPH_HEIGHT * scale + 2 * pad;
        let rect = footer_rect(overlay, guides, left, bottom, [width, height])?;
        overlay.fill(rect, BACKING, 0.87);
        for (row, line) in lines.into_iter().take(rows).enumerate() {
            let x = rect.x + pad + (content_width - text_width(line.len()) * scale) / 2;
            let y = rect.y + pad + row * line_height;
            overlay.text([x as i64, y as i64], line, scale as i64, INK);
        }
        Some(rect)
    }

    pub(super) fn draw_hud_header(
        self,
        overlay: &mut Overlay<'_>,
        guides: &[Option<Rect>],
    ) -> Option<Rect> {
        let readout = self.readout().ok()?;
        let panel = overlay.rect;
        let single_line = [readout.bytes()];
        let mut axes = readout.bytes().split_inclusive(|&byte| byte == b'X');
        let stacked: [_; 3] = std::array::from_fn(|_| axes.next().unwrap_or_default());
        for lines in [&single_line[..], &stacked[..]] {
            let raw_width = lines.iter().map(|line| text_width(line.len())).max()?;
            for scale in (1..=overlay.text_scale()).rev() {
                let pad = 2 * scale;
                let width = raw_width * scale + 2 * pad;
                let line_height = (GLYPH_HEIGHT + 1) * scale;
                let height = (lines.len() - 1) * line_height + GLYPH_HEIGHT * scale + 2 * pad;
                if width + 2 * HUD_MARGIN > panel.width {
                    continue;
                }
                for y in [panel.y + 6 * scale, panel.y + 1] {
                    if y + height > panel.bottom() {
                        continue;
                    }
                    if let Some(rect) = header_rect(overlay, y, width, height, guides) {
                        overlay.fill(rect, BACKING, 0.87);
                        for (row, line) in lines.iter().enumerate() {
                            let y = rect.y + pad + row * line_height;
                            overlay.text(
                                [(rect.x + pad) as i64, y as i64],
                                line,
                                scale as i64,
                                INK,
                            );
                        }
                        return Some(rect);
                    }
                }
            }
        }
        None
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

fn footer_rect(
    overlay: &Overlay<'_>,
    guides: &[Option<Rect>],
    left: usize,
    bottom: usize,
    [width, height]: [usize; 2],
) -> Option<Rect> {
    let panel = overlay.rect;
    let rect = Rect {
        x: panel.right().checked_sub(HUD_MARGIN + width)?,
        y: bottom.checked_sub(GAP + height)?,
        width,
        height,
    };
    (rect.x >= left && rect.y >= panel.y + HUD_MARGIN && hud_background(overlay, rect, guides))
        .then_some(rect)
}

fn header_rect(
    overlay: &Overlay<'_>,
    y: usize,
    width: usize,
    height: usize,
    guides: &[Option<Rect>],
) -> Option<Rect> {
    let panel = overlay.rect;
    let left = panel.x + HUD_MARGIN;
    let right = panel.right() - HUD_MARGIN;
    let center = panel.x + (panel.width - width) / 2;
    let mut start = left;
    let mut closest = None;
    // Find a continuous strip of background wide enough for the readout.
    for x in left..right {
        let column = Rect {
            x,
            y,
            width: 1,
            height,
        };
        if !hud_background(overlay, column, guides) {
            start = x + 1;
        } else if x + 1 - start >= width {
            let pos = x + 1 - width;
            if closest
                .is_none_or(|previous: usize| pos.abs_diff(center) < previous.abs_diff(center))
            {
                closest = Some(pos);
            }
        }
    }
    closest.map(|x| Rect {
        x,
        y,
        width,
        height,
    })
}

fn hud_background(overlay: &Overlay<'_>, rect: Rect, guides: &[Option<Rect>]) -> bool {
    if guides.iter().flatten().any(|guide| {
        rect.x < guide.right() + 2
            && rect.right() + 2 > guide.x
            && rect.y < guide.bottom() + 2
            && rect.bottom() + 2 > guide.y
    }) {
        return false;
    }
    let panel = overlay.rect;
    let left = rect.x.saturating_sub(GEOMETRY_CLEARANCE).max(panel.x);
    let top = rect.y.saturating_sub(GEOMETRY_CLEARANCE).max(panel.y);
    let right = (rect.right() + GEOMETRY_CLEARANCE).min(panel.right());
    let bottom = (rect.bottom() + GEOMETRY_CLEARANCE).min(panel.bottom());
    !(top..bottom).any(|y| (left..right).any(|x| overlay.frame.visible_depth_at(x, y).is_finite()))
}

pub(super) fn nice_distance(limit: f64) -> Option<f64> {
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

pub(super) fn decimal<const N: usize>(
    text: &mut Text<N>,
    value: f64,
    keep_fraction: bool,
) -> fmt::Result {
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

#[cfg(test)]
mod tests {
    use baozi_core::SceneSpace;

    use super::*;

    #[test]
    fn vlm_readout_is_in_scene_xyz_order_for_y_up_and_z_up() {
        let coverage = CoverageReport {
            framed_bounds_min: Some([-10.0, 15.0, 30.0]),
            framed_bounds_max: Some([470.0, 215.0, 170.0]),
            ..CoverageReport::default()
        };
        let hud = PreviewConfig::default().with_show_vlm_hud(true);
        for space in [SceneSpace::GLTF, SceneSpace::BLENDER] {
            let basis = Basis::new(space).unwrap();
            let dimensions = Dimensions::new(&hud, &coverage, &basis, 0.001).unwrap();
            assert_eq!(dimensions.readout().unwrap().bytes(), b"480X200X140 MM");
        }
    }
}
