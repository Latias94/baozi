use core::f32::consts::{FRAC_PI_4, PI};

use crate::{LocalAxes, MetadataMap};

/// A camera definition whose placement is supplied by its referencing node.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Camera {
    /// Optional display name of the camera.
    pub name: Option<String>,
    /// Authored projection and clipping parameters.
    pub projection: CameraProjection,
    /// Projection reference axes expressed in the placing node's local frame.
    pub local_axes: LocalAxes,
    /// Optional authored lens and sensor measurements in millimeters.
    pub physical_optics: Option<PhysicalOptics>,
    /// Application or source metadata attached to the camera.
    pub metadata: MetadataMap,
    /// Zero-based object index in the source glTF document, when retained.
    pub source_index: Option<u32>,
}

impl Camera {
    /// Creates a camera with the given projection and default local axes.
    pub fn new(projection: CameraProjection) -> Self {
        Self {
            projection,
            ..Self::default()
        }
    }

    /// Checks projection parameters, local axes, and any authored optical dimensions.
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
    /// Perspective projection defined by a vertical field of view and clipping distances.
    Perspective {
        /// Full vertical field of view in radians, strictly between zero and π.
        yfov: f32,
        /// Positive, finite width divided by height. `None` uses the viewport aspect ratio.
        aspect_ratio: Option<f32>,
        /// Positive, finite distance from the camera to the near plane.
        znear: f32,
        /// Finite far plane distance greater than `znear`. `None` means an infinite far plane.
        zfar: Option<f32>,
    },
    /// Centered orthographic projection with horizontal and vertical half-extents.
    Orthographic {
        /// Positive, finite horizontal half-extent.
        xmag: f32,
        /// Positive, finite vertical half-extent.
        ymag: f32,
        /// Finite, nonnegative distance from the camera to the near plane.
        znear: f32,
        /// Finite distance from the camera to the far plane, greater than `znear`.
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
    /// Positive, finite lens focal length in millimeters.
    pub focal_length_mm: f32,
    /// Positive, finite sensor width in millimeters.
    pub sensor_width_mm: f32,
    /// Positive, finite sensor height in millimeters.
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
