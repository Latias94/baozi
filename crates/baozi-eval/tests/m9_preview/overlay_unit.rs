use baozi_core::SceneSpace;

use super::super::camera::{Basis, Viewports};
use super::super::{CoverageReport, PreviewLayout, PreviewView};
use super::{
    ContactAuditReport, Dimensions, Frame, GAP, INK, Overlay, PreviewConfig, draw_hud_dimensions,
    glyph, vlm_hud,
};

#[test]
fn glyph_lookup_supports_ascii_labels_without_unchecked_indices() {
    for byte in b'A'..=b'Z' {
        assert_eq!(glyph(byte), glyph(byte.to_ascii_lowercase()));
        assert!(glyph(byte).unwrap().into_iter().any(|row| row != 0));
    }
    for byte in b"0123456789.-_:/#?" {
        assert!(glyph(*byte).unwrap().into_iter().any(|row| row != 0));
    }
    assert_eq!(glyph(b' '), Some([0; 7]));
    for byte in [0, b'\n', b'\x7f', 128, 255] {
        assert_eq!(glyph(byte), None);
    }
}

#[test]
fn overlay_rasterizes_numeric_and_punctuation_glyphs() {
    let text = b"0123456789.-_:/# x";
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(120)
        .with_height(12);
    let views = Viewports::new(120, 12, config.layout);
    let mut frame = Frame::new(&config, 120 * 12, 0, false, &views, None).unwrap();
    Overlay {
        frame: &mut frame,
        rect: views.panels[0].unwrap().1,
    }
    .text([2, 2], text, 1, INK);
    for (index, byte) in text.iter().enumerate() {
        let cell_left = 2 + index * 6;
        let pixels =
            (2..9).flat_map(|y| (cell_left..cell_left + 5).map(move |x| (y * 120 + x) * 4));
        let ink = pixels
            .filter(|&start| frame.rgba[start..start + 3] == INK)
            .count();
        assert_eq!(ink == 0, *byte == b' ', "{}", *byte as char);
    }
}

#[test]
fn hud_dimensions_scale_rulers_and_corner_badges_do_not_overlap() {
    let basis = Basis::new(SceneSpace::GLTF).unwrap();
    let coverage = CoverageReport {
        framed_bounds_min: Some([0.0; 3]),
        framed_bounds_max: Some([0.095129, 0.108, 0.05125]),
        ..CoverageReport::default()
    };
    for size in [385, 929] {
        let config = PreviewConfig::default()
            .with_layout(PreviewLayout::OrthoQuad)
            .with_width(size as u32)
            .with_height(size as u32)
            .with_show_vlm_hud(true);
        let viewports = Viewports::new(size, size, config.layout);
        let mut frame = Frame::new(&config, size * size, 0, false, &viewports, None).unwrap();
        let dimensions = Dimensions::new(&config, &coverage, &basis, 1.0).unwrap();
        let report = ContactAuditReport::default();
        for (view, rect) in viewports.panels.into_iter().flatten() {
            let mut overlay = Overlay {
                frame: &mut frame,
                rect,
            };
            let title = overlay.label(view.label());
            let badge = vlm_hud::draw_status(&mut overlay, title, &report);
            let ranges = [
                [(rect.x + 12) as f64, (rect.right() - 12) as f64],
                [(rect.bottom() - 5) as f64, (rect.y + 24) as f64],
            ];
            let rulers = vlm_hud::draw_rulers(&mut overlay, view, [title, badge], ranges, 0.0005);
            assert_eq!(
                rulers.iter().flatten().count(),
                if view == PreviewView::Iso { 0 } else { 2 }
            );
            let [header, banner, scale] = draw_hud_dimensions(
                &mut overlay,
                dimensions,
                [title, badge],
                rulers,
                None,
                0.0005,
            );
            assert!(header.is_none());
            assert!(banner.unwrap().bottom() + GAP <= scale.unwrap().y);
            if let Some(track) = rulers[0] {
                assert!(scale.unwrap().bottom() + GAP <= track.y);
            }
            let bounds = [title, badge, banner, scale, rulers[0], rulers[1]];
            for (index, a) in bounds.iter().enumerate() {
                let Some(a) = a else { continue };
                for (other, b) in bounds.iter().enumerate().skip(index + 1) {
                    let Some(b) = b else { continue };
                    assert!(
                        a.right() <= b.x
                            || b.right() <= a.x
                            || a.bottom() <= b.y
                            || b.bottom() <= a.y,
                        "{view:?} guides {index} and {other} overlap",
                    );
                }
            }
        }
    }
}
