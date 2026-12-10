use baozi_core::Vec3;
use baozi_core::ortho_camera::OrthoView;

use super::scene::Recenter;
use super::{PreviewLayout, PreviewView};

pub(super) use baozi_core::ortho_camera::{
    OrthoBasis as Basis, OrthoCamera as Camera, OrthoProjected as Projected, OrthoViewport as Rect,
};

pub(super) struct Viewports {
    pub(super) panels: [Option<(PreviewView, Rect)>; 4],
    pub(super) divider_x: Option<usize>,
    pub(super) divider_y: Option<usize>,
}

impl Viewports {
    pub(super) fn new(width: usize, height: usize, layout: PreviewLayout) -> Self {
        if let PreviewLayout::Single(view) = layout {
            return Self {
                panels: [
                    Some((view, Rect::new(0, 0, width, height))),
                    None,
                    None,
                    None,
                ],
                divider_x: None,
                divider_y: None,
            };
        }
        // A two-pixel dimension has room for two panels. On even dimensions with a
        // divider, leave the last row or column as a border to keep all panels equal.
        let gap_x = usize::from(width > 2);
        let gap_y = usize::from(height > 2);
        let width = (width - gap_x) / 2;
        let height = (height - gap_y) / 2;
        let right = width + gap_x;
        let bottom = height + gap_y;
        Self {
            panels: [
                (PreviewView::Front, 0, 0),
                (PreviewView::Right, right, 0),
                (PreviewView::Top, 0, bottom),
                (PreviewView::Iso, right, bottom),
            ]
            .map(|(view, x, y)| Some((view, Rect::new(x, y, width, height)))),
            divider_x: (gap_x != 0).then_some(width),
            divider_y: (gap_y != 0).then_some(height),
        }
    }
}

pub(super) fn for_preview_view(
    view: PreviewView,
    rect: Rect,
    basis: &Basis,
    bounds: &Recenter,
) -> Camera {
    let (toward, vertical) = view_axes(view, basis);
    Camera::from_view_axes(toward, vertical, rect, basis, bounds)
}

pub(super) fn view_axes(view: PreviewView, basis: &Basis) -> (Vec3, Vec3) {
    let cardinal = match view {
        PreviewView::Front => OrthoView::Front,
        PreviewView::Back => OrthoView::Back,
        PreviewView::Left => OrthoView::Left,
        PreviewView::Right => OrthoView::Right,
        PreviewView::Top => OrthoView::Top,
        PreviewView::Bottom => OrthoView::Bottom,
        PreviewView::Iso | PreviewView::IsoBack => {
            let (azimuth_sin, azimuth_cos) = 35.0_f32.to_radians().sin_cos();
            let (elevation_sin, elevation_cos) = 25.0_f32.to_radians().sin_cos();
            let front = if view == PreviewView::IsoBack {
                -basis.front()
            } else {
                basis.front()
            };
            let horizontal = front * azimuth_cos + basis.right() * azimuth_sin;
            return (
                (horizontal * elevation_cos + basis.up() * elevation_sin).normalize_or_zero(),
                basis.up(),
            );
        }
        PreviewView::Orbit {
            azimuth_millideg,
            elevation_millideg,
        } => {
            return match elevation_millideg {
                90_000 => (basis.up(), basis.front()),
                -90_000 => (-basis.up(), basis.front()),
                _ => {
                    let (azimuth_sin, azimuth_cos) = angle(azimuth_millideg);
                    let (elevation_sin, elevation_cos) = angle(elevation_millideg);
                    let horizontal = basis.front() * azimuth_cos + basis.right() * azimuth_sin;
                    let toward = horizontal * elevation_cos + basis.up() * elevation_sin;
                    let vertical = basis.up() * elevation_cos - horizontal * elevation_sin;
                    (toward.normalize_or_zero(), vertical)
                }
            };
        }
    };
    Camera::view_axes(cardinal, basis)
}

fn angle(millideg: i32) -> (f32, f32) {
    match millideg {
        -180_000 | 180_000 => (0.0, -1.0),
        -90_000 => (-1.0, 0.0),
        90_000 => (1.0, 0.0),
        _ => {
            let (sin, cos) = (f64::from(millideg) / 1000.0).to_radians().sin_cos();
            (sin as f32, cos as f32)
        }
    }
}

pub(super) fn meters_per_pixel(
    camera: &Camera,
    bounds: &Recenter,
    unit_scale_to_meters: f64,
) -> f64 {
    bounds.radius() * unit_scale_to_meters / camera.scale()
}
