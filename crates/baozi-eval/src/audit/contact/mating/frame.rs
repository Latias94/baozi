use baozi_core::NodeId;

use crate::WidePose;

use super::super::control::{Work, WorkResult};
use super::super::math::{Bounds, Point, add_scaled, cross, dot, norm, normalize, scale, sub};
use super::super::predicates::orient3d;
use super::super::report::ContactClassification;
use super::polygons::Footprint;
use super::{ContactMatingExemption, MatingWork};

const FRAME_TOLERANCE: f64 = 1e-6;
// Vertical skirts quantized through CSG booleans or f32 glTF export can tilt
// by ~1e-5..1e-4 rad (~0.005 deg) without ceasing to be vertical walls.
const SKIRT_COS_TOLERANCE: f64 = 1e-3;

pub(super) struct LocalFrame {
    pub(super) node: NodeId,
    pub(super) point: Point,
    pub(super) normal: Point,
    pub(super) u: Point,
    pub(super) v: Point,
    pub(super) min: [f64; 2],
    pub(super) max: [f64; 2],
    pub(super) gap: f64,
    pub(super) band: f64,
}

impl From<&ContactMatingExemption> for LocalFrame {
    fn from(value: &ContactMatingExemption) -> Self {
        Self {
            node: value.reference_node,
            point: value.plane_point_local,
            normal: value.plane_normal_local,
            u: value.u_axis_local,
            v: value.v_axis_local,
            min: value.footprint_min_uv,
            max: value.footprint_max_uv,
            gap: value.expected_gap_meters,
            band: value.band_tolerance_meters,
        }
    }
}

pub(super) struct WorldFrame {
    point: Point,
    normal: Point,
    extrusion: Point,
    duals: [Point; 2],
    tangents: [Point; 2],
    min: [f64; 2],
    max: [f64; 2],
    gap: f64,
    band: f64,
    pub(super) footprint: Footprint,
}

impl LocalFrame {
    pub(super) fn to_world(&self, wide: &WidePose<'_>, units: f64) -> Option<WorldFrame> {
        if !self.gap.is_finite()
            || !self.band.is_finite()
            || self.band < 0.0
            || !self.min.into_iter().chain(self.max).all(f64::is_finite)
            || (0..2).any(|axis| self.min[axis] > self.max[axis])
        {
            return None;
        }
        if ![self.point, self.normal, self.u, self.v]
            .into_iter()
            .flatten()
            .all(f64::is_finite)
        {
            return None;
        }
        // Allow rounding in frames authored or delivered through f32 coordinates.
        if [self.normal, self.u, self.v]
            .into_iter()
            .any(|axis| (norm(axis) - 1.0).abs() > FRAME_TOLERANCE)
            || [
                dot(self.normal, self.u),
                dot(self.normal, self.v),
                dot(self.u, self.v),
            ]
            .into_iter()
            .any(|product| product.abs() > FRAME_TOLERANCE)
        {
            return None;
        }
        let [xx, yy, zz, translation] =
            wide.world_columns(self.node)?.map(|[x, y, z, _]| [x, y, z]);
        let columns = [xx, yy, zz];
        let lengths = columns.map(norm);
        let [Some(x), Some(y), Some(z)] = columns.map(normalize) else {
            return None;
        };
        let cofactors = [cross(y, z), cross(z, x), cross(x, y)];
        let determinant = dot(x, cofactors[0]);
        if determinant.abs() <= 1e-12 || !lengths.into_iter().all(f64::is_finite) {
            return None;
        }
        let apply = |basis: [Point; 3], vector: Point, start: Point| {
            basis
                .into_iter()
                .zip(vector)
                .fold(start, |value, (axis, coordinate)| {
                    add_scaled(value, axis, coordinate)
                })
        };
        let inverse_scaled_normal = std::array::from_fn(|axis| self.normal[axis] / lengths[axis]);
        let normal = normalize(scale(
            apply(cofactors, inverse_scaled_normal, [0.0; 3]),
            determinant.signum(),
        ))?;
        let extrusion = apply(columns, self.normal, [0.0; 3]);
        let point = scale(apply(columns, self.point, translation), units);
        let u = scale(apply(columns, self.u, [0.0; 3]), units);
        let v = scale(apply(columns, self.v, [0.0; 3]), units);
        let un = normalize(u)?;
        let vn = normalize(v)?;
        let dual_u = cross(vn, normal);
        let dual_v = cross(normal, un);
        let duals = [
            scale(dual_u, dot(dual_u, u).recip()),
            scale(dual_v, dot(dual_v, v).recip()),
        ];
        let padding = duals.map(|axis| norm(axis) * self.band);
        let min = std::array::from_fn(|axis| self.min[axis] - padding[axis]);
        let max = std::array::from_fn(|axis| self.max[axis] + padding[axis]);
        if extrusion == [0.0; 3]
            || !duals
                .into_iter()
                .flatten()
                .chain(point)
                .chain(extrusion)
                .chain(min)
                .chain(max)
                .all(f64::is_finite)
        {
            return None;
        }
        Some(WorldFrame {
            point,
            normal,
            extrusion,
            duals,
            tangents: [u, v],
            min,
            max,
            gap: self.gap,
            band: self.band,
            footprint: Footprint::default(),
        })
    }
}

