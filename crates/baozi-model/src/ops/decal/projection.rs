//! Centered metric projection with orthonormal frames and geometric facing tests.

use std::f64::consts::PI;

use crate::error::ModelError;
use crate::math::{Vec3D, add, cross, dot, is_finite, mul_scalar, normalize, sub};
use crate::ops::invalid;
use crate::recipe::DecalProjection;

pub(super) enum Projection {
    Planar {
        origin: Vec3D,
        u: Vec3D,
        v: Vec3D,
        facing: Vec3D,
        width: f64,
        height: f64,
        depth: f64,
        front_only: bool,
    },
    Cylindrical {
        origin: Vec3D,
        axis: Vec3D,
        zero: Vec3D,
        tangent: Vec3D,
        angle: f64,
        height: f64,
        min_radius: f64,
        max_radius: f64,
        front_only: bool,
    },
}

impl Projection {
    pub(super) fn new(definition: &DecalProjection) -> Result<Self, ModelError> {
        match *definition {
            DecalProjection::Planar {
                origin,
                u_axis,
                v_axis,
                width_m,
                height_m,
                max_depth_m,
                front_facing_only,
            } => {
                if !is_finite(origin) || ![width_m, height_m, max_depth_m].into_iter().all(positive)
                {
                    return Err(invalid(
                        "planar decal requires a finite origin and positive finite width, height, and depth",
                    ));
                }
                let [u, v, facing] = orthonormal_axes(u_axis, v_axis).ok_or_else(|| {
                    invalid("planar decal requires finite non-collinear u_axis and v_axis")
                })?;
                Ok(Self::Planar {
                    origin,
                    u,
                    v,
                    facing,
                    width: width_m,
                    height: height_m,
                    depth: max_depth_m,
                    front_only: front_facing_only,
                })
            }
            DecalProjection::Cylindrical {
                axis_origin,
                axis_dir,
                zero_angle_dir,
                angular_span_deg,
                height_m,
                min_radius_m,
                max_radius_m,
                front_facing_only,
            } => {
                if !is_finite(axis_origin) || !positive(height_m) {
                    return Err(invalid(
                        "cylindrical decal requires a finite axis origin and positive finite height",
                    ));
                }
                if !positive(angular_span_deg) || angular_span_deg > 360.0 {
                    return Err(invalid(
                        "cylindrical decal angular span must be in (0, 360]",
                    ));
                }
                if !min_radius_m.is_finite()
                    || !max_radius_m.is_finite()
                    || min_radius_m < 0.0
                    || min_radius_m >= max_radius_m
                {
                    return Err(invalid(
                        "cylindrical decal requires 0 <= min_radius_m < max_radius_m with finite radii",
                    ));
                }
                let [axis, zero, tangent] = orthonormal_axes(axis_dir, zero_angle_dir)
                    .ok_or_else(|| {
                        invalid("cylindrical decal requires finite non-collinear axis_dir and zero_angle_dir")
                    })?;
                Ok(Self::Cylindrical {
                    origin: axis_origin,
                    axis,
                    zero,
                    tangent,
                    angle: angular_span_deg,
                    height: height_m,
                    min_radius: min_radius_m,
                    max_radius: max_radius_m,
                    front_only: front_facing_only,
                })
            }
        }
    }

    pub(super) fn uv(&self, position: Vec3D, normal: Vec3D) -> Option<[f64; 2]> {
        match *self {
            Self::Planar {
                origin,
                u,
                v,
                facing,
                width,
                height,
                depth,
                front_only,
            } => {
                let relative = sub(position, origin);
                if !((-depth..=depth).contains(&dot(relative, facing))
                    && (!front_only || dot(normal, facing) > 0.0))
                {
                    return None;
                }
                Some([
                    centered(dot(relative, u), width)?,
                    centered(dot(relative, v), height)?,
                ])
            }
            Self::Cylindrical {
                origin,
                axis,
                zero,
                tangent,
                angle,
                height,
                min_radius,
                max_radius,
                front_only,
            } => {
                let relative = sub(position, origin);
                let v = centered(dot(relative, axis), height)?;
                let x = dot(relative, zero);
                let y = dot(relative, tangent);
                let radius = x.hypot(y);
                if radius == 0.0 || !(min_radius..=max_radius).contains(&radius) {
                    return None;
                }
                if front_only {
                    let outward = add(
                        mul_scalar(zero, x / radius),
                        mul_scalar(tangent, y / radius),
                    );
                    let faces_outward = dot(normal, outward) > 0.0;
                    if !faces_outward {
                        return None;
                    }
                }
                // Evaluate on the actual 3D point. The seam lies opposite the
                // authored zero direction, with both signed zeros mapping there alike.
                let radians = y.atan2(x);
                let degrees = if radians >= PI {
                    -180.0
                } else {
                    radians.to_degrees()
                };
                Some([centered(degrees, angle)?, v])
            }
        }
    }
}

fn orthonormal_axes(primary: Vec3D, secondary: Vec3D) -> Option<[Vec3D; 3]> {
    let first = normalize(primary)?;
    let normal = normalize(cross(first, normalize(secondary)?))?;
    let second = normalize(cross(normal, first))?;
    Some([first, second, cross(first, second)])
}

fn centered(distance: f64, extent: f64) -> Option<f64> {
    let offset = distance / extent;
    (-0.5..=0.5).contains(&offset).then_some(0.5 + offset)
}

fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}
