use baozi_core::{Axis, FrontFaceWinding, Handedness, SceneSpace, Vec3};

use crate::EvalError;
use crate::preview::PreviewView;
use crate::preview::camera::{Rect, resolve_axes, view_axes};

use super::{SpaceResolutionReport, VisualBounds, VisualOrthoFrustum};

pub(super) struct CanonicalSpace {
    pub(super) report: SpaceResolutionReport,
    axes: [Vec3; 3],
}

impl CanonicalSpace {
    pub(super) fn resolve(space: SceneSpace) -> Result<Self, EvalError> {
        let defaults = SpaceResolutionReport::default();
        let (up, front) = resolve_axes(space);
        if !up.is_orthogonal_to(front) {
            return Err(EvalError::InvalidData(
                "visual comparison requires orthogonal up and front axes",
            ));
        }
        let scale = space
            .unit_scale_to_meters
            .unwrap_or(defaults.unit_scale_to_meters);
        if !scale.is_finite() || scale <= 0.0 {
            return Err(EvalError::InvalidData(
                "unit_scale_to_meters must be finite and positive",
            ));
        }
        let report = SpaceResolutionReport {
            up_axis: up,
            front_axis: front,
            handedness: space.handedness.unwrap_or(defaults.handedness),
            front_face_winding: space
                .front_face_winding
                .unwrap_or(defaults.front_face_winding),
            uv_origin: space.uv_origin.unwrap_or(defaults.uv_origin),
            unit_scale_to_meters: scale,
            up_axis_inferred: space.up_axis.is_none(),
            front_axis_inferred: space.front_axis.is_none(),
            handedness_inferred: space.handedness.is_none(),
            front_face_winding_inferred: space.front_face_winding.is_none(),
            uv_origin_inferred: space.uv_origin.is_none(),
            unit_scale_inferred: space.unit_scale_to_meters.is_none(),
        };
        let (up, front) = (up.as_vec3(), front.as_vec3());
        let right = up.cross(front);
        let right = if report.handedness == Handedness::LeftHanded {
            -right
        } else {
            right
        };
        Ok(Self {
            report,
            axes: [right, up, front],
        })
    }

    pub(super) fn position(&self, source: [f64; 3]) -> Result<[f64; 3], EvalError> {
        let point = self
            .axes
            .map(|axis| dot(source, axis.to_array()) * self.report.unit_scale_to_meters);
        if !point.into_iter().all(f64::is_finite) {
            return Err(EvalError::NonFinite("canonical metric position"));
        }
        Ok(point)
    }

    pub(super) fn direction(&self, source: [f32; 3]) -> Vec3 {
        Vec3::from_array(self.axes.map(|axis| axis.dot(source.into()))).normalize_or_zero()
    }

    pub(super) fn reverse_winding(&self) -> bool {
        // The basis change has already applied the LH reflection to the positions.
        self.report.front_face_winding == FrontFaceWinding::Clockwise
    }
}

impl VisualBounds {
    /// Returns the smallest bounds containing both boxes.
    pub fn union(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i].min(other.min[i])),
            max: std::array::from_fn(|i| self.max[i].max(other.max[i])),
        }
    }

    fn center(self) -> [f64; 3] {
        std::array::from_fn(|i| self.min[i].midpoint(self.max[i]))
    }

    pub(super) fn radius(self) -> f64 {
        let [x, y, z] = extent(self);
        x.hypot(y).hypot(z)
    }
}

pub(super) fn include(bounds: &mut Option<VisualBounds>, point: [f64; 3]) {
    let point = VisualBounds {
        min: point,
        max: point,
    };
    *bounds = Some(bounds.map_or(point, |bounds| bounds.union(point)));
}

pub(super) fn union_bounds(
    left: Option<VisualBounds>,
    right: Option<VisualBounds>,
) -> Option<VisualBounds> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.union(right)),
        _ => left.or(right),
    }
}