impl WorldFrame {
    pub(super) fn max_gap(&self) -> f64 {
        (self.gap + self.band).min(f64::MAX)
    }

    pub(super) fn proof_radius(
        &self,
        classification: ContactClassification,
        contact_tolerance: f64,
        distance: f64,
    ) -> f64 {
        // Cap the band padding by the gap so a wide declaration band cannot
        // draw distant surfaces into proof of a tight mating.
        let radius = self.gap.max(distance) + self.band.min(self.gap) + contact_tolerance;
        let allowed = if classification == ContactClassification::NearGap {
            // Positive-gap proof ends at the far edge of the declared band.
            // Back faces beyond that edge do not belong to the interface.
            (self.gap + self.band).max(distance)
        } else {
            f64::MAX
        };
        radius.min(allowed).min(f64::MAX)
    }

    pub(super) fn eligible(&self, classification: ContactClassification, distance: f64) -> bool {
        self.gap >= 0.0
            && match classification {
                ContactClassification::Contact => self.gap <= self.band,
                ContactClassification::NearGap => {
                    self.gap > 0.0 && (distance - self.gap).abs() <= self.band
                }
                _ => false,
            }
    }

    pub(super) fn matches(
        &self,
        target: Point,
        child: Point,
        distance: f64,
        budget: &mut MatingWork,
        work: &mut Work<'_>,
    ) -> WorkResult<bool> {
        let target_relative = sub(target, self.point);
        let child_relative = sub(child, self.point);
        if !(dot(target_relative, self.normal).abs() <= self.band
            && (dot(child_relative, self.normal) - self.gap).abs() <= self.band
            && (dot(sub(child, target), self.normal) - self.gap).abs() <= self.band
            && (distance - self.gap).abs() <= self.band)
        {
            return Ok(false);
        }
        for relative in [target_relative, child_relative] {
            let uv = self.duals.map(|dual| dot(relative, dual));
            if !(0..2).all(|axis| (self.min[axis]..=self.max[axis]).contains(&uv[axis]))
                || !self
                    .footprint
                    .contains(uv, self.tangents, self.band, budget, work)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn covers_region(
        &self,
        target: [Point; 3],
        child: [Point; 3],
        limit: f64,
        footprint_limit: Option<f64>,
    ) -> bool {
        let axes = [self.duals[0], self.duals[1], self.normal];
        let triangles = [target, child];
        let projected = triangles.map(|triangle| {
            triangle.map(|point| {
                let relative = sub(point, self.point);
                axes.map(|axis| dot(relative, axis))
            })
        });
        let [target, child] = projected.map(Bounds::of);
        let mut reach = axes.map(|axis| (limit * norm(axis).next_up()).next_up());
        if let Some(closest) = footprint_limit {
            // Bound the footprint of closest approaches. Across an intentional
            // air gap, most of this distance can be along the mating normal.
            // Individual feature witnesses are still checked across the full band.
            let height_gap = (target.min[2] - child.max[2]).max(child.min[2] - target.max[2]);
            let error =
                Bounds::of(triangles.into_iter().flatten().chain([self.point])).error_bound();
            let height = ((height_gap - error) / norm(self.normal).next_up()).clamp(0.0, closest);
            let lateral = (closest - height).sqrt() * (closest + height).sqrt() + error;
            for (reach, dual) in reach.iter_mut().zip(self.duals) {
                *reach = (lateral * norm(dual).next_up()).next_up();
            }
        }
        if limit < 0.0
            || !projected
                .into_iter()
                .flatten()
                .flatten()
                .chain(reach)
                .all(f64::is_finite)
        {
            return false;
        }

        // An affine projection takes its extrema at the vertices. Any nearby point
        // must also be within the opposing projection expanded by limit * |axis|.
        let nearby = |own: Bounds, other: Bounds| Bounds {
            min: std::array::from_fn(|axis| {
                own.min[axis].max((other.min[axis] - reach[axis]).next_down())
            }),
            max: std::array::from_fn(|axis| {
                own.max[axis].min((other.max[axis] + reach[axis]).next_up())
            }),
        };
        let overlap_regions = |a, b| {
            let regions = [nearby(a, b), nearby(b, a)];
            regions
                .iter()
                .all(|region| (0..3).all(|axis| region.min[axis] <= region.max[axis]))
                .then_some(regions)
        };
        let Some(regions) = overlap_regions(target, child) else {
            return true;
        };
        // A tall skirt may extend far along a projected axis after a nonuniform
        // transform. Clip by the opposing normal range before bounding its UVs.
        let [Some(target), Some(child)] = std::array::from_fn(|side| {
            let region = regions[side];
            clip_heights(projected[side], region.min[2], region.max[2])
        }) else {
            return false;
        };
        let Some(regions) = overlap_regions(target, child) else {
            return true;
        };

        let mut facing = [false; 2];
        for (side, region) in regions.into_iter().enumerate() {
            if (0..2)
                .any(|axis| region.min[axis] < self.min[axis] || region.max[axis] > self.max[axis])
            {
                return false;
            }
            // A skirt parallel to the transformed local normal collapses to an edge
            // in the authored UV plane even if nonuniform scaling skews it in world
            // space. Allow CSG / f32 rounding within SKIRT_COS_TOLERANCE of parallel so
            // drilled bores and cavities are not mistaken for horizontal mating faces;
            // feature witnesses still check every plane and gap band.
            let [a, b, c] = triangles[side];
            let ab = sub(b, a);
            let ac = sub(c, a);
            let Ok(area) = orient3d(ab, ac, self.extrusion, [0.0; 3]) else {
                return false;
            };
            let skirt_limit = norm(cross(ab, ac)) * norm(self.extrusion) * SKIRT_COS_TOLERANCE;
            facing[side] = !skirt_limit.is_finite() || area.abs() > skirt_limit;
            let expected = [0.0, self.gap][side];
            if facing[side]
                && [region.min[2], region.max[2]]
                    .into_iter()
                    .any(|height| (height - expected).abs() > self.band)
            {
                return false;
            }
        }
        if facing == [true; 2] {
            let [target, child] = regions;
            let gap = [child.min[2] - target.max[2], child.max[2] - target.min[2]];
            return gap
                .into_iter()
                .all(|value| (value - self.gap).abs() <= self.band);
        }
        true
    }
}

fn clip_heights(points: [Point; 3], low: f64, high: f64) -> Option<Bounds> {
    let mut bounds = Bounds::of(
        points
            .into_iter()
            .filter(|point| (low..=high).contains(&point[2])),
    );
    // The clipped polygon's vertices are original vertices or edge intersections
    // with one of the two planes. Only the two projected coordinates need interpolation.
    for (a, b) in [
        (points[0], points[1]),
        (points[1], points[2]),
        (points[2], points[0]),
    ] {
        let (start, end) = if a[2] <= b[2] { (a, b) } else { (b, a) };
        for height in [low, high] {
            if start[2] < height && height < end[2] {
                let span = end[2] - start[2];
                if !span.is_finite() {
                    return None;
                }
                let t = (height - start[2]) / span;
                for axis in 0..2 {
                    let value = (end[axis] - start[axis]).mul_add(t, start[axis]);
                    if !value.is_finite() {
                        return None;
                    }
                    let error = (8.0 * f64::EPSILON) * start[axis].abs().max(end[axis].abs());
                    bounds.min[axis] = bounds.min[axis].min((value - error).next_down());
                    bounds.max[axis] = bounds.max[axis].max((value + error).next_up());
                }
            }
        }
    }
    bounds.min[2] = low;
    bounds.max[2] = high;
    bounds
        .min
        .into_iter()
        .chain(bounds.max)
        .all(f64::is_finite)
        .then_some(bounds)
}
