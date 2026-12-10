//! Deterministic orthographic framing shared by preview and post-processing consumers.

use crate::{Axis, FrontFaceWinding, Handedness, SceneSpace, Vec3};

/// One of the six cardinal orthographic directions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OrthoView {
    /// Views the scene from its front axis. This is the default view.
    #[default]
    Front,
    /// Views the scene from its negative front axis.
    Back,
    /// Views the scene from its negative right axis.
    Left,
    /// Views the scene from its right axis.
    Right,
    /// Views the scene from its up axis.
    Top,
    /// Views the scene from its negative up axis.
    Bottom,
}

/// The resolved up, front, and right directions for a scene space.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct OrthoBasis {
    up_axis: Axis,
    up: Vec3,
    front: Vec3,
    right: Vec3,
    handedness_sign: f32,
    flip_winding: bool,
}

impl OrthoBasis {
    /// Resolves the scene's axes and handedness into an orthographic basis.
    /// Returns an error if the up and front axes are parallel.
    pub fn new(space: SceneSpace) -> Result<Self, &'static str> {
        let (up_axis, front_axis) = Self::resolve_axes(space);
        if !up_axis.is_orthogonal_to(front_axis) {
            return Err("orthographic up and front axes must be orthogonal");
        }
        let left_handed = space.handedness == Some(Handedness::LeftHanded);
        let handedness_sign = if left_handed { -1.0 } else { 1.0 };
        let up = up_axis.as_vec3();
        let front = front_axis.as_vec3();
        Ok(Self {
            up_axis,
            up,
            front,
            right: up.cross(front) * handedness_sign,
            handedness_sign,
            flip_winding: left_handed
                ^ (space.front_face_winding == Some(FrontFaceWinding::Clockwise)),
        })
    }

    /// Resolves `(up, front)` without validating an explicitly specified pair.
    /// Missing up prefers `+Y` then `+Z`. Missing front prefers `+Z` then `+Y`.
    pub fn resolve_axes(space: SceneSpace) -> (Axis, Axis) {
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

    /// Returns the resolved signed up axis.
    #[must_use]
    pub const fn up_axis(self) -> Axis {
        self.up_axis
    }

    /// Returns the resolved up direction.
    #[must_use]
    pub const fn up(self) -> Vec3 {
        self.up
    }

    /// Returns the resolved front direction.
    #[must_use]
    pub const fn front(self) -> Vec3 {
        self.front
    }

    /// Returns the resolved scene-right direction.
    #[must_use]
    pub const fn right(self) -> Vec3 {
        self.right
    }

    /// Returns `-1` for a left-handed scene and `1` otherwise.
    #[must_use]
    pub const fn handedness_sign(self) -> f32 {
        self.handedness_sign
    }

    /// Returns whether authored triangle winding must be reversed for this basis.
    #[must_use]
    pub const fn flip_winding(self) -> bool {
        self.flip_winding
    }
}

/// Wide-coordinate bounds recentered around their midpoint for rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct OrthoRecenter {
    center: [f64; 3],
    radius: f64,
    min: Vec3,
    max: Vec3,
}

impl OrthoRecenter {
    /// Recenters a finite, ordered world-space AABB using its `f64` midpoint
    /// and largest half extent. An AABB with zero extent on all axes uses a radius of one.
    #[must_use]
    pub fn from_bounds(min: [f64; 3], max: [f64; 3]) -> Self {
        let center = std::array::from_fn(|axis| min[axis].midpoint(max[axis]));
        let radius = (0..3)
            .map(|axis| (center[axis] - min[axis]).max(max[axis] - center[axis]))
            .fold(0.0, f64::max);
        let mut frame = Self {
            center,
            radius: if radius > 0.0 { radius } else { 1.0 },
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        };
        frame.min = frame.position(min);
        frame.max = frame.position(max);
        frame
    }

    /// Returns the world-space midpoint used for recentering.
    #[must_use]
    pub const fn center(&self) -> [f64; 3] {
        self.center
    }

    /// Returns the normalization radius in world units.
    #[must_use]
    pub const fn radius(&self) -> f64 {
        self.radius
    }

    /// Returns the recentered minimum corner.
    #[must_use]
    pub const fn min(&self) -> Vec3 {
        self.min
    }

    /// Returns the recentered maximum corner.
    #[must_use]
    pub const fn max(&self) -> Vec3 {
        self.max
    }

    /// Recenters and narrows a world-space point to `f32`.
    #[must_use]
    pub fn position(&self, point: [f64; 3]) -> Vec3 {
        Vec3::from_array(self.position_f64(point).map(|value| value as f32))
    }

    /// Recenters a world-space point while retaining `f64` precision.
    #[must_use]
    pub fn position_f64(&self, point: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|axis| (point[axis] - self.center[axis]) / self.radius)
    }
}

