use std::fmt::Write;

use crate::audit::{ContactAuditReport, ContactClassification};

use super::super::PreviewView;
use super::super::camera::{Camera, Rect};
use super::super::scene::Recenter;
use super::dimensions::{decimal, nice_distance};
use super::{BACKING, GLYPH_HEIGHT, INK, Overlay, Text, text_width};

const INSET: usize = 4;
const TICK: usize = 4;
const MAX_MARKERS: usize = 8;
const TARGET_RADIUS: i64 = 6;
const RED: [u8; 3] = [255, 32, 32];
const GREEN: [u8; 3] = [64, 225, 128];
const AMBER: [u8; 3] = [255, 177, 38];

type WitnessPixels = [[Option<[i64; 2]>; 2]; MAX_MARKERS];

pub(super) const WORKING_BYTES: usize = size_of::<WitnessPixels>() + size_of::<Text<32>>();

pub(super) fn draw_rulers(
    overlay: &mut Overlay<'_>,
    view: PreviewView,
    corner_badges: [Option<Rect>; 2],
    [horizontal, vertical]: [[f64; 2]; 2],
    meters_per_pixel: f64,
) -> [Option<Rect>; 2] {
    let panel = overlay.rect;
    if !matches!(
        view,
        PreviewView::Front
            | PreviewView::Back
            | PreviewView::Left
            | PreviewView::Right
            | PreviewView::Top
            | PreviewView::Bottom
    ) || panel.width.min(panel.height) < 48
    {
        return [None; 2];
    }
    let target = (panel.width.min(panel.height) as f64 / 4.0).clamp(16.0, 40.0);
    let Some(distance) = nice_distance(target * 2.5 * meters_per_pixel) else {
        return [None; 2];
    };
    let step = distance / meters_per_pixel;
    if !step.is_finite() || step < 1.0 {
        return [None; 2];
    }
    let (factor, unit) = if distance >= 1.0 {
        (1.0, b"M".as_slice())
    } else if distance >= 0.1 {
        (100.0, b"CM".as_slice())
    } else {
        (1000.0, b"MM".as_slice())
    };
    let left = panel.x + INSET;
    let right = panel.right() - INSET - 1;
    let scale = overlay.text_scale();
    let glyph_height = GLYPH_HEIGHT * scale;
    let inset = TICK + 5 + glyph_height;
    let bottom = panel.bottom() - inset;
    let top = corner_badges
        .into_iter()
        .flatten()
        .map(Rect::bottom)
        .max()
        .unwrap_or(panel.y)
        + INSET;
    if top >= bottom {
        return [None; 2];
    }
    let horizontal_ruler = Rect {
        y: bottom,
        height: inset,
        ..panel
    };
    overlay.fill(horizontal_ruler, BACKING, 0.82);
    overlay.line(
        [left as i64, bottom as i64],
        [right as i64, bottom as i64],
        INK,
    );
    let label_y = bottom + TICK + 2;
    let unit_x = right + 1 - text_width(unit.len()) * scale;
    overlay.text([unit_x as i64, label_y as i64], unit, scale as i64, INK);
    let mut next_label = left;
    // The tracks sit at the panel edges, while the ticks measure from the framed bounds.
    for (index, x) in ticks(horizontal, step).filter(|&(_, x)| (left..=right).contains(&x)) {
        overlay.fill(
            Rect {
                x,
                y: bottom,
                width: 1,
                height: TICK + 1,
            },
            INK,
            1.0,
        );
        let label = tick_label(index, distance * factor);
        let width = label.width() * scale;
        let start = x.saturating_sub(width / 2).max(left);
        let end = start + width + 2;
        if start >= next_label && end <= unit_x {
            overlay.text(
                [start as i64, label_y as i64],
                label.bytes(),
                scale as i64,
                INK,
            );
            next_label = end;
        }
    }
    let mut vertical_ruler = None;
    let vertical_end = bottom - 1;
    if top < vertical_end {
        let mut side_right = left + 1;
        overlay.line(
            [left as i64, top as i64],
            [left as i64, vertical_end as i64],
            INK,
        );
        for (index, y) in ticks(vertical, step).filter(|&(_, y)| (top..=vertical_end).contains(&y))
        {
            overlay.fill(
                Rect {
                    x: left,
                    y,
                    width: TICK + 1,
                    height: 1,
                },
                INK,
                1.0,
            );
            side_right = side_right.max(left + TICK + 1);
            let label = tick_label(index, distance * factor);
            let x = left + TICK + 2;
            let width = label.width() * scale;
            if top + glyph_height < bottom && x + width < panel.right() {
                let y = y
                    .saturating_sub(glyph_height / 2)
                    .clamp(top, bottom - glyph_height - 1);
                side_right = side_right.max(x + width + 1);
                overlay.fill(
                    Rect {
                        x: x - 1,
                        y: y - 1,
                        width: width + 2,
                        height: glyph_height + 2,
                    },
                    BACKING,
                    0.82,
                );
                overlay.text([x as i64, y as i64], label.bytes(), scale as i64, INK);
            }
        }
        vertical_ruler = Some(Rect {
            x: left,
            y: top - 1,
            width: side_right - left,
            height: bottom - top + 1,
        });
    }
    [Some(horizontal_ruler), vertical_ruler]
}

fn ticks([origin, end]: [f64; 2], step: f64) -> impl Iterator<Item = (usize, usize)> {
    let span = end - origin;
    // Allow the final tick when its projected coordinate rounds to the same pixel as the bound.
    let last = ((span.abs() + 0.5) / step) as usize;
    (0..=last).map(move |i| {
        (
            i,
            (origin + span.signum() * i as f64 * step).round() as usize,
        )
    })
}

