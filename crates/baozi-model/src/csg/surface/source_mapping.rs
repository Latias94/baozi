use crate::material::UvScaleMode;
use crate::math::{
    Mat4D, Vec3D, add, cross, dot, length, mul_scalar, normalize, position_key, sub,
    transform_normal_from_inverse, transform_point,
};
use crate::mesh::EdgeMarks;
use crate::{ModelError, ModelErrorKind};

use super::{RawRun, SourceNormals, SourceTriangle};

#[derive(Clone, Copy)]
pub(super) enum Location {
    Corner(usize),
    Edge(usize, f64),
    Interior,
}

impl Location {
    fn on_side(self, side: usize) -> bool {
        match self {
            Self::Corner(corner) => corner == side || corner == (side + 1) % 3,
            Self::Edge(edge, _) => edge == side,
            Self::Interior => false,
        }
    }
}

pub(super) struct SourceMapping<'a> {
    source: &'a SourceTriangle,
    placed: [Vec3D; 3],
    rounding: [Vec3D; 3],
    edges: [[usize; 2]; 3],
}

impl<'a> SourceMapping<'a> {
    pub(super) fn new(source: &'a SourceTriangle, mat: &Mat4D) -> Self {
        let placed = source.local_positions.map(|p| transform_point(mat, p));
        let rounding = source.local_positions.map(|p| {
            std::array::from_fn(|i| {
                let row = mat[i];
                let products = [row[0] * p[0], row[1] * p[1], row[2] * p[2]];
                8.0 * f64::EPSILON
                    * (products.into_iter().map(f64::abs).sum::<f64>() + row[3].abs())
            })
        });
        let edges = std::array::from_fn(|side| {
            let mut ends = [side, (side + 1) % 3];
            // Neighboring source triangles must parameterize their common edge
            // in the same direction, even when their two UV charts differ.
            ends.sort_unstable_by_key(|&i| position_key(source.local_positions[i]));
            ends
        });
        Self {
            source,
            placed,
            rounding,
            edges,
        }
    }

    pub(super) fn locate(&self, point: Vec3D) -> Location {
        if let Some(corner) = self.placed.iter().position(|&p| p == point) {
            return Location::Corner(corner);
        }
        for side in 0..3 {
            if let Some(t) = self.edge_parameter(side, point, false) {
                return Location::Edge(side, t);
            }
        }
        // A backend transform can differ from ours by a few rounded operations.
        // Snap only an unambiguous original corner, then test source segments.
        let mut corners = (0..3).filter(|&i| {
            sub(point, self.placed[i])
                .into_iter()
                .zip(self.rounding[i])
                .all(|(delta, error)| delta.abs() <= error)
        });
        if let (Some(corner), None) = (corners.next(), corners.next()) {
            return Location::Corner(corner);
        }
        for side in 0..3 {
            if let Some(t) = self.edge_parameter(side, point, true) {
                return Location::Edge(side, t);
            }
        }
        Location::Interior
    }

    fn edge_parameter(&self, side: usize, point: Vec3D, rounded: bool) -> Option<f64> {
        let [a, b] = self.edges[side];
        let origin = self.placed[a];
        let edge = sub(self.placed[b], origin);
        let offset = sub(point, origin);
        let axis = dominant_axis(edge);
        let t = offset[axis] / edge[axis];
        if !t.is_finite() {
            return None;
        }
        let error = if rounded {
            std::array::from_fn(|i| {
                self.rounding[a][i].max(self.rounding[b][i])
                    + 8.0 * f64::EPSILON * point[i].abs().max(edge[axis].abs())
            })
        } else {
            [0.0; 3]
        };
        let tolerance = error[axis] / edge[axis].abs();
        if t < -tolerance || t > 1.0 + tolerance {
            return None;
        }
        let opposite = sub(self.placed[(side + 2) % 3], origin);
        let opposite_t = opposite[axis] / edge[axis];
        let altitude = (0..3)
            .filter(|&i| i != axis)
            .map(|i| (opposite[i] - edge[i] * opposite_t).abs())
            .fold(0.0, f64::max);
        (0..3)
            .filter(|&i| i != axis)
            .all(|i| {
                let residual = (offset[i] - edge[i] * t).abs();
                let limit = error[i] + (edge[i] / edge[axis]).abs() * error[axis];
                // The error bound must stay below the triangle's own altitude.
                residual <= limit.min(0.25 * altitude)
            })
            .then_some(t.clamp(0.0, 1.0))
    }