/// A pixel rectangle in a rendered image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct OrthoViewport {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl OrthoViewport {
    /// Creates a viewport at `(x, y)` with the supplied pixel dimensions.
    /// The exclusive right and bottom coordinates must fit in `usize`.
    #[must_use]
    pub const fn new(x: usize, y: usize, width: usize, height: usize) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns the left coordinate.
    #[must_use]
    pub const fn x(self) -> usize {
        self.x
    }

    /// Returns the top coordinate.
    #[must_use]
    pub const fn y(self) -> usize {
        self.y
    }

    /// Returns the width in pixels.
    #[must_use]
    pub const fn width(self) -> usize {
        self.width
    }

    /// Returns the height in pixels.
    #[must_use]
    pub const fn height(self) -> usize {
        self.height
    }

    /// Returns the exclusive right coordinate.
    #[must_use]
    pub const fn right(self) -> usize {
        self.x + self.width
    }

    /// Returns the exclusive bottom coordinate.
    #[must_use]
    pub const fn bottom(self) -> usize {
        self.y + self.height
    }
}

/// A point after orthographic projection into pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct OrthoProjected {
    x: f64,
    y: f64,
    depth: f64,
}

impl OrthoProjected {
    /// Creates a projected point from pixel coordinates and camera-relative depth.
    #[must_use]
    pub const fn new(x: f64, y: f64, depth: f64) -> Self {
        Self { x, y, depth }
    }

    /// Returns the projected horizontal coordinate.
    #[must_use]
    pub const fn x(self) -> f64 {
        self.x
    }

    /// Returns the projected vertical coordinate.
    #[must_use]
    pub const fn y(self) -> f64 {
        self.y
    }

    /// Returns the camera-relative depth, where smaller values are closer.
    #[must_use]
    pub const fn depth(self) -> f64 {
        self.depth
    }
}

/// A deterministic orthographic camera fitted to recentered scene bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct OrthoCamera {
    viewport: OrthoViewport,
    right: Vec3,
    up: Vec3,
    toward: Vec3,
    origin: [f64; 2],
    scale: f64,
    ruler_ranges: [[f64; 2]; 2],
}

impl OrthoCamera {
    /// Fits a camera with a 6% margin on each side of the limiting viewport dimension.
    /// `toward` is a unit direction from the scene to the camera. `vertical` is a
    /// non-parallel direction used to derive screen up. The viewport has positive dimensions.
    #[must_use]
    pub fn from_view_axes(
        toward: Vec3,
        vertical: Vec3,
        viewport: OrthoViewport,
        basis: &OrthoBasis,
        bounds: &OrthoRecenter,
    ) -> Self {
        let right = vertical.cross(toward).normalize_or_zero() * basis.handedness_sign();
        let up = toward.cross(right).normalize_or_zero() * basis.handedness_sign();
        let ranges = [right, up].map(|direction| range(direction, bounds.min, bounds.max));
        let sizes = [viewport.width as f64, viewport.height as f64];
        let [width, height] = std::array::from_fn(|axis| ranges[axis][1] - ranges[axis][0]);
        let fit = (sizes[0] / width).min(sizes[1] / height);
        let scale = 0.88
            * if fit.is_finite() {
                fit
            } else {
                sizes[0].min(sizes[1]) / 2.0
            };
        let origin = [
            viewport.x as f64 + 0.5 * sizes[0] - scale * ranges[0][0].midpoint(ranges[0][1]),
            viewport.y as f64 + 0.5 * sizes[1] + scale * ranges[1][0].midpoint(ranges[1][1]),
        ];
        let ruler_ranges = [
            ranges[0].map(|value| origin[0] + scale * value),
            ranges[1].map(|value| origin[1] - scale * value),
        ];
        Self {
            viewport,
            right,
            up,
            toward,
            origin,
            scale,
            ruler_ranges,
        }
    }

    /// Creates a camera for one of the six cardinal views.
    #[must_use]
    pub fn for_view(
        view: OrthoView,
        viewport: OrthoViewport,
        basis: &OrthoBasis,
        bounds: &OrthoRecenter,
    ) -> Self {
        let (toward, vertical) = Self::view_axes(view, basis);
        Self::from_view_axes(toward, vertical, viewport, basis, bounds)
    }

    /// Resolves a cardinal view into its scene-to-camera and screen-up directions.
    #[must_use]
    pub fn view_axes(view: OrthoView, basis: &OrthoBasis) -> (Vec3, Vec3) {
        match view {
            OrthoView::Front => (basis.front, basis.up),
            OrthoView::Back => (-basis.front, basis.up),
            OrthoView::Left => (-basis.right, basis.up),
            OrthoView::Right => (basis.right, basis.up),
            OrthoView::Top => (basis.up, -basis.front),
            OrthoView::Bottom => (-basis.up, basis.front),
        }
    }

    /// Projects a recentered `f32` point into this camera.
    #[must_use]
    pub fn project(&self, point: Vec3) -> OrthoProjected {
        self.project_f64(point.to_array().map(f64::from))
    }

    /// Projects a recentered `f64` point without narrowing it first.
    #[must_use]
    pub fn project_f64(&self, point: [f64; 3]) -> OrthoProjected {
        let dot = |axis: Vec3| {
            let [x, y, z] = axis.to_array().map(f64::from);
            x * point[0] + y * point[1] + z * point[2]
        };
        OrthoProjected::new(
            self.origin[0] + self.scale * dot(self.right),
            self.origin[1] - self.scale * dot(self.up),
            -dot(self.toward),
        )
    }

