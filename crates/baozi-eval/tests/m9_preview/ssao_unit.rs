use baozi_core::CancellationToken;

use super::super::PreviewView;
use super::super::camera::{Basis, Viewports, for_preview_view};
use super::{Frame, PreviewConfig, PreviewError, Recenter, draw};

#[test]
fn ambient_occlusion_pass_has_its_own_cancellation_checkpoint() {
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(128)
        .with_height(128);
    let viewports = Viewports::new(128, 128, config.layout);
    let rect = viewports.panels[0].unwrap().1;
    let basis = Basis::new(Default::default()).unwrap();
    let bounds = Recenter::from_bounds([-0.1; 3], [0.1; 3]);
    let camera = for_preview_view(PreviewView::Front, rect, &basis, &bounds);
    let mut frame = Frame::new(&config, 128 * 128, 0, false, &viewports, None).unwrap();
    let token = CancellationToken::new();
    token.cancel();
    assert!(matches!(
        draw(&mut frame, &camera, &bounds, 1.0, Some(&token)),
        Err(PreviewError::Cancelled)
    ));
}