    pub(super) fn side_marks(&self, locations: [Location; 3]) -> [EdgeMarks; 3] {
        std::array::from_fn(|start| {
            let end = (start + 1) % 3;
            (0..3)
                .find(|&side| locations[start].on_side(side) && locations[end].on_side(side))
                .map_or_else(EdgeMarks::default, |side| self.source.edge_marks[side])
        })
    }

    pub(super) fn uv(
        &self,
        location: Location,
        point: Vec3D,
        world_to_local: &Mat4D,
        effective: &Mat4D,
    ) -> [f32; 2] {
        let source = self.source;
        if source.meta.uv_scale_mode == UvScaleMode::WorldTexelDensity
            && source.meta.uv_basis.is_some()
        {
            let local = match location {
                Location::Corner(i) => source.local_positions[i],
                Location::Edge(side, t) => {
                    let [a, b] = self.edges[side].map(|i| source.local_positions[i]);
                    std::array::from_fn(|i| a[i] + t * (b[i] - a[i]))
                }
                Location::Interior => transform_point(world_to_local, point),
            };
            return source
                .meta
                .metric_uv(local, effective)
                .expect("world-density basis");
        }
        match location {
            Location::Corner(i) => source.local_uvs[i],
            Location::Edge(side, t) => {
                let [a, b] = self.edges[side].map(|i| source.local_uvs[i].map(f64::from));
                std::array::from_fn(|i| (a[i] + t * (b[i] - a[i])) as f32)
            }
            Location::Interior => interpolate_uv(source, transform_point(world_to_local, point)),
        }
    }

    pub(super) fn normal(
        &self,
        normals: SourceNormals,
        location: Location,
        point: Vec3D,
        run: &RawRun<'_>,
        world_to_local: &Mat4D,
        backside: bool,
    ) -> Result<Option<[f32; 3]>, ModelError> {
        let [a, b, c] = self.source.local_positions;
        let area = cross(sub(b, a), sub(c, a));
        let geometric = normalize(area).expect("validated source triangle");
        let weights = match location {
            Location::Corner(i) => std::array::from_fn(|j| f64::from(j == i)),
            Location::Edge(side, t) => {
                let [a, b] = self.edges[side];
                let mut weights = [0.0; 3];
                weights[a] = 1.0 - t;
                weights[b] = t;
                weights
            }
            Location::Interior => {
                let local = transform_point(world_to_local, point);
                let [s, t] = triangle_coordinates(self.source, local);
                let weights = [1.0 - s - t, s, t];
                let extent = length(sub(b, a)).max(length(sub(c, a)));
                if !weights
                    .into_iter()
                    .all(|w| (-1e-8..=1.0 + 1e-8).contains(&w))
                    || dot(geometric, sub(local, a)).abs() > 1e-8 * extent
                {
                    return Ok(None);
                }
                weights.map(|w| w.clamp(0.0, 1.0))
            }
        };
        if !normals
            .authored
            .into_iter()
            .zip(weights)
            .any(|(authored, w)| authored && w > 0.0)
        {
            return Ok(None);
        }
        let direction = normals
            .shading
            .into_iter()
            .zip(weights)
            .fold([0.0; 3], |sum, (normal, weight)| {
                add(sum, mul_scalar(normal.map(f64::from), weight))
            });
        let normal =
            transform_normal_from_inverse(&run.effective_inverse, direction).ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::CsgError,
                    "Boolean interpolation produced an invalid corner normal",
                )
            })?;
        let sign = if backside { -1.0 } else { 1.0 };
        Ok(Some(normal.map(|v| (sign * v) as f32)))
    }
}

fn dominant_axis(v: Vec3D) -> usize {
    (0..3)
        .max_by(|&i, &j| v[i].abs().total_cmp(&v[j].abs()))
        .unwrap()
}

fn interpolate_uv(source: &SourceTriangle, local: Vec3D) -> [f32; 2] {
    let [s, t] = triangle_coordinates(source, local);
    std::array::from_fn(|i| {
        let [a, b, c] = source.local_uvs.map(|uv| f64::from(uv[i]));
        (a + s * (b - a) + t * (c - a)) as f32
    })
}

fn triangle_coordinates(source: &SourceTriangle, local: Vec3D) -> [f64; 2] {
    let [origin, second, third] = source.local_positions;
    let b = sub(second, origin);
    let c = sub(third, origin);
    let offset = sub(local, origin);
    let area = cross(b, c);
    let axis = dominant_axis(area);
    [
        cross(offset, c)[axis] / area[axis],
        cross(b, offset)[axis] / area[axis],
    ]
}

#[cfg(test)]
#[path = "../../../tests/m9_csg_recovery/source_mapping.rs"]
mod tests;
