use crate::material::PlanarUvBasis;
use crate::math::{Vec3D, cross, dot, length, normalize, sub};

// Recovery uses a single reference plane for the whole patch. The same scale
// tolerance as polygon triangulation allows roundoff in transformed coordinates.
const PLANE_EPS: f64 = 1e-9;

pub(super) fn area_vector([a, b, c]: [Vec3D; 3]) -> Vec3D {
    cross(sub(b, a), sub(c, a))
}

#[derive(Clone, Copy)]
pub(super) struct Plane {
    pub origin: Vec3D,
    pub normal: Vec3D,
}

impl Plane {
    pub fn new(points: [Vec3D; 3]) -> Option<Self> {
        Some(Self {
            origin: points[0],
            normal: normalize(area_vector(points))?,
        })
    }

    pub fn contains(self, points: [Vec3D; 3], normal: Vec3D) -> bool {
        dot(self.normal, normal) > 1.0 - 1e-12
            && points.into_iter().all(|point| {
                let delta = sub(point, self.origin);
                dot(self.normal, delta).abs() <= PLANE_EPS * length(delta)
            })
    }
}

#[derive(Clone, Copy)]
pub(super) enum AffineUv {
    Basis(PlanarUvBasis),
    Corners {
        origin: Vec3D,
        edges: [Vec3D; 2],
        axis: usize,
        area: f64,
        samples: [[f32; 2]; 3],
    },
}

impl AffineUv {
    pub fn fit(
        points: [Vec3D; 3],
        uv: [[f32; 2]; 3],
        basis: Option<PlanarUvBasis>,
    ) -> Option<Self> {
        if let Some(basis) = basis {
            let map = Self::Basis(basis);
            if map.matches(points, uv) {
                return Some(map);
            }
        }
        let [origin, b, c] = points;
        let edges = [sub(b, origin), sub(c, origin)];
        let area = cross(edges[0], edges[1]);
        let axis = (0..3).max_by(|&a, &b| area[a].abs().total_cmp(&area[b].abs()))?;
        (area[axis] != 0.0 && area[axis].is_finite()).then_some(Self::Corners {
            origin,
            edges,
            axis,
            area: area[axis],
            samples: uv,
        })
    }

    pub fn matches(self, points: [Vec3D; 3], uv: [[f32; 2]; 3]) -> bool {
        points.into_iter().zip(uv).all(|(point, uv)| {
            let predicted = self.project(point);
            (0..2).all(|i| {
                let expected = predicted[i];
                let actual = f64::from(uv[i]);
                let scale = self.sample_scale(i).max(actual.abs()).max(expected.abs());
                expected.is_finite()
                    && (expected - actual).abs() <= 2.0 * f64::from(f32::EPSILON) * scale
            })
        })
    }

    fn sample_scale(self, channel: usize) -> f64 {
        match self {
            Self::Basis(_) => 0.0,
            Self::Corners { samples, .. } => samples
                .into_iter()
                .map(|uv| f64::from(uv[channel]).abs())
                .fold(0.0, f64::max),
        }
    }

    pub fn project(self, point: Vec3D) -> [f64; 2] {
        match self {
            Self::Basis(basis) => {
                let offset = sub(point, basis.origin);
                [basis.u_axis, basis.v_axis].map(|axis| dot(offset, axis) * basis.texels_per_meter)
            }
            Self::Corners {
                origin,
                edges: [b, c],
                axis,
                area,
                samples,
            } => {
                let offset = sub(point, origin);
                let s = cross(offset, c)[axis] / area;
                let t = cross(b, offset)[axis] / area;
                std::array::from_fn(|i| {
                    let [a, b, c] = samples.map(|uv| f64::from(uv[i]));
                    a + s * (b - a) + t * (c - a)
                })
            }
        }
    }
}
