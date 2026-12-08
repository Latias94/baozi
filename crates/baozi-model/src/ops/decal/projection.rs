//! Centered metric projection with orthonormal frames and geometric facing tests.

use std::f64::consts::PI;

use crate::error::ModelError;
use crate::math::{Vec3D, add, cross, dot, is_finite, mul_scalar, normalize, sub};
use crate::ops::invalid;
use crate::ops::surface_atlas::SurfaceTriangle;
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

    /// One unit of the shorter projected dimension, expressed along each UV axis.
    pub(super) fn short_side_uv(&self) -> [f64; 2] {
        match *self {
            Self::Planar { width, height, .. } => {
                let short_side = width.min(height);
                [short_side / width, short_side / height]
            }
            Self::Cylindrical {
                angle,
                height,
                min_radius,
                max_radius,
                ..
            } => {
                let arc = angle.to_radians() * min_radius.midpoint(max_radius);
                let aspect = if arc.is_normal() {
                    arc / height
                } else {
                    // Evaluate the ratio without forming an out-of-range arc length.
                    let factor = (1.0 + min_radius / max_radius) * (PI / 360.0);
                    (max_radius.log2() - height.log2() + angle.log2() + factor.log2()).exp2()
                };
                [aspect.max(1.0).recip(), aspect.min(1.0)]
            }
        }
    }

    pub(super) fn metric_extent(&self) -> [f64; 2] {
        match *self {
            Self::Planar { width, height, .. } => [width, height],
            Self::Cylindrical {
                angle,
                height,
                min_radius,
                max_radius,
                ..
            } => [angle.to_radians() * min_radius.midpoint(max_radius), height],
        }
    }

    pub(super) fn raster_size(&self, density: u32) -> [u32; 2] {
        let ratios = match *self {
            Self::Planar { width, height, .. } => {
                let longest = width.max(height);
                [width / longest, height / longest]
            }
            Self::Cylindrical { .. } => {
                // Invert short-side UV scale to get relative pixel counts.
                let [u, v] = self.short_side_uv();
                let longest = u.max(v);
                [v / longest, u / longest]
            }
        };
        ratios.map(|ratio| (ratio * f64::from(density)).round().max(1.0) as u32)
    }

    pub(super) fn uv_steps(
        &self,
        position: Vec3D,
        triangle: &SurfaceTriangle,
        resolution: u32,
    ) -> [[f64; 2]; 2] {
        let [a, b, c] = triangle.uv0.map(|point| point.map(f64::from));
        let [du1, dv1] = [b[0] - a[0], b[1] - a[1]];
        let [du2, dv2] = [c[0] - a[0], c[1] - a[1]];
        let area = crate::ops::auto_uv::orient_robust(a, b, c) * f64::from(resolution);
        let [a, b, c] = triangle.positions;
        let e1 = sub(b, a);
        let e2 = sub(c, a);
        let steps = [[dv2, -dv1], [-du2, du1]].map(|[a, b]| {
            let step = add(mul_scalar(e1, a / area), mul_scalar(e2, b / area));
            match *self {
                Self::Planar {
                    u,
                    v,
                    width,
                    height,
                    ..
                } => [dot(step, u) / width, dot(step, v) / height],
                Self::Cylindrical {
                    origin,
                    axis,
                    zero,
                    tangent,
                    angle,
                    height,
                    ..
                } => {
                    let radial = sub(position, origin);
                    let [x, y] = [dot(radial, zero), dot(radial, tangent)];
                    let radius = x.hypot(y);
                    let around = add(
                        mul_scalar(tangent, x / radius),
                        mul_scalar(zero, -y / radius),
                    );
                    [
                        dot(step, around) / radius / angle.to_radians(),
                        dot(step, axis) / height,
                    ]
                }
            }
        });
        // A nearly singular chart can cover the whole projection in one texel.
        steps.map(|step| {
            step.map(|value| {
                if value.is_nan() {
                    0.0
                } else {
                    value.clamp(-2.0, 2.0)
                }
            })
        })
    }

    pub(super) fn v_delta(&self, edge: Vec3D) -> f64 {
        let (vertical, height) = match *self {
            Self::Planar { v, height, .. } => (v, height),
            Self::Cylindrical { axis, height, .. } => (axis, height),
        };
        dot(edge, vertical) / height
    }

    pub(super) fn may_target(&self, triangle: &SurfaceTriangle) -> bool {
        let Self::Planar {
            origin,
            u,
            v,
            facing,
            width,
            height,
            depth,
            front_only,
        } = *self
        else {
            return true;
        };
        if front_only && dot(triangle.normal, facing) <= 0.0 {
            return false;
        }
        // Allow for rounding during barycentric interpolation and projection.
        let scale = triangle
            .positions
            .iter()
            .flatten()
            .chain(&origin)
            .fold(0.0_f64, |largest, value| largest.max(value.abs()));
        let slack = (32.0 * f64::EPSILON * scale).max(f64::MIN_POSITIVE);
        let vertices = triangle.positions.map(|p| sub(p, origin));
        [(u, width * 0.5), (v, height * 0.5), (facing, depth)]
            .into_iter()
            .all(|(axis, half_extent)| {
                let limit = half_extent + slack;
                let projected = vertices.map(|p| dot(p, axis));
                !projected.iter().all(|p| p.is_finite() && *p > limit)
                    && !projected.iter().all(|p| p.is_finite() && *p < -limit)
            })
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
