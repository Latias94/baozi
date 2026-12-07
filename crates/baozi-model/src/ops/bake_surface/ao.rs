//! Deterministic Fibonacci hemisphere AO with local-space triangle intersections.

use std::f64::consts::{PI, TAU};

use crate::error::ModelError;
use crate::math::{Vec3D, dot, is_finite, length, mul_scalar, orthonormal_frame, sub};
use crate::ops::surface_atlas::SurfaceTriangle;
use crate::recipe::CavityAoSpec;
use crate::socket::Aabb64;

use super::bvh::{Bvh, Entry, bounds};
use super::{Work, in_unit_interval, invalid};

pub(super) struct AmbientOcclusion {
    triangles: Bvh<[Vec3D; 3]>,
    directions: Vec<Vec3D>,
    origin_offset: f64,
    max_distance: f64,
}

impl AmbientOcclusion {
    pub(super) fn validate(spec: &CavityAoSpec) -> Result<(), ModelError> {
        if !in_unit_interval(spec.ao_darkening) {
            return Err(invalid("cavity_ao.ao_darkening must be within 0..=1"));
        }
        if !in_unit_interval(spec.ao_roughness_boost) {
            return Err(invalid("cavity_ao.ao_roughness_boost must be within 0..=1"));
        }
        if !(4..=32).contains(&spec.ray_samples) {
            return Err(invalid("cavity_ao.ray_samples must be within 4..=32"));
        }
        if !spec.max_distance_m.is_finite() || spec.max_distance_m <= 0.0 {
            return Err(invalid(
                "cavity_ao.max_distance_m must be finite and positive",
            ));
        }
        if offset_limit(spec.max_distance_m) <= 0.0 {
            return Err(invalid(
                "cavity_ao.max_distance_m is too small for a positive ray offset",
            ));
        }
        Ok(())
    }

    pub(super) fn new(
        triangles: &[SurfaceTriangle],
        spec: &CavityAoSpec,
        work: &mut Work<'_, '_>,
    ) -> Result<Self, ModelError> {
        let mut entries = work.vec(triangles.len())?;
        for (id, triangle) in triangles.iter().enumerate() {
            work.step(1)?;
            let geometry = triangle.positions;
            if !geometry.into_iter().all(is_finite) {
                return Err(invalid("AO triangles must have finite positions"));
            }
            entries.push(Entry {
                id,
                bounds: bounds(geometry),
                geometry,
            });
        }
        let triangles = Bvh::build(entries, work)?;
        let diagonal = triangles
            .bounds()
            .map_or(0.0, |b| length(sub(b.max, b.min)));
        if !diagonal.is_finite() {
            return Err(invalid(
                "AO requires a finite local mesh bounding box diagonal",
            ));
        }
        let origin_offset = (1e-5 * diagonal.max(1.0)).min(offset_limit(spec.max_distance_m));
        let directions = fibonacci_hemisphere(spec.ray_samples, work)?;
        Ok(Self {
            triangles,
            directions,
            origin_offset,
            max_distance: spec.max_distance_m,
        })
    }