impl VisualOrthoFrustum {
    /// Validates the dimensions, finite extents, and right-handed orthonormal camera basis.
    pub fn validate(&self) -> Result<(), EvalError> {
        super::admission::admit_view(self.view)?;
        const TOLERANCE: f32 = 1e-5;
        let [right, up, toward] = [self.right, self.up, self.toward].map(Vec3::from_array);
        let unit = |axis: Vec3| (axis.dot(axis) - 1.0).abs() <= TOLERANCE;
        let orthogonal = |a: Vec3, b: Vec3| a.dot(b).abs() <= TOLERANCE;
        if self.viewport_width == 0
            || self.viewport_height == 0
            || !self.origin_m.into_iter().all(f64::is_finite)
            || ![
                self.half_width_m,
                self.half_height_m,
                self.far_m - self.near_m,
            ]
            .into_iter()
            .all(|length| length.is_finite() && length > 0.0)
            || ![right, up, toward].into_iter().all(unit)
            || ![(right, up), (right, toward), (up, toward)]
                .into_iter()
                .all(|(a, b)| orthogonal(a, b))
            || !(right.cross(up) - toward)
                .to_array()
                .into_iter()
                .all(|difference| difference.abs() <= TOLERANCE)
        {
            return Err(EvalError::InvalidData("invalid comparison frustum"));
        }
        Ok(())
    }

    /// Fits an orthographic viewport to canonical bounds, keeping a 6% border on each side
    /// of the limiting viewport dimension. Empty bounds use an origin-centered default.
    /// For a shared comparison, supply the same bounds union and viewports to both renderers.
    ///
    /// Returns an error for orbit views, zero dimensions, invalid bounds, or extents outside
    /// the `f32` range.
    pub fn fit(
        bounds: Option<VisualBounds>,
        view: PreviewView,
        viewport_width: u32,
        viewport_height: u32,
    ) -> Result<Self, EvalError> {
        super::admission::admit_view(view)?;
        if viewport_width == 0 || viewport_height == 0 {
            return Err(EvalError::InvalidData("visual frustum viewport is empty"));
        }
        if let Some(bounds) = bounds {
            validate_bounds(bounds)?;
        }
        let origin_m = bounds.map_or([0.0; 3], VisualBounds::center);
        let extent = bounds.map_or([0.0; 3], extent);
        let (toward, vertical) = view_axes(
            view,
            Axis::PosX.as_vec3(),
            Axis::PosY.as_vec3(),
            Axis::PosZ.as_vec3(),
        );
        let right = vertical.cross(toward).normalize_or_zero();
        let up = toward.cross(right).normalize_or_zero();
        let projection = |axis: Vec3| dot(extent, axis.to_array().map(f32::abs));
        let aspect = f64::from(viewport_width) / f64::from(viewport_height);
        let height = projection(up).max(projection(right) / aspect);
        let half_height_m = if height > 0.0 { height / 0.88 } else { 1.0 };
        let half_width_m = half_height_m * aspect;
        // Pad the centered depth range for planar surfaces and floating-point conversion.
        let depth = projection(toward);
        let depth = depth + (depth * 2e-4).max(1e-3);
        let [half_width_m, half_height_m, far_m] =
            [half_width_m, half_height_m, depth].map(|v| v as f32);
        if ![half_width_m, half_height_m, far_m, far_m * 2.0]
            .into_iter()
            .all(|v| v.is_finite() && v > 0.0)
        {
            return Err(EvalError::NonFinite("visual frustum extent in meters"));
        }
        Ok(Self {
            origin_m,
            right: right.to_array(),
            up: up.to_array(),
            toward: toward.to_array(),
            half_width_m,
            half_height_m,
            near_m: -far_m,
            far_m,
            viewport_width,
            viewport_height,
            view,
        })
    }

    pub(super) fn for_rect(
        bounds: Option<VisualBounds>,
        view: PreviewView,
        rect: Rect,
    ) -> Result<Self, EvalError> {
        Self::fit(bounds, view, rect.width as u32, rect.height as u32)
    }
}

pub(super) fn validate_bounds(bounds: VisualBounds) -> Result<(), EvalError> {
    if (0..3).any(|i| {
        !bounds.min[i].is_finite() || !bounds.max[i].is_finite() || bounds.min[i] > bounds.max[i]
    }) {
        return Err(EvalError::InvalidData("invalid canonical metric bounds"));
    }
    Ok(())
}

fn extent(bounds: VisualBounds) -> [f64; 3] {
    let center = bounds.center();
    std::array::from_fn(|i| (center[i] - bounds.min[i]).max(bounds.max[i] - center[i]))
}

pub(super) fn dot([x, y, z]: [f64; 3], [a, b, c]: [f32; 3]) -> f64 {
    x * f64::from(a) + y * f64::from(b) + z * f64::from(c)
}