    /// Returns `[near, far]` in recentered units by projecting the AABB along `-toward`.
    /// Smaller values are closer to the camera.
    #[must_use]
    pub fn depth_range(&self, bounds: &OrthoRecenter) -> [f64; 2] {
        range(-self.toward, bounds.min, bounds.max)
    }

    /// Returns the viewport.
    #[must_use]
    pub const fn viewport(&self) -> OrthoViewport {
        self.viewport
    }

    /// Returns the screen-right direction.
    #[must_use]
    pub const fn right(&self) -> Vec3 {
        self.right
    }

    /// Returns the screen-up direction.
    #[must_use]
    pub const fn up(&self) -> Vec3 {
        self.up
    }

    /// Returns the direction from the scene to the camera.
    #[must_use]
    pub const fn toward(&self) -> Vec3 {
        self.toward
    }

    /// Returns the screen-space origin of the recentered coordinate system.
    #[must_use]
    pub const fn origin(&self) -> [f64; 2] {
        self.origin
    }

    /// Returns pixels per recentered scene unit.
    #[must_use]
    pub const fn scale(&self) -> f64 {
        self.scale
    }

    /// Returns the projected x and y bounds used by rulers.
    #[must_use]
    pub const fn ruler_ranges(&self) -> [[f64; 2]; 2] {
        self.ruler_ranges
    }
}

fn range(direction: Vec3, min: Vec3, max: Vec3) -> [f64; 2] {
    // The extrema over all eight corners choose each coordinate independently.
    direction
        .to_array()
        .map(f64::from)
        .into_iter()
        .zip(min.to_array().map(f64::from))
        .zip(max.to_array().map(f64::from))
        .fold([0.0, 0.0], |[low, high], ((coefficient, min), max)| {
            let a = coefficient * min;
            let b = coefficient * max;
            [low + a.min(b), high + a.max(b)]
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_axes_and_winding_defaults() {
        use Axis::{NegY, NegZ, PosY, PosZ};
        for (up_axis, front_axis, expected) in [
            (None, None, (PosY, PosZ)),
            (None, Some(NegY), (PosZ, NegY)),
            (Some(NegZ), None, (NegZ, PosY)),
        ] {
            assert_eq!(
                OrthoBasis::resolve_axes(SceneSpace {
                    up_axis,
                    front_axis,
                    ..SceneSpace::UNKNOWN
                }),
                expected
            );
        }
        for (handedness, front_face_winding, flip) in [
            (
                Handedness::RightHanded,
                FrontFaceWinding::CounterClockwise,
                false,
            ),
            (Handedness::RightHanded, FrontFaceWinding::Clockwise, true),
            (
                Handedness::LeftHanded,
                FrontFaceWinding::CounterClockwise,
                true,
            ),
            (Handedness::LeftHanded, FrontFaceWinding::Clockwise, false),
        ] {
            let basis = OrthoBasis::new(SceneSpace {
                handedness: Some(handedness),
                front_face_winding: Some(front_face_winding),
                ..SceneSpace::UNKNOWN
            })
            .unwrap();
            assert_eq!(basis.flip_winding(), flip);
        }
    }

    #[test]
    fn recenters_large_finite_bounds_without_overflow() {
        let max = [f64::MAX, 0.0, 0.0];
        let min = [f64::MAX * 0.75, 0.0, 0.0];
        let bounds = OrthoRecenter::from_bounds(min, max);
        assert!(bounds.center()[0].is_finite());
        assert!(bounds.radius() > 0.0 && bounds.radius().is_finite());
        assert_eq!(bounds.position(bounds.center()), Vec3::ZERO);
        assert_eq!(bounds.min(), Axis::NegX.as_vec3());
        assert_eq!(bounds.max(), Axis::PosX.as_vec3());
    }

    #[test]
    fn oblique_depth_range_matches_all_projected_corners() {
        let bounds = OrthoRecenter::from_bounds([-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]);
        let basis = OrthoBasis::new(SceneSpace::BLENDER).unwrap();
        let camera = OrthoCamera::from_view_axes(
            Vec3::new(-1.0, 2.0, 3.0).normalize_or_zero(),
            basis.up(),
            OrthoViewport::new(3, 7, 87, 53),
            &basis,
            &bounds,
        );
        let depths = (0..8).map(|corner| {
            let min = bounds.min().to_array();
            let max = bounds.max().to_array();
            let point = Vec3::from_array(std::array::from_fn(|axis| {
                if corner & (1 << axis) == 0 {
                    min[axis]
                } else {
                    max[axis]
                }
            }));
            camera.project(point).depth()
        });
        let expected = depths.fold([f64::INFINITY, f64::NEG_INFINITY], |[min, max], depth| {
            [min.min(depth), max.max(depth)]
        });
        assert_eq!(camera.depth_range(&bounds), expected);
    }
}
