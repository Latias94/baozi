use baozi_core::{CancellationToken, Vec3};

use super::super::PreviewView;
use super::super::camera::{Basis, Viewports};
use super::{Camera, Frame, PreviewConfig, PreviewError, Recenter, draw};

#[test]
fn ambient_occlusion_pass_has_its_own_cancellation_checkpoint() {
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(128)
        .with_height(128);
    let viewports = Viewports::new(128, 128, config.layout);
    let rect = viewports.panels[0].unwrap().1;
    let basis = Basis::new(Default::default()).unwrap();
    let bounds = Recenter {
        center: [0.0; 3],
        radius: 0.1,
        min: -Vec3::ONE,
        max: Vec3::ONE,
    };
    let camera = Camera::new(PreviewView::Front, rect, &basis, &bounds);
    let mut frame = Frame::new(&config, 128 * 128, 0, false, &viewports, None).unwrap();
    let token = CancellationToken::new();
    token.cancel();
    assert!(matches!(
        draw(&mut frame, &camera, &bounds, 1.0, Some(&token)),
        Err(PreviewError::Cancelled)
    ));
}
