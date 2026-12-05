use baozi_core::{
    AttributeDomain, Primitive, SceneSpace, TangentBasis, TextureBinding, UvOrigin, Vec3,
};

use crate::EvalError;
use crate::deform::{Morphs, PlacedPrimitive};

use super::super::CoverageReport;
use super::super::albedo::attribute_index;
use super::super::topology::TriangleSource;

#[derive(Default)]
pub(in crate::preview) struct FrameScratch {
    normals: Vec<[f32; 3]>,
    tangents: Vec<[f32; 4]>,
}

impl FrameScratch {
    pub(in crate::preview) fn attributes<'a>(
        &'a mut self,
        primitive: &'a Primitive,
        placement: Option<(&'a PlacedPrimitive<'a>, Morphs<'a>)>,
        lit: bool,
        mapped: bool,
    ) -> Result<CornerAttributes<'a>, EvalError> {
        let mut attributes = CornerAttributes::default();
        if !lit {
            return Ok(attributes);
        }
        let vertices = primitive.positions.len();
        let morphs = placement
            .filter(|_| !primitive.morph_deltas.is_empty())
            .map(|(_, morphs)| morphs);
        attributes.placement = placement.map(|(placed, _)| placed);
        if let Some(normals) = &primitive.normals {
            let mut values = normals.values.as_slice();
            if let Some(morphs) = morphs
                .filter(|_| normals.domain == AttributeDomain::Vertex && values.len() == vertices)
            {
                morphs.copy_normals(values, vertices, &mut self.normals)?;
                values = &self.normals;
            }
            attributes.normals = Some((normals.domain, values));
        }
        if let Some(tangents) = primitive.tangents.as_ref().filter(|tangents| {
            mapped
                && matches!(
                    tangents.basis,
                    TangentBasis::SignInW | TangentBasis::MikkTSpace(_)
                )
        }) {
            let mut values = tangents.values.as_slice();
            if let Some(morphs) = morphs
                .filter(|_| tangents.domain == AttributeDomain::Vertex && values.len() == vertices)
            {
                morphs.copy_tangents(values, vertices, &mut self.tangents)?;
                values = &self.tangents;
            }
            attributes.tangents = Some(TangentStream {
                domain: tangents.domain,
                values,
                uv_set: tangents.uv_set(),
            });
        }
        Ok(attributes)
    }
}

#[derive(Default)]
pub(in crate::preview) struct CornerAttributes<'a> {
    placement: Option<&'a PlacedPrimitive<'a>>,
    normals: Option<(AttributeDomain, &'a [[f32; 3]])>,
    tangents: Option<TangentStream<'a>>,
}

#[derive(Clone, Copy)]
struct TangentStream<'a> {
    domain: AttributeDomain,
    values: &'a [[f32; 4]],
    uv_set: Option<u32>,
}

