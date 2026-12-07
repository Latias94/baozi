use std::fmt::Write;

use crate::occurrence::Label;

use super::super::camera::Rect;
use super::super::part_id::{LEGEND_ROWS, Legend};
use super::{BACKING, GAP, GLYPH_HEIGHT, INK, MARGIN, Overlay, Text, glyph};

const MAX_COLUMNS: usize = 26;
const SWATCH: usize = 7;
const PAD: usize = 4;
const ROW_HEIGHT: usize = GLYPH_HEIGHT + 3;

type LegendText = Text<MAX_COLUMNS>;
pub(super) const WORKING_BYTES: usize = size_of::<[LegendText; LEGEND_ROWS + 1]>();

pub(super) fn draw(
    overlay: &mut Overlay<'_>,
    parts: &Legend<'_>,
    top_guides: [Option<Rect>; 3],
    bottom_guides: [Option<Rect>; 3],
) {
    let panel = overlay.rect;
    let available = panel.height.saturating_sub(2 * MARGIN + 2 * PAD);
    let named = parts.total;
    let max_rows = ((available + ROW_HEIGHT - GLYPH_HEIGHT) / ROW_HEIGHT)
        .min(named)
        .min(LEGEND_ROWS);
    let columns = ((panel
        .width
        .saturating_sub(2 * MARGIN + 2 * PAD + GAP + SWATCH)
        + 1)
        / 6)
    .min(MAX_COLUMNS);
    if columns < 8 {
        return;
    }
    let mut names = [LegendText::new(); LEGEND_ROWS];
    for rows in (1..=max_rows).rev() {
        let show_more = rows > 1 && named > rows;
        let shown = rows - usize::from(show_more);
        let names = &mut names[..shown];
        format_names(parts, names, columns);
        let mut more = LegendText::new();
        if show_more {
            write!(more, "{} MORE", named - shown).expect("legend count fits the buffer");
            if more.len > columns {
                more = LegendText::new();
                more.write_str("...").expect("ellipsis fits the label");
            }
        }
        let name_width = names.iter().map(Text::width).max().unwrap_or(0);
        let width = (SWATCH + GAP + name_width).max(more.width()) + 2 * PAD;
        let height = 2 * PAD + (rows - 1) * ROW_HEIGHT + GLYPH_HEIGHT;
        let right = panel.right() - MARGIN;
        let left = right - width;
        let shares_columns = |rect: &Rect| left < rect.right() + GAP && right + GAP > rect.x;
        let top = top_guides
            .into_iter()
            .flatten()
            .filter(shares_columns)
            .map(|rect| rect.bottom() + GAP)
            .fold(panel.y + MARGIN, usize::max);
        let bottom = bottom_guides
            .into_iter()
            .flatten()
            .filter(shares_columns)
            .map(|rect| rect.y.saturating_sub(GAP))
            .fold(panel.bottom() - MARGIN, usize::min);
        if height <= bottom.saturating_sub(top) {
            let rect = Rect {
                x: left,
                y: top,
                width,
                height,
            };
            draw_rows(overlay, parts, rect, names, more);
            return;
        }
    }
}

fn format_names(parts: &Legend<'_>, names: &mut [LegendText], columns: usize) {
    let mut numbered = false;
    for (index, (label, _)) in parts.entries().take(names.len()).enumerate() {
        names[index] = LegendText::new();
        write_label(&mut names[index], label, columns);
        numbered |= names[..index]
            .iter()
            .any(|previous| previous.bytes() == names[index].bytes());
    }
    if numbered {
        // A visible rank keeps shortened names and glyph-equivalent names distinct.
        for (index, ((label, _), text)) in parts.entries().zip(names).enumerate() {
            *text = LegendText::new();
            write!(text, "#{} ", index + 1).expect("legend rank fits the label");
            write_label(text, label, columns);
        }
    }
}

fn draw_rows(
    overlay: &mut Overlay<'_>,
    parts: &Legend<'_>,
    rect: Rect,
    names: &[LegendText],
    more: LegendText,
) {
    overlay.fill(rect, BACKING, 0.87);
    let left = rect.x + PAD;
    for (index, ((_, color), name)) in parts.entries().zip(names).enumerate() {
        let y = rect.y + PAD + index * ROW_HEIGHT;
        overlay.fill(
            Rect {
                x: left,
                y,
                width: SWATCH,
                height: SWATCH,
            },
            color,
            1.0,
        );
        overlay.text(
            [(left + SWATCH + GAP) as i64, y as i64],
            name.bytes(),
            1,
            INK,
        );
    }
    if more.len != 0 {
        overlay.text(
            [
                left as i64,
                (rect.y + PAD + names.len() * ROW_HEIGHT) as i64,
            ],
            more.bytes(),
            1,
            INK,
        );
    }
}

fn write_label(text: &mut LegendText, label: Label<'_>, columns: usize) {
    let mut suffix = [0; 21];
    let suffix = label.suffix(&mut suffix);
    let suffix = if suffix.len() < columns - text.len {
        suffix
    } else {
        ""
    };
    let path_end = columns - suffix.len();
    let columns = path_end - text.len;
    let (path, abbreviated) = abbreviated_path(label.path, columns);
    if abbreviated {
        text.write_str(".../").expect("ellipsis fits the label");
    }
    let prefix = text.len;
    let mut characters = path.chars();
    for character in characters.by_ref().take(path_end - prefix) {
        let byte = if character.is_ascii() {
            let byte = (character as u8).to_ascii_uppercase();
            if glyph(byte).is_some() { byte } else { b'?' }
        } else {
            b'?'
        };
        text.buffer[text.len] = byte;
        text.len += 1;
    }
    if characters.next().is_some() {
        let dots = (path_end - prefix).min(3);
        text.buffer[path_end - dots..path_end].fill(b'.');
    }
    text.write_str(suffix).expect("ordinal fits the label");
}

fn abbreviated_path(path: &str, columns: usize) -> (&str, bool) {
    const PREFIX: usize = ".../".len();
    let Some((_, leaf)) = path.rsplit_once('/') else {
        return (path, false);
    };
    if path.chars().nth(columns).is_none() || leaf.chars().nth(columns).is_some() {
        return (path, false);
    }
    // Grow toward the root while whole trailing segments still fit.
    let suffix = columns.checked_sub(PREFIX).and_then(|remaining| {
        path.rmatch_indices('/')
            .map(|(index, _)| &path[index + 1..])
            .take_while(|suffix| suffix.chars().nth(remaining).is_none())
            .last()
    });
    suffix.map_or((leaf, false), |suffix| (suffix, true))
}

#[cfg(test)]
#[path = "../../../tests/m9_preview/legend_unit.rs"]
mod tests;