fn tick_label(index: usize, step: f64) -> Text<24> {
    let mut label = Text::new();
    // Extreme magnitudes use the dimensions formatter's scientific notation.
    let _ = decimal(&mut label, index as f64 * step, false);
    label
}

pub(super) fn draw_status(
    overlay: &mut Overlay<'_>,
    title: Option<Rect>,
    report: &ContactAuditReport,
) -> Option<Rect> {
    let panel = overlay.rect;
    let scale = overlay.text_scale();
    let count = report.status_counts.intersecting;
    let mut label = Text::<32>::new();
    let (accent, backing) = if count > 0 {
        write!(label, "COLLISIONS: {count}").ok()?;
        if label.width() * scale + 2 * INSET + 6 > panel.width {
            label = Text::new();
            write!(label, "X: {count}").ok()?;
        }
        (RED, [81, 18, 24])
    } else if report.incomplete {
        label.write_str("UNKNOWN").ok()?;
        (AMBER, [67, 48, 18])
    } else {
        label.write_str("CLEAR: 0").ok()?;
        (GREEN, [14, 63, 40])
    };
    let width = label.width() * scale + 6;
    let height = GLYPH_HEIGHT * scale + 4;
    let x = panel.right().checked_sub(width + INSET)?;
    if x < panel.x + INSET {
        return None;
    }
    let y = title
        .filter(|title| title.right() + 2 > x)
        .map_or(panel.y + 6 * scale, |title| title.bottom() + 2);
    if y + height > panel.bottom() {
        return None;
    }
    let rect = Rect {
        x,
        y,
        width,
        height,
    };
    overlay.fill(rect, backing, 0.94);
    overlay.fill(Rect { width: 2, ..rect }, accent, 1.0);
    overlay.text(
        [(x + 4) as i64, (y + 2) as i64],
        label.bytes(),
        scale as i64,
        INK,
    );
    Some(rect)
}

pub(super) fn draw_witnesses(
    overlay: &mut Overlay<'_>,
    camera: &Camera,
    bounds: &Recenter,
    units: f64,
    report: &ContactAuditReport,
) {
    if !units.is_finite() || units <= 0.0 {
        return;
    }
    let mut witnesses: WitnessPixels = [[None; 2]; MAX_MARKERS];
    let intersections = report
        .pairs
        .iter()
        .filter(|pair| pair.classification == ContactClassification::Intersecting);
    for (slot, pair) in witnesses.iter_mut().zip(intersections) {
        *slot = [pair.witness_a, pair.witness_b].map(|point| {
            let point = point?.map(|value| value / units);
            let projected = camera.project(bounds.position(point));
            let rect = camera.rect;
            if projected.x >= rect.x as f64
                && projected.x < (rect.right() as f64 - 0.5)
                && projected.y >= rect.y as f64
                && projected.y < (rect.bottom() as f64 - 0.5)
            {
                Some([projected.x.round() as i64, projected.y.round() as i64])
            } else {
                None
            }
        });
        if slot[0] == slot[1] {
            slot[1] = None;
        } else if slot[0].is_none() {
            slot.swap(0, 1);
        }
    }

    // Give each retained pair a target before using the remaining slots for its second witness.
    let markers = (0..2)
        .flat_map(|side| {
            witnesses
                .iter()
                .enumerate()
                .filter_map(move |(index, points)| Some((index, points[side]?)))
        })
        .take(MAX_MARKERS);
    for (index, point) in markers.clone() {
        draw_tag(overlay, index, point);
    }
    for (_, point) in markers.clone() {
        draw_target(overlay, point);
    }
    for (_, point) in markers {
        overlay.pixel(point, RED, 1.0);
    }
}

fn draw_tag(overlay: &mut Overlay<'_>, index: usize, [x, y]: [i64; 2]) {
    let label = [b'X', b'1' + index as u8];
    let scale = overlay.text_scale() as i64;
    let width = text_width(label.len()) as i64 * scale + 4;
    let height = GLYPH_HEIGHT as i64 * scale + 4;
    let panel = overlay.rect;
    if (panel.width as i64) < width || (panel.height as i64) < height {
        return;
    }
    let dx = TARGET_RADIUS + 2;
    let right = panel.right() as i64;
    let left = if x + dx + width <= right {
        x + dx
    } else {
        x - dx - width
    };
    let left = left.clamp(panel.x as i64, right - width);
    let top = (y - TARGET_RADIUS).clamp(panel.y as i64, panel.bottom() as i64 - height);
    overlay.fill(
        Rect {
            x: left as usize,
            y: top as usize,
            width: width as usize,
            height: height as usize,
        },
        BACKING,
        0.94,
    );
    overlay.text([left + 2, top + 2], &label, scale, RED);
}

fn draw_target(overlay: &mut Overlay<'_>, [x, y]: [i64; 2]) {
    let halo = TARGET_RADIUS + 1;
    for dy in -halo..=halo {
        for dx in -halo..=halo {
            let edge = dx.abs().max(dy.abs());
            let point = [x + dx, y + dy];
            if edge == halo {
                overlay.pixel(point, BACKING, 0.94);
            } else if edge >= TARGET_RADIUS - 1 || (edge <= 3 && (dx == 0 || dy == 0)) {
                overlay.pixel(point, RED, 1.0);
            }
        }
    }
}