impl CornerAttributes<'_> {
    pub(super) fn surface(
        &self,
        triangle: TriangleSource,
        normal_map: Option<(NormalMapFrame, [[f64; 2]; 3])>,
        coverage: &mut CoverageReport,
    ) -> Result<SurfaceFrames, EvalError> {
        let mut frames = SurfaceFrames::flat(triangle.normal);
        let mut fallback_normal = false;
        for (i, normal) in frames.normals.iter_mut().enumerate() {
            let vertex = triangle.vertices[i];
            if let Some(authored) = self.normals.and_then(|(domain, values)| {
                let index = attribute_index(domain, triangle.face, triangle.corners[i], vertex)?;
                values
                    .get(index)
                    .copied()
                    .filter(|row| row.iter().all(|v| v.is_finite()))
            }) {
                let sampled = match self.placement {
                    Some(placement) => match placement.normal_at(vertex, authored) {
                        Ok(normal) => normal,
                        Err(EvalError::NonFinite(_)) => [0.0; 3],
                        Err(error) => return Err(error),
                    },
                    None => authored,
                };
                let sampled = Vec3::from(sampled).normalize_or_zero();
                if sampled != Vec3::ZERO {
                    *normal = sampled;
                    continue;
                }
            }
            fallback_normal = true;
        }
        coverage.fallback_normal_triangles += usize::from(fallback_normal);
        if let Some((map, uv)) = normal_map {
            frames.derivatives = UvDerivatives::new(triangle.points, uv);
            frames.authored = self.authored_tangents(triangle, map, frames.normals)?;
            coverage.fallback_tangent_triangles += usize::from(frames.authored.is_none());
        }
        Ok(frames)
    }

    fn authored_tangents(
        &self,
        triangle: TriangleSource,
        map: NormalMapFrame,
        normals: [Vec3; 3],
    ) -> Result<Option<AuthoredTangents>, EvalError> {
        let Some(TangentStream {
            domain,
            values,
            uv_set,
        }) = self.tangents
        else {
            return Ok(None);
        };
        let Some([u, v, orientation]) = map.transform else {
            return Ok(None);
        };
        if uv_set.is_some_and(|uv_set| uv_set != map.uv_set) {
            return Ok(None);
        }
        let mut directions = [Vec3::ZERO; 3];
        let mut handedness = None;
        for (i, direction) in directions.iter_mut().enumerate() {
            let vertex = triangle.vertices[i];
            let authored = attribute_index(domain, triangle.face, triangle.corners[i], vertex)
                .and_then(|index| values.get(index));
            let Some(&authored) = authored
                .filter(|row| matches!(row[3], -1.0 | 1.0) && row.iter().all(|v| v.is_finite()))
            else {
                return Ok(None);
            };
            let [x, y, z, sign] = if let Some(placement) = self.placement {
                placement.tangent_at(vertex, authored, normals[i].to_array())?
            } else {
                authored
            };
            let tangent = orthogonalize(Vec3::new(x, y, z), normals[i]);
            if tangent == Vec3::ZERO
                || !matches!(sign, -1.0 | 1.0)
                || sign != *handedness.get_or_insert(sign)
            {
                return Ok(None);
            }
            let bitangent = normals[i].cross(tangent) * sign;
            *direction = (u * tangent + v * bitangent).normalize_or_zero();
        }
        Ok(Some(AuthoredTangents {
            directions,
            sign: handedness.unwrap_or(1.0) * orientation,
        }))
    }
}

#[derive(Clone, Copy)]
pub(super) struct NormalMapFrame {
    uv_set: u32,
    transform: Option<[f32; 3]>,
    strength: f32,
    reconstruct_z: bool,
}

impl NormalMapFrame {
    pub(super) fn new(binding: &TextureBinding, space: SceneSpace) -> Self {
        let ([[u_from_u, u_from_v], [v_from_u, v_from_v]], _) = binding.transform.to_affine2d();
        let determinant = u_from_u * v_from_v - u_from_v * v_from_u;
        let image_up = if space.uv_origin == Some(UvOrigin::BottomLeft) {
            1.0
        } else {
            -1.0
        };
        let transform = (determinant != 0.0).then(|| {
            // The first column of the inverse UV Jacobian expressed in the image-up frame.
            let sign = determinant.signum();
            let scale = v_from_u.abs().max(v_from_v.abs());
            [
                (v_from_v * sign / scale) as f32,
                (-v_from_u * sign * image_up / scale) as f32,
                sign as f32,
            ]
        });
        Self {
            uv_set: binding.uv_set,
            transform,
            strength: binding.strength,
            reconstruct_z: binding.swizzle.lane_count() == 2,
        }
    }

    fn decode(self, [x, y, z, _]: [f32; 4]) -> Vec3 {
        let [x, y] = [2.0 * x - 1.0, 2.0 * y - 1.0];
        let z = if self.reconstruct_z {
            (1.0 - x * x - y * y).max(0.0).sqrt()
        } else {
            2.0 * z - 1.0
        };
        let strength = f64::from(self.strength);
        let vector = [
            f64::from(x) * strength,
            f64::from(y) * strength,
            f64::from(z),
        ];
        let length = vector.iter().map(|value| value * value).sum::<f64>().sqrt();
        if length > 0.0 {
            Vec3::from(vector.map(|value| (value / length) as f32))
        } else {
            Vec3::ZERO
        }
    }
}

pub(super) struct SurfaceFrames {
    geometric: Vec3,
    normals: [Vec3; 3],
    authored: Option<AuthoredTangents>,
    derivatives: UvDerivatives,
}

struct AuthoredTangents {
    directions: [Vec3; 3],
    sign: f32,
}

