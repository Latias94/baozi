use std::fmt::Write;

use crate::occurrence::Label;

use super::super::camera::Rect;
use super::super::part_id::PartIds;
use super::{BACKING, GAP, GLYPH_HEIGHT, INK, MARGIN, Overlay, Text, glyph};

const MAX_ROWS: usize = 10;
const MAX_COLUMNS: usize = 26;
const SWATCH: usize = 7;
const PAD: usize = 4;
const ROW_HEIGHT: usize = GLYPH_HEIGHT + 3;

type LegendText = Text<MAX_COLUMNS>;
pub(super) const WORKING_BYTES: usize = size_of::<[LegendText; MAX_ROWS + 1]>();

pub(super) fn draw(
    overlay: &mut Overlay<'_>,
    parts: &PartIds<'_>,
    title: Option<Rect>,
    triad: Option<Rect>,
    hud: Option<Rect>,
) {
    let panel = overlay.rect;
    let top = title.map_or(panel.y + MARGIN, |title| title.bottom() + GAP);
    let bottom = triad
        .into_iter()
        .chain(hud)
        .map(|rect| rect.y.saturating_sub(GAP))
        .fold(panel.bottom().saturating_sub(MARGIN), usize::min);
    let rows = (bottom.saturating_sub(top + 2 * PAD) + ROW_HEIGHT - GLYPH_HEIGHT) / ROW_HEIGHT;
    let named = parts.legend().len();
    let rows = rows.min(named).min(MAX_ROWS);
    let columns = ((panel
        .width
        .saturating_sub(2 * MARGIN + 2 * PAD + GAP + SWATCH)
        + 1)
        / 6)
    .min(MAX_COLUMNS);
    if rows == 0 || columns < 8 {
        return;
    }
    let show_more = rows > 1 && named > rows;
    let shown = rows - usize::from(show_more);
    let mut names = [LegendText::new(); MAX_ROWS];
    let mut numbered = false;
    for (index, (label, _)) in parts.legend().take(shown).enumerate() {
        write_label(&mut names[index], label, columns);
        numbered |= names[..index]
            .iter()
            .any(|previous| previous.bytes() == names[index].bytes());
    }
    if numbered {
        // A visible rank keeps shortened names and glyph-equivalent names distinct.
        for (index, (label, _)) in parts.legend().take(shown).enumerate() {
            let text = &mut names[index];
            *text = LegendText::new();
            write!(text, "#{} ", index + 1).expect("legend rank fits the label");
            write_label(text, label, columns);
        }
    }
    let mut more = LegendText::new();
    if show_more {
        write!(more, "{} MORE", named - shown).expect("legend count fits the buffer");
        if more.len > columns {
            more = LegendText::new();
            more.write_str("...").expect("ellipsis fits the label");
        }
    }
    let name_width = names[..shown].iter().map(Text::width).max().unwrap_or(0);
    let width = (SWATCH + GAP + name_width).max(more.width()) + 2 * PAD;
    let rect = Rect {
        x: panel.right() - MARGIN - width,
        y: top,
        width,
        height: 2 * PAD + (rows - 1) * ROW_HEIGHT + GLYPH_HEIGHT,
    };
    overlay.fill(rect, BACKING, 0.87);
    let left = rect.x + PAD;
    for (index, ((_, color), name)) in parts.legend().zip(&names[..shown]).enumerate() {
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
    if show_more {
        overlay.text(
            [left as i64, (rect.y + PAD + shown * ROW_HEIGHT) as i64],
            more.bytes(),
            1,
            INK,
        );
    }
}

fn write_label(text: &mut LegendText, label: Label<'_>, columns: usize) {
    let mut suffix = [0; 21];
    let suffix = label.suffix(&mut suffix);
    let prefix = text.len;
    let suffix = if suffix.len() < columns - prefix {
        suffix
    } else {
        ""
    };
    let path_end = columns - suffix.len();
    let mut characters = label.path.chars();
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

#[cfg(test)]
#[path = "../../../tests/m9_preview/legend_unit.rs"]
mod tests;
