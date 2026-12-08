use super::super::PreviewView;
use super::super::camera::Viewports;
use super::{Frame, INK, Overlay, PreviewConfig, glyph};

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
