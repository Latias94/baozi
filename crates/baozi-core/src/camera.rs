use core::f32::consts::{FRAC_PI_4, PI};

use crate::{LocalAxes, MetadataMap};

/// A camera definition whose placement is supplied by its referencing node.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Camera {
    pub name: Option<String>,
    pub projection: CameraProjection,
    pub local_axes: LocalAxes,
    pub physical_optics: Option<PhysicalOptics>,
    pub metadata: MetadataMap,
}

impl Camera {
    /// Creates a camera with the given projection and default local axes.
    pub fn new(projection: CameraProjection) -> Self {
        Self {
            projection,
            ..Self::default()
        }
    }

    /// Checks projection parameters and any authored optical dimensions.
    pub fn is_valid(&self) -> bool {
        self.projection.is_valid()
            && self.local_axes.is_valid()
            && self.physical_optics.is_none_or(|optics| {
                [
                    optics.focal_length_mm,
                    optics.sensor_width_mm,
                    optics.sensor_height_mm,
                ]
                .into_iter()
                .all(positive_finite)
            })
    }
}

/// Projection with clipping distances and orthographic extents in scene length units.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum CameraProjection {
    Perspective {
        /// Vertical field of view in radians.
        yfov: f32,
        /// Width divided by height. `None` uses the viewport aspect ratio.
        aspect_ratio: Option<f32>,
        znear: f32,
        /// `None` represents an infinite far plane.
        zfar: Option<f32>,
    },
    Orthographic {
        /// Horizontal half-extent.
        xmag: f32,
        /// Vertical half-extent.
        ymag: f32,
        znear: f32,
        zfar: f32,
    },
}

impl CameraProjection {
    fn is_valid(self) -> bool {
        match self {
            Self::Perspective {
                yfov,
                aspect_ratio,
                znear,
                zfar,
            } => {
                yfov > 0.0
                    && yfov < PI
                    && aspect_ratio.is_none_or(positive_finite)
                    && positive_finite(znear)
                    && zfar.is_none_or(|far| far.is_finite() && far > znear)
            }
            Self::Orthographic {
                xmag,
                ymag,
                znear,
                zfar,
            } => {
                positive_finite(xmag)
                    && positive_finite(ymag)
                    && znear.is_finite()
                    && znear >= 0.0
                    && zfar.is_finite()
                    && zfar > znear
            }
        }
    }
}

impl Default for CameraProjection {
    fn default() -> Self {
        Self::Perspective {
            yfov: FRAC_PI_4,
            aspect_ratio: None,
            znear: 0.1,
            zfar: None,
        }
    }
}

/// Authored lens and sensor measurements in millimeters.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PhysicalOptics {
    pub focal_length_mm: f32,
    pub sensor_width_mm: f32,
    pub sensor_height_mm: f32,
}

impl PhysicalOptics {
    /// Creates lens and sensor measurements in millimeters.
    pub const fn new(focal_length_mm: f32, sensor_width_mm: f32, sensor_height_mm: f32) -> Self {
        Self {
            focal_length_mm,
            sensor_width_mm,
            sensor_height_mm,
        }
    }
}

fn positive_finite(value: f32) -> bool {
    value.is_finite() && value > 0.0
}