impl SurfaceFrames {
    pub(super) fn flat(normal: Vec3) -> Self {
        Self {
            geometric: normal,
            normals: [normal; 3],
            authored: None,
            derivatives: UvDerivatives::default(),
        }
    }

    pub(super) fn normal(
        &self,
        weights: [f64; 3],
        map: Option<(NormalMapFrame, [f32; 4])>,
        backface: bool,
    ) -> Vec3 {
        let weights = weights.map(|weight| weight as f32);
        let mut normal = interpolate(self.normals, weights).normalize_or_zero();
        if normal == Vec3::ZERO {
            normal = self.geometric;
        }
        if let Some((map, sample)) = map {
            let (tangent, sign) = self
                .authored
                .as_ref()
                .and_then(|authored| {
                    let tangent = orthogonalize(interpolate(authored.directions, weights), normal);
                    (tangent != Vec3::ZERO).then_some((tangent, authored.sign))
                })
                .unwrap_or_else(|| self.derivatives.frame(normal));
            let bitangent = normal.cross(tangent) * sign;
            let sample = map.decode(sample);
            let mapped =
                (sample.x * tangent + sample.y * bitangent + sample.z * normal).normalize_or_zero();
            if mapped != Vec3::ZERO {
                normal = mapped;
            }
        }
        if backface { -normal } else { normal }
    }
}

#[derive(Default)]
struct UvDerivatives {
    tangent: Vec3,
    bitangent: Vec3,
}

impl UvDerivatives {
    fn new([a, b, c]: [Vec3; 3], [origin, second, third]: [[f64; 2]; 3]) -> Self {
        let uv1 = std::array::from_fn::<_, 2, _>(|i| second[i] - origin[i]);
        let uv2 = std::array::from_fn::<_, 2, _>(|i| third[i] - origin[i]);
        let scale = uv1.into_iter().chain(uv2).map(f64::abs).fold(0.0, f64::max);
        if scale == 0.0 || !scale.is_finite() {
            return Self::default();
        }
        let [u1, v1] = uv1.map(|value| value / scale);
        let [u2, v2] = uv2.map(|value| value / scale);
        let determinant = u1 * v2 - u2 * v1;
        if determinant == 0.0 {
            return Self::default();
        }
        let first = (b - a).to_array().map(f64::from);
        let second = (c - a).to_array().map(f64::from);
        let sign = determinant.signum();
        let direction = |j, k| {
            let values = std::array::from_fn(|i| (first[i] * j - second[i] * k) * sign);
            let length = values.iter().map(|v| v * v).sum::<f64>().sqrt();
            if length == 0.0 {
                Vec3::ZERO
            } else {
                Vec3::from(values.map(|value| (value / length) as f32))
            }
        };
        // Texture coordinates here address top-first image rows, so increasing V points down.
        Self {
            tangent: direction(v2, v1),
            bitangent: direction(u2, u1),
        }
    }

    fn frame(&self, normal: Vec3) -> (Vec3, f32) {
        let tangent = orthogonalize(self.tangent, normal);
        if tangent == Vec3::ZERO {
            return (orthogonal_tangent(normal), 1.0);
        }
        let sign = if normal.cross(tangent).dot(self.bitangent) < 0.0 {
            -1.0
        } else {
            1.0
        };
        (tangent, sign)
    }
}

fn interpolate([a, b, c]: [Vec3; 3], [x, y, z]: [f32; 3]) -> Vec3 {
    x * a + y * b + z * c
}

fn orthogonalize(tangent: Vec3, normal: Vec3) -> Vec3 {
    let tangent = tangent.normalize_or_zero();
    let projected = tangent - normal * tangent.dot(normal);
    if projected.dot(projected) > 1e-12 {
        projected.normalize_or_zero()
    } else {
        Vec3::ZERO
    }
}

fn orthogonal_tangent(normal: Vec3) -> Vec3 {
    let components = normal.to_array().map(f32::abs);
    let axis = (0..3)
        .min_by(|&a, &b| components[a].total_cmp(&components[b]))
        .unwrap_or(0);
    let mut reference = [0.0; 3];
    reference[axis] = 1.0;
    normal.cross(Vec3::from(reference)).normalize_or_zero()
}