    pub(super) fn sample(
        &self,
        triangle: usize,
        point: Vec3D,
        normal: Vec3D,
        pixel: [usize; 2],
        work: &mut Work<'_, '_>,
    ) -> Result<f32, ModelError> {
        if triangle >= self.triangles.len() {
            return Err(invalid("AO sample triangle ID is out of range"));
        }
        work.step(1)?;
        let sideways = normal[0].abs().max(normal[1].abs());
        let guide = if normal[2].abs() <= 2.0 * sideways {
            [0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let [bitangent, normal, tangent] = orthonormal_frame(normal, guide)
            .ok_or_else(|| invalid("AO sample requires a finite, nonzero geometric normal"))?;
        let offset = mul_scalar(normal, self.origin_offset);
        let (sine, cosine) = azimuth(pixel).sin_cos();
        let tangent_rotated: Vec3D =
            std::array::from_fn(|axis| cosine * tangent[axis] + sine * bitangent[axis]);
        let bitangent_rotated: Vec3D =
            std::array::from_fn(|axis| cosine * bitangent[axis] - sine * tangent[axis]);

        let mut visible = 0;
        for &local in &self.directions {
            work.step(1)?;
            let direction = std::array::from_fn(|axis| {
                dot(
                    local,
                    [tangent_rotated[axis], bitangent_rotated[axis], normal[axis]],
                )
            });
            let mut ray = Ray::new(point, offset, direction, self.max_distance);
            let hit = self.triangles.any(
                &mut ray,
                work,
                |ray, bounds| ray.overlaps(bounds),
                |ray, entry| entry.id != triangle && ray.hits(entry.geometry),
            )?;
            visible += u32::from(!hit);
        }
        Ok(visible as f32 / self.directions.len() as f32)
    }
}

fn azimuth([x, y]: [usize; 2]) -> f64 {
    TAU * (52.9829189 * (0.06711056 * x as f64 + 0.00583715 * y as f64).fract()).fract()
}

fn offset_limit(max_distance: f64) -> f64 {
    // One representable step inside the strict ten-percent limit.
    (0.1 * max_distance).next_down()
}

fn fibonacci_hemisphere(count: u32, work: &mut Work<'_, '_>) -> Result<Vec<Vec3D>, ModelError> {
    let mut directions = work.vec(count as usize)?;
    let golden_angle = PI * (3.0 - 5.0_f64.sqrt());
    for i in 0..count {
        work.step(1)?;
        let height = (f64::from(i) + 0.5) / f64::from(count);
        let radius = (1.0 - height * height).sqrt();
        let (sin, cos) = (golden_angle * f64::from(i)).sin_cos();
        directions.push([radius * cos, radius * sin, height]);
    }
    Ok(directions)
}

struct Ray {
    point: Vec3D,
    offset: Vec3D,
    direction: Vec3D,
    max_distance: f64,
    axes: [usize; 3],
    shear: Vec3D,
}

impl Ray {
    fn new(point: Vec3D, offset: Vec3D, direction: Vec3D, max_distance: f64) -> Self {
        let z = (1..3).fold(0, |z, axis| {
            if direction[axis].abs() > direction[z].abs() {
                axis
            } else {
                z
            }
        });
        let x = (z + 1) % 3;
        let y = (z + 2) % 3;
        let axes = [x, y, z];
        let inverse = direction[z].recip();
        let shear = [-direction[x] * inverse, -direction[y] * inverse, inverse];
        Self {
            point,
            offset,
            direction,
            max_distance,
            axes,
            shear,
        }
    }

    fn relative(&self, axis: usize, coordinate: f64) -> f64 {
        // Apply the bias after rebasing so it survives at large coordinates.
        (coordinate - self.point[axis]) - self.offset[axis]
    }

    fn overlaps(&self, bounds: &Aabb64) -> bool {
        let mut near: f64 = 0.0;
        let mut far = self.max_distance;
        for axis in 0..3 {
            let lo = self.relative(axis, bounds.min[axis]);
            let hi = self.relative(axis, bounds.max[axis]);
            let direction = self.direction[axis];
            if direction == 0.0 {
                if lo > 0.0 || hi < 0.0 {
                    return false;
                }
                continue;
            }
            let a = lo / direction;
            let b = hi / direction;
            // Round outward so a shared edge or vertex can reach the triangle test.
            near = near.max(a.min(b).next_down());
            far = far.min(a.max(b).next_up());
            if near > far {
                return false;
            }
        }
        true
    }

    fn hits(&self, triangle: [Vec3D; 3]) -> bool {
        // Shear along the dominant direction, reducing the hit test to 2D edge
        // functions. Opposite uses of a shared edge have identical magnitudes.
        let [a, b, c] = triangle.map(|point| {
            let [x, y, z] = self.axes.map(|axis| self.relative(axis, point[axis]));
            [
                x + self.shear[0] * z,
                y + self.shear[1] * z,
                self.shear[2] * z,
            ]
        });
        let u = b[0] * c[1] - b[1] * c[0];
        let v = c[0] * a[1] - c[1] * a[0];
        let w = a[0] * b[1] - a[1] * b[0];
        if u.min(v).min(w) < 0.0 && u.max(v).max(w) > 0.0 {
            return false;
        }
        let determinant = u + v + w;
        if determinant == 0.0 {
            return false;
        }
        let distance = dot([u, v, w], [a[2], b[2], c[2]]) / determinant;
        distance > 0.0 && distance <= self.max_distance
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_hits_on_either_diagonal_with_either_winding() {
        let [a, b, c, d] = [
            [-1.0, -1.0, 2.0],
            [1.0, -1.0, 2.0],
            [1.0, 1.0, 2.0],
            [-1.0, 1.0, 2.0],
        ];
        let far = Ray::new([0.0; 3], [0.0; 3], [0.0, 0.0, 1.0], 2.0);
        let near = Ray::new([0.0; 3], [0.0; 3], [0.0, 0.0, 1.0], 2.0_f64.next_down());
        for triangle in [[a, b, c], [c, d, a], [a, b, d], [b, c, d]] {
            let [a, b, c] = triangle;
            assert!(far.overlaps(&bounds(triangle)));
            assert!(far.hits(triangle));
            assert!(far.hits([a, c, b]));
            assert!(!near.hits(triangle));
        }
    }

    #[test]
    fn ray_origin_bias_survives_large_local_coordinates() {
        let point = [1_099_511_627_776.0_f64, 0.0, 0.0];
        let wall = point[0].next_up().next_up();
        let triangle = [[wall, -1.0, -1.0], [wall, 1.0, -1.0], [wall, 0.0, 1.0]];
        let ray = Ray::new(point, [1e-5, 0.0, 0.0], [1.0, 0.0, 0.0], 0.00048);
        assert!(ray.overlaps(&bounds(triangle)));
        assert!(ray.hits(triangle));
    }
}
