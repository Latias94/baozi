use baozi_core::ortho_camera::OrthoView;

use super::*;

#[test]
fn depth_encoding_masks_the_facing_bit_before_rounding() {
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(3)
        .with_height(1)
        .with_mode(PreviewMode::Depth);
    let views = Viewports::new(3, 1, config.layout);
    let basis = Basis::new(Default::default()).unwrap();
    let center = Recenter::from_bounds([-1.0; 3], [1.0; 3]);
    let camera = Camera::for_view(
        OrthoView::Front,
        views.panels[0].unwrap().1,
        &basis,
        &center,
    );
    let panel = DrawPanel {
        camera: &camera,
        basis: &basis,
        center: &center,
        config: &config,
        cancellation: None,
    };
    let mut frame = Frame::new(&config, 3, 0, false, &views, None).unwrap();
    // An LSB at the recentering origin does not change 8-bit rounding, so use a
    // nonzero depth exactly at a rounding threshold for these bounds.
    let depth = f32::from_bits(0.4_f32.to_bits() & !1);
    frame.depth[0] = with_facing(depth, false);
    frame.depth[1] = with_facing(depth, true);
    let report = frame.report_panel(PreviewView::Front, &panel).unwrap();
    assert_eq!(frame.rgba[0..8], [105, 105, 105, 255, 105, 105, 105, 255]);
    assert_eq!(frame.rgba[8..12], [0, 0, 0, 255]);
    assert_eq!(report.covered_pixels, 2);
    assert_eq!(report.backfacing_pixels, 1);
}

#[test]
fn zero_or_nonfinite_spans_encode_covered_pixels_as_white() {
    for range in [
        [0.0, 0.0],
        [1.0, -1.0],
        [-f64::MAX, f64::MAX],
        [0.0, f64::NAN],
    ] {
        assert_eq!(depth_gray(0.25, range), 255);
    }
}
