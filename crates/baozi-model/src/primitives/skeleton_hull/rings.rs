use std::cmp::Ordering::Equal;

use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, add, cross, dot, is_finite, mul_scalar, normalize, sub};
use crate::mesh::PolyMesh;

use super::MAX_HULL_SEGMENTS;
use super::frames::Frame;

const MIN_TRIG_SCALE: f64 = 128.0;
const MAX_TRIG_SCALE: f64 = (1 << 20) as f64;

#[derive(Clone, Copy)]
pub(super) struct Ring {
    pub(super) start: usize,
    pub(super) center: Vec3D,
    pub(super) reversed: bool,
}

impl Ring {
    pub(super) fn append(
        positions: &mut Vec<Vec3D>,
        center: Vec3D,
        radius: [f64; 2],
        frame: Frame,
        samples: &[[f64; 2]],
        control: CsgControl<'_>,
        error: impl Fn(&str) -> ModelError,
    ) -> Result<Self, ModelError> {
        if !is_finite(center) || !radius.into_iter().all(f64::is_finite) {
            return Err(error("ring center or radii are not representable"));
        }
        let axes = [
            mul_scalar(frame.u, radius[0]),
            mul_scalar(frame.v, radius[1]),
        ];
        if !axes.into_iter().all(is_finite) {
            return Err(error("ring offsets exceed finite coordinate range"));
        }

        // Each coordinate is an integer affine combination on a binary lattice.
        // The three addends stay below 2^51 (plus the basis rounding error), so
        // binary64 stores the whole sum exactly. Even oblique rings are coplanar.
        let step: Vec3D = std::array::from_fn(|i| grid_step(center[i], axes[0][i], axes[1][i]));
        let origin: Vec3D = std::array::from_fn(|i| (center[i] / step[i]).round());
        let grid_axes = axes.map(|axis| std::array::from_fn::<_, 3, _>(|i| axis[i] / step[i]));
        let [u_steps, v_steps] =
            grid_axes.map(|axis| axis.into_iter().map(f64::abs).fold(0.0, f64::max));
        // Balance angular and basis precision when a small radius has few lattice
        // points, such as a narrow ellipse authored far from the coordinate origin.
        let trig_scale = u_steps
            .min(v_steps)
            .sqrt()
            .clamp(MIN_TRIG_SCALE, MAX_TRIG_SCALE)
            .round();
        let [u, v] = grid_axes.map(|axis| axis.map(|coordinate| (coordinate / trig_scale).round()));
        let start = positions.len();
        for &[cos, sin] in samples {
            control.check()?;
            let cos = (cos * trig_scale).round();
            let sin = (sin * trig_scale).round();
            let point = std::array::from_fn(|i| (origin[i] + cos * u[i] + sin * v[i]) * step[i]);
            if !is_finite(point) {
                return Err(error("ring positions exceed finite coordinate range"));
            }
            positions.push(point);
        }
        if !outward_convex(&positions[start..], frame.tangent, control)? {
            return Err(error(
                "ring is degenerate or loses its outward convex boundary at this precision",
            ));
        }
        Ok(Self {
            start,
            center: std::array::from_fn(|i| origin[i] * step[i]),
            reversed: false,
        })
    }

    pub(super) fn reversed(mut self) -> Self {
        self.reversed = !self.reversed;
        self
    }

    pub(super) fn index(self, offset: usize, segments: usize) -> usize {
        self.start
            + if self.reversed && offset != 0 {
                segments - offset
            } else {
                offset
            }
    }
}

fn grid_step(center: f64, u: f64, v: f64) -> f64 {
    let magnitude = center.abs().max(u.abs()).max(v.abs());
    let exponent = ((magnitude.to_bits() >> 52) as i32 - 1023 - 50).max(-1074);
    if exponent >= -1022 {
        f64::from_bits(((exponent + 1023) as u64) << 52)
    } else {
        f64::from_bits(1 << (exponent + 1074))
    }
}

fn outward_convex(
    points: &[Vec3D],
    outward: Vec3D,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    let plane = [points[0], points[1], points[2]];
    let [a, b, c] = plane;
    let Some((ab, ac)) = normalize(sub(b, a)).zip(normalize(sub(c, a))) else {
        return Ok(false);
    };
    let normal = cross(ab, ac);
    if dot(normal, outward) <= 0.0 {
        return Ok(false);
    }
    let Some(axis) = PolyMesh::sweep_projection(plane) else {
        return Ok(false);
    };
    let winding = PolyMesh::projected_orientation(plane, axis);
    for (i, &a) in points.iter().enumerate() {
        control.check()?;
        let next = (i + 1) % points.len();
        if PolyMesh::sweep_orientation(plane, a) != Equal {
            return Ok(false);
        }
        for (j, &point) in points.iter().enumerate() {
            if j != i
                && j != next
                && PolyMesh::projected_orientation([a, points[next], point], axis) != winding
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

pub(super) struct Alignment {
    start: [Vec3D; MAX_HULL_SEGMENTS],
    finish: [Vec3D; MAX_HULL_SEGMENTS],
    pub(super) shift: usize,
}

impl Alignment {
    pub(super) fn new(
        positions: &[Vec3D],
        [start, finish]: [Ring; 2],
        tangent: Vec3D,
        segments: usize,
        control: CsgControl<'_>,
        error: impl Fn(&str) -> ModelError,
    ) -> Result<Self, ModelError> {
        if dot(sub(finish.center, start.center), tangent) <= 0.0 {
            return Err(error("rings have no positive longitudinal separation"));
        }
        let mut radials = [[[0.0; 3]; MAX_HULL_SEGMENTS]; 2];
        for (directions, ring) in radials.iter_mut().zip([start, finish]) {
            for (i, direction) in directions[..segments].iter_mut().enumerate() {
                control.check()?;
                let offset = sub(positions[ring.index(i, segments)], ring.center);
                let unit = normalize(offset).ok_or_else(|| error("ring has a collapsed radius"))?;
                let projected = sub(unit, mul_scalar(tangent, dot(unit, tangent)));
                *direction = normalize(projected)
                    .ok_or_else(|| error("ring has a collapsed transverse projection"))?;
            }
        }
        let [start, finish] = radials;
        let mut best = f64::NEG_INFINITY;
        let mut shift = 0;
        for candidate in 0..segments {
            control.check()?;
            let score: f64 = start[..segments]
                .iter()
                .enumerate()
                .map(|(i, &radial)| dot(radial, finish[(i + candidate) % segments]))
                .sum();
            if score > best {
                best = score;
                shift = candidate;
            }
        }
        Ok(Self {
            start,
            finish,
            shift,
        })
    }

    pub(super) fn outward(&self, a: usize, b: usize, c: usize, d: usize) -> Vec3D {
        add(
            add(self.start[a], self.start[b]),
            add(self.finish[c], self.finish[d]),
        )
    }
}
