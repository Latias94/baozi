use baozi_core::{Axis, FrontFaceWinding, Handedness, SceneSpace, Vec3};

use crate::EvalError;

use super::scene::Recenter;
use super::{PreviewLayout, PreviewView};

pub(super) struct Basis {
    pub(super) up_axis: Axis,
    pub(super) up: Vec3,
    pub(super) front: Vec3,
    pub(super) right: Vec3,
    handedness: f32,
    pub(super) flip_winding: bool,
}

impl Basis {
    pub(super) fn new(space: SceneSpace) -> Result<Self, EvalError> {
        let (up, front) = resolve_axes(space);
        if !up.is_orthogonal_to(front) {
            return Err(EvalError::InvalidData(
                "preview up and front axes must be orthogonal",
            ));
        }
        let left_handed = space.handedness == Some(Handedness::LeftHanded);
        let handedness = if left_handed { -1.0 } else { 1.0 };
        let (up_direction, front) = (up.as_vec3(), front.as_vec3());
        Ok(Self {
            up_axis: up,
            up: up_direction,
            front,
            right: up_direction.cross(front) * handedness,
            handedness,
            flip_winding: left_handed
                ^ (space.front_face_winding == Some(FrontFaceWinding::Clockwise)),
        })
    }
}

pub(super) fn resolve_axes(space: SceneSpace) -> (Axis, Axis) {
    let up = space.up_axis.unwrap_or_else(|| {
        if space
            .front_axis
            .is_some_and(|front| !front.is_orthogonal_to(Axis::PosY))
        {
            Axis::PosZ
        } else {
            Axis::PosY
        }
    });
    let front = space.front_axis.unwrap_or_else(|| {
        if up.is_orthogonal_to(Axis::PosZ) {
            Axis::PosZ
        } else {
            Axis::PosY
        }
    });
    (up, front)
}

#[derive(Clone, Copy)]
pub(super) struct Rect {
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) width: usize,
    pub(super) height: usize,
}

impl Rect {
    pub(super) fn right(self) -> usize {
        self.x + self.width
    }

    pub(super) fn bottom(self) -> usize {
        self.y + self.height
    }
}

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
                    Some((
                        view,
                        Rect {
                            x: 0,
                            y: 0,
                            width,
                            height,
                        },
                    )),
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
            .map(|(view, x, y)| {
                Some((
                    view,
                    Rect {
                        x,
                        y,
                        width,
                        height,
                    },
                ))
            }),
            divider_x: (gap_x != 0).then_some(width),
            divider_y: (gap_y != 0).then_some(height),
        }
    }
}

pub(super) struct Camera {
    pub(super) rect: Rect,
    pub(super) right: Vec3,
    pub(super) up: Vec3,
    pub(super) toward: Vec3,
    pub(super) origin: [f64; 2],
    pub(super) scale: f64,
    pub(super) ruler_ranges: [[f64; 2]; 2],
}

#[derive(Clone, Copy)]
pub(super) struct Projected {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) depth: f64,
}

impl Camera {
    pub(super) fn new(view: PreviewView, rect: Rect, basis: &Basis, bounds: &Recenter) -> Self {
        let (toward, vertical) = view_axes(view, basis.right, basis.up, basis.front);
        let right = vertical.cross(toward).normalize_or_zero() * basis.handedness;
        let up = toward.cross(right).normalize_or_zero() * basis.handedness;
        let min = bounds.min.to_array();
        let max = bounds.max.to_array();
        let ranges = [right, up].map(|direction| {
            let mut low = 0.0;
            let mut high = 0.0;
            for (axis, coefficient) in direction.to_array().map(f64::from).into_iter().enumerate() {
                let a = coefficient * f64::from(min[axis]);
                let b = coefficient * f64::from(max[axis]);
                low += a.min(b);
                high += a.max(b);
            }
            [low, high]
        });
        let sizes = [rect.width as f64, rect.height as f64];
        let [width, height] = std::array::from_fn(|axis| ranges[axis][1] - ranges[axis][0]);
        let fit = (sizes[0] / width).min(sizes[1] / height);
        let scale = 0.88
            * if fit.is_finite() {
                fit
            } else {
                sizes[0].min(sizes[1]) / 2.0
            };
        let origin = [
            rect.x as f64 + 0.5 * sizes[0] - scale * ranges[0][0].midpoint(ranges[0][1]),
            rect.y as f64 + 0.5 * sizes[1] + scale * ranges[1][0].midpoint(ranges[1][1]),
        ];
        let ruler_ranges = [
            ranges[0].map(|value| origin[0] + scale * value),
            ranges[1].map(|value| origin[1] - scale * value),
        ];
        Self {
            rect,
            right,
            up,
            toward,
            origin,
            scale,
            ruler_ranges,
        }
    }

    pub(super) fn project(&self, point: Vec3) -> Projected {
        Projected {
            x: self.origin[0] + self.scale * dot(self.right, point),
            y: self.origin[1] - self.scale * dot(self.up, point),
            depth: -dot(self.toward, point),
        }
    }

    pub(super) fn project_f64(&self, point: [f64; 3]) -> Projected {
        let dot = |axis: Vec3| {
            let [x, y, z] = axis.to_array().map(f64::from);
            x * point[0] + y * point[1] + z * point[2]
        };
        Projected {
            x: self.origin[0] + self.scale * dot(self.right),
            y: self.origin[1] - self.scale * dot(self.up),
            depth: -dot(self.toward),
        }
    }

    pub(super) fn meters_per_pixel(&self, bounds: &Recenter, unit_scale_to_meters: f64) -> f64 {
        bounds.radius * unit_scale_to_meters / self.scale
    }
}

pub(super) fn view_axes(view: PreviewView, right: Vec3, up: Vec3, front: Vec3) -> (Vec3, Vec3) {
    match view {
        PreviewView::Front => (front, up),
        PreviewView::Back => (-front, up),
        PreviewView::Left => (-right, up),
        PreviewView::Right => (right, up),
        PreviewView::Top => (up, -front),
        PreviewView::Bottom => (-up, front),
        PreviewView::Iso | PreviewView::IsoBack => {
            let (azimuth_sin, azimuth_cos) = 35.0_f32.to_radians().sin_cos();
            let (elevation_sin, elevation_cos) = 25.0_f32.to_radians().sin_cos();
            let front = if view == PreviewView::IsoBack {
                -front
            } else {
                front
            };
            let horizontal = front * azimuth_cos + right * azimuth_sin;
            (
                (horizontal * elevation_cos + up * elevation_sin).normalize_or_zero(),
                up,
            )
        }
        PreviewView::Orbit {
            azimuth_millideg,
            elevation_millideg,
        } => match elevation_millideg {
            90_000 => (up, front),
            -90_000 => (-up, front),
            _ => {
                let (azimuth_sin, azimuth_cos) = angle(azimuth_millideg);
                let (elevation_sin, elevation_cos) = angle(elevation_millideg);
                let horizontal = front * azimuth_cos + right * azimuth_sin;
                let toward = horizontal * elevation_cos + up * elevation_sin;
                let vertical = up * elevation_cos - horizontal * elevation_sin;
                (toward.normalize_or_zero(), vertical)
            }
        },
    }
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

fn dot(a: Vec3, b: Vec3) -> f64 {
    f64::from(a.x) * f64::from(b.x)
        + f64::from(a.y) * f64::from(b.y)
        + f64::from(a.z) * f64::from(b.z)
}
