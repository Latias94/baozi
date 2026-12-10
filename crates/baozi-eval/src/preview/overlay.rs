use std::borrow::Cow;
use std::fmt::{self, Write};

use super::camera::{Camera, Rect, meters_per_pixel};
use super::part_id::Legend;
use super::raster::Frame;
use super::scene::Recenter;
use super::{
    AXIS_COLORS, PanelReport, PreviewConfig, PreviewError, PreviewLayout, PreviewMode, PreviewView,
};
use crate::EvalError;
use crate::audit::ContactAuditReport;

mod dimensions;
mod legend;
mod vlm_hud;

pub(super) use dimensions::Dimensions;

const INK: [u8; 3] = [231, 238, 248];
const BACKING: [u8; 3] = [12, 16, 24];
const MARGIN: usize = 6;
const GAP: usize = 4;
const GLYPH_HEIGHT: usize = 7;
const ORBIT_LABEL_BYTES: usize = "ORBIT(-179.999,-89.999)".len();

pub(super) fn panel_label_bytes(layout: PreviewLayout) -> usize {
    if matches!(layout, PreviewLayout::Single(PreviewView::Orbit { .. })) {
        ORBIT_LABEL_BYTES
    } else {
        0
    }
}

pub(super) fn panel_label(view: PreviewView) -> Result<Cow<'static, str>, PreviewError> {
    let PreviewView::Orbit {
        azimuth_millideg,
        elevation_millideg,
    } = view
    else {
        return Ok(Cow::Borrowed(view.label()));
    };
    let mut label = String::new();
    label
        .try_reserve_exact(ORBIT_LABEL_BYTES)
        .map_err(EvalError::from)?;
    let azimuth = f64::from(azimuth_millideg) / 1000.0;
    let elevation = f64::from(elevation_millideg) / 1000.0;
    write!(label, "ORBIT({azimuth},{elevation})").expect("writing to String succeeds");
    Ok(Cow::Owned(label))
}

// Five pixels per row, most significant bit at the left.
fn glyph(byte: u8) -> Option<[u8; GLYPH_HEIGHT]> {
    Some(match byte.to_ascii_uppercase() {
        b'A' => [14, 17, 17, 31, 17, 17, 17],
        b'B' => [30, 17, 17, 30, 17, 17, 30],
        b'C' => [14, 17, 16, 16, 16, 17, 14],
        b'D' => [30, 17, 17, 17, 17, 17, 30],
        b'E' => [31, 16, 16, 30, 16, 16, 31],
        b'F' => [31, 16, 16, 30, 16, 16, 16],
        b'G' => [14, 17, 16, 23, 17, 17, 14],
        b'H' => [17, 17, 17, 31, 17, 17, 17],
        b'I' => [14, 4, 4, 4, 4, 4, 14],
        b'J' => [7, 2, 2, 2, 18, 18, 12],
        b'K' => [17, 18, 20, 24, 20, 18, 17],
        b'L' => [16, 16, 16, 16, 16, 16, 31],
        b'M' => [17, 27, 21, 21, 17, 17, 17],
        b'N' => [17, 25, 21, 19, 17, 17, 17],
        b'O' => [14, 17, 17, 17, 17, 17, 14],
        b'P' => [30, 17, 17, 30, 16, 16, 16],
        b'Q' => [14, 17, 17, 17, 21, 18, 13],
        b'R' => [30, 17, 17, 30, 20, 18, 17],
        b'S' => [15, 16, 16, 14, 1, 1, 30],
        b'T' => [31, 4, 4, 4, 4, 4, 4],
        b'U' => [17, 17, 17, 17, 17, 17, 14],
        b'V' => [17, 17, 17, 17, 17, 10, 4],
        b'W' => [17, 17, 17, 21, 21, 27, 17],
        b'X' => [17, 17, 10, 4, 10, 17, 17],
        b'Y' => [17, 17, 10, 4, 4, 4, 4],
        b'Z' => [31, 1, 2, 4, 8, 16, 31],
        b'0' => [14, 17, 19, 21, 25, 17, 14],
        b'1' => [4, 12, 4, 4, 4, 4, 14],
        b'2' => [14, 17, 1, 2, 4, 8, 31],
        b'3' => [30, 1, 1, 14, 1, 1, 30],
        b'4' => [2, 6, 10, 18, 31, 2, 2],
        b'5' => [31, 16, 16, 30, 1, 1, 30],
        b'6' => [14, 16, 16, 30, 17, 17, 14],
        b'7' => [31, 1, 2, 4, 8, 8, 8],
        b'8' => [14, 17, 17, 14, 17, 17, 14],
        b'9' => [14, 17, 17, 15, 1, 1, 14],
        b'.' => [0, 0, 0, 0, 0, 0, 4],
        b',' => [0, 0, 0, 0, 0, 4, 8],
        b'(' => [2, 4, 8, 8, 8, 4, 2],
        b')' => [8, 4, 2, 2, 2, 4, 8],
        b'-' => [0, 0, 0, 14, 0, 0, 0],
        b'_' => [0, 0, 0, 0, 0, 0, 31],
        b':' => [0, 0, 4, 0, 4, 0, 0],
        b'/' => [1, 1, 2, 4, 8, 16, 16],
        b'#' => [10, 10, 31, 10, 31, 10, 10],
        b'?' => [14, 17, 1, 2, 4, 0, 4],
        b' ' => [0; GLYPH_HEIGHT],
        _ => return None,
    })
}

pub(super) fn working_bytes(config: &PreviewConfig) -> usize {
    if config.mode == PreviewMode::Depth {
        return 0;
    }
    let dimensions = if config.displays_dimensions() {
        dimensions::WORKING_BYTES
    } else {
        0
    };
    let legend = if config.show_overlay && config.mode == PreviewMode::PartId {
        legend::WORKING_BYTES
    } else {
        0
    };
    let vlm_hud = if config.show_vlm_hud {
        vlm_hud::WORKING_BYTES
    } else {
        0
    };
    dimensions.max(legend).max(vlm_hud)
}

pub(super) struct Guides<'a> {
    pub(super) config: &'a PreviewConfig,
    pub(super) dimensions: Option<Dimensions>,
    pub(super) legend: Option<&'a Legend<'a>>,
    pub(super) bounds: &'a Recenter,
    pub(super) units: f64,
    pub(super) contacts: Option<&'a ContactAuditReport>,
}

impl Guides<'_> {
    pub(super) fn draw(&self, frame: &mut Frame, panel: &PanelReport, camera: &Camera) {
        let mut overlay = Overlay {
            frame,
            rect: camera.viewport(),
        };
        let title = if self.config.show_overlay {
            overlay.label(&panel.label)
        } else {
            None
        };
        let contacts = self.contacts.filter(|_| self.config.show_vlm_hud);
        let badge = contacts.and_then(|report| vlm_hud::draw_status(&mut overlay, title, report));
        let meters_per_pixel = meters_per_pixel(camera, self.bounds, self.units);
        let rulers = if self.config.show_vlm_hud && self.dimensions.is_some() {
            vlm_hud::draw_rulers(
                &mut overlay,
                panel.view,
                [title, badge],
                camera.ruler_ranges(),
                meters_per_pixel,
            )
        } else {
            [None; 2]
        };
        let triad = if self.config.show_overlay && rulers[0].is_none() {
            overlay.triad(camera)
        } else {
            None
        };
        let [header, footer, scale_bar] = self.dimensions.map_or([None; 3], |dimensions| {
            if self.config.show_vlm_hud {
                draw_hud_dimensions(
                    &mut overlay,
                    dimensions,
                    [title, badge],
                    rulers,
                    triad,
                    meters_per_pixel,
                )
            } else {
                [
                    None,
                    dimensions.draw(&mut overlay, title, triad, meters_per_pixel),
                    None,
                ]
            }
        });
        if let Some(legend) = self.legend {
            legend::draw(
                &mut overlay,
                legend,
                [title, badge, header],
                [triad, footer, scale_bar, rulers[0]],
            );
        }
        if let Some(report) = contacts {
            vlm_hud::draw_witnesses(&mut overlay, camera, self.bounds, self.units, report);
        }
    }
}

fn draw_hud_dimensions(
    overlay: &mut Overlay<'_>,
    dimensions: Dimensions,
    [title, badge]: [Option<Rect>; 2],
    [horizontal_ruler, vertical_ruler]: [Option<Rect>; 2],
    triad: Option<Rect>,
    meters_per_pixel: f64,
) -> [Option<Rect>; 3] {
    let left = triad.map_or(overlay.rect.x() + GAP, |rect| rect.right() + GAP);
    let bottom = horizontal_ruler.map_or(overlay.rect.bottom(), |rect| rect.y());
    let guides = [title, badge, vertical_ruler, triad];
    let scale = Dimensions::draw_hud_scale(overlay, &guides, left, bottom, meters_per_pixel);
    let footer = dimensions.draw_hud_footer(
        overlay,
        &guides,
        left,
        scale.map_or(bottom, |rect| rect.y()),
    );
    let header = if footer.is_none() {
        dimensions.draw_hud_header(
            overlay,
            &[title, badge, vertical_ruler, horizontal_ruler, triad, scale],
        )
    } else {
        None
    };
    [header, footer, scale]
}

struct Overlay<'a> {
    frame: &'a mut Frame,
    rect: Rect,
}

impl Overlay<'_> {
    fn text_scale(&self) -> usize {
        1 + usize::from(self.rect.width().min(self.rect.height()) >= 380)
    }

    fn label(&mut self, text: &str) -> Option<Rect> {
        let scale = self.text_scale() as i64;
        let margin = 6 * scale;
        let width = (text_width(text.len()) as i64 + 10) * scale;
        let height = 15 * scale;
        if (width + margin) as usize > self.rect.width()
            || (height + margin) as usize > self.rect.height()
        {
            return None;
        }
        let left = self.rect.x() as i64 + margin;
        let top = self.rect.y() as i64 + margin;
        for y in 0..height {
            let inset = if y < scale || y >= height - scale {
                3 * scale
            } else if y < 3 * scale || y >= height - 3 * scale {
                scale
            } else {
                0
            };
            for x in inset..width - inset {
                self.pixel([left + x, top + y], BACKING, 0.87);
            }
        }
        self.text(
            [left + 5 * scale, top + 4 * scale],
            text.as_bytes(),
            scale,
            INK,
        );
        Some(Rect::new(
            left as usize,
            top as usize,
            width as usize,
            height as usize,
        ))
    }

    fn triad(&mut self, camera: &Camera) -> Option<Rect> {
        if self.rect.width() < 62 || self.rect.height() < 69 {
            return None;
        }
        let large = self.rect.width().min(self.rect.height()) >= 380;
        let size = if large { 24.0 } else { 15.0 };
        let radius = if large { 37 } else { 27 };
        let center = [
            self.rect.x() as i64 + radius + 6,
            self.rect.bottom() as i64 - radius - 6,
        ];
        for y in -radius..=radius {
            for x in -radius..=radius {
                let distance = ((x * x + y * y) as f64).sqrt();
                let alpha = (radius as f64 - distance).clamp(0.0, 1.0) as f32;
                if alpha > 0.0 {
                    self.pixel([center[0] + x, center[1] + y], BACKING, 0.72 * alpha);
                }
            }
        }
        let right = camera.right().to_array();
        let up = camera.up().to_array();
        let toward = camera.toward().to_array();
        let mut axes = [0, 1, 2];
        axes.sort_by(|&a, &b| toward[a].total_cmp(&toward[b]));
        for axis in axes {
            let [x, y] = [f64::from(right[axis]), -f64::from(up[axis])];
            let color = AXIS_COLORS[axis];
            self.axis(center, size, [x, y], toward[axis], b'X' + axis as u8, color);
        }
        Some(Rect::new(
            (center[0] - radius + 1) as usize,
            (center[1] - radius + 1) as usize,
            (2 * radius - 1) as usize,
            (2 * radius - 1) as usize,
        ))
    }

    fn axis(
        &mut self,
        center: [i64; 2],
        size: f64,
        [x, y]: [f64; 2],
        depth: f32,
        letter: u8,
        color: [u8; 3],
    ) {
        let endpoint = [
            center[0] + (size * x).round() as i64,
            center[1] + (size * y).round() as i64,
        ];
        let length = x.hypot(y);
        let label = if length > 0.0 {
            let [dx, dy] = [x / length, y / length];
            self.line(center, endpoint, color);
            for side in [-1.0, 1.0] {
                let tail = [
                    endpoint[0] + (-4.0 * dx + side * 2.5 * dy).round() as i64,
                    endpoint[1] + (-4.0 * dy - side * 2.5 * dx).round() as i64,
                ];
                self.line(tail, endpoint, color);
            }
            [
                endpoint[0] + (7.0 * dx).round() as i64 - 2,
                endpoint[1] + (7.0 * dy).round() as i64 - 3,
            ]
        } else {
            for delta in [-1, 1] {
                self.pixel([center[0] + delta, center[1]], color, 1.0);
                self.pixel([center[0], center[1] + delta], color, 1.0);
            }
            if depth > 0.0 {
                self.pixel(center, color, 1.0);
            }
            [center[0] + 5, center[1] + 4]
        };
        self.text(label, &[letter], 1, color);
    }

    fn text(&mut self, [left, top]: [i64; 2], text: &[u8], scale: i64, color: [u8; 3]) {
        for (index, &letter) in text.iter().enumerate() {
            let Some(rows) = glyph(letter) else { continue };
            for (y, bits) in rows.into_iter().enumerate() {
                for x in 0..5 {
                    if bits & (1 << (4 - x)) != 0 {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                self.pixel(
                                    [
                                        left + (index as i64 * 6 + x) * scale + dx,
                                        top + y as i64 * scale + dy,
                                    ],
                                    color,
                                    1.0,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn fill(&mut self, rect: Rect, color: [u8; 3], opacity: f32) {
        for y in rect.y()..rect.bottom() {
            for x in rect.x()..rect.right() {
                self.pixel([x as i64, y as i64], color, opacity);
            }
        }
    }

    fn line(&mut self, [mut x, mut y]: [i64; 2], [end_x, end_y]: [i64; 2], color: [u8; 3]) {
        let dx = (end_x - x).abs();
        let dy = -(end_y - y).abs();
        let sx = (end_x - x).signum();
        let sy = (end_y - y).signum();
        let mut error = dx + dy;
        loop {
            self.pixel([x, y], color, 0.94);
            if (x, y) == (end_x, end_y) {
                break;
            }
            let step = 2 * error;
            if step >= dy {
                error += dy;
                x += sx;
            }
            if step <= dx {
                error += dx;
                y += sy;
            }
        }
    }

    fn pixel(&mut self, [x, y]: [i64; 2], color: [u8; 3], alpha: f32) {
        if x >= self.rect.x() as i64
            && x < self.rect.right() as i64
            && y >= self.rect.y() as i64
            && y < self.rect.bottom() as i64
        {
            self.frame.blend(x as usize, y as usize, color, alpha);
        }
    }
}

fn text_width(characters: usize) -> usize {
    (characters * 6).saturating_sub(1)
}

#[derive(Clone, Copy)]
struct Text<const N: usize> {
    buffer: [u8; N],
    len: usize,
}

impl<const N: usize> Text<N> {
    const fn new() -> Self {
        Self {
            buffer: [0; N],
            len: 0,
        }
    }

    fn bytes(&self) -> &[u8] {
        &self.buffer[..self.len]
    }

    fn width(&self) -> usize {
        text_width(self.len)
    }
}

impl<const N: usize> fmt::Write for Text<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        let target = self.buffer.get_mut(self.len..end).ok_or(fmt::Error)?;
        target.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/m9_preview/overlay_unit.rs"]
mod tests;
