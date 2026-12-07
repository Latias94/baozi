use baozi_core::{
    AttributeDomain, CancellationToken, Primitive, TangentBasis, TextureBinding, Vec3,
};

use crate::deform::{Morphs, PlacedPrimitive};
use crate::{EvalError, checkpoint};

use super::super::CoverageReport;
use super::super::albedo::attribute_index;
use super::super::clip::Barycentric;
use super::super::topology::{TrianglePoints, TriangleSource};

#[derive(Default)]
pub(in crate::preview) struct FrameScratch {
    normals: Vec<[f32; 3]>,
    tangents: Vec<[f32; 4]>,
}

impl FrameScratch {
    pub(in crate::preview) fn attributes<'a>(
        &'a mut self,
        streams: FrameStreams<'a>,
        placement: Option<(&'a PlacedPrimitive<'a>, Morphs<'a>)>,
        active: FrameMorphs,
    ) -> Result<CornerAttributes<'a>, EvalError> {
        let FrameStreams {
            mut normals,
            mut tangents,
        } = streams;
        if let Some((_, morphs)) = placement {
            if let Some((_, values)) = normals.as_mut().filter(|_| active.normals) {
                self.normals
                    .try_reserve_exact(values.len().saturating_sub(self.normals.len()))?;
                morphs.copy_normals(values, values.len(), &mut self.normals)?;
                *values = &self.normals;
            }
            if let Some(tangents) = tangents.as_mut().filter(|_| active.tangents) {
                self.tangents
                    .try_reserve_exact(tangents.values.len().saturating_sub(self.tangents.len()))?;
                morphs.copy_tangents(tangents.values, tangents.values.len(), &mut self.tangents)?;
                tangents.values = &self.tangents;
            }
        }
        Ok(CornerAttributes {
            placement: placement.map(|(placed, _)| placed),
            normals,
            tangents,
        })
    }
}

#[derive(Default)]
pub(in crate::preview) struct FrameMorphs {
    pub(in crate::preview) normals: bool,
    pub(in crate::preview) tangents: bool,
}

#[derive(Default)]
pub(in crate::preview) struct FrameStreams<'a> {
    normals: Option<(AttributeDomain, &'a [[f32; 3]])>,
    tangents: Option<TangentStream<'a>>,
}

impl<'a> FrameStreams<'a> {
    pub(super) fn new(primitive: &'a Primitive, lit: bool, map: Option<NormalMapFrame>) -> Self {
        if !lit {
            return Self::default();
        }
        let normals = primitive
            .normals
            .as_ref()
            .map(|normals| (normals.domain, normals.values.as_slice()));
        let tangents = map
            .filter(|map| map.authored_transform.is_some())
            .and_then(|map| {
                let tangent = primitive.tangents.as_ref()?;
                let uv_set = tangent.uv_set();
                (matches!(
                    tangent.basis,
                    TangentBasis::SignInW | TangentBasis::MikkTSpace(_)
                ) && uv_set.is_none_or(|uv_set| uv_set == map.uv_set))
                .then_some(TangentStream {
                    domain: tangent.domain,
                    values: &tangent.values,
                    uv_set,
                })
            });
        Self { normals, tangents }
    }

    pub(in crate::preview) fn has_attributes(&self) -> bool {
        self.normals.is_some() || self.tangents.is_some()
    }

    pub(in crate::preview) fn active_morphs(
        &self,
        primitive: &Primitive,
        weights: &[f32],
        cancellation: Option<&CancellationToken>,
    ) -> Result<FrameMorphs, EvalError> {
        let vertices = primitive.positions.len();
        let normal_rows = self.normals.is_some_and(|(domain, values)| {
            domain == AttributeDomain::Vertex && values.len() == vertices
        });
        let tangent_rows = self.tangents.is_some_and(|tangents| {
            tangents.domain == AttributeDomain::Vertex && tangents.values.len() == vertices
        });
        let mut active = FrameMorphs::default();
        if !normal_rows && !tangent_rows {
            return Ok(active);
        }
        for (index, (delta, &weight)) in primitive.morph_deltas.iter().zip(weights).enumerate() {
            checkpoint(cancellation, index)?;
            if weight != 0.0 {
                active.normals |= normal_rows && delta.normals.is_some();
                active.tangents |= tangent_rows && delta.tangents.is_some();
                if active.normals == normal_rows && active.tangents == tangent_rows {
                    break;
                }
            }
        }
        Ok(active)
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
            frames.tangents = self.authored_tangents(triangle, map, &frames)?;
            if frames.tangents.is_none() {
                frames.used_tangent_fallback = true;
                frames.tangents = frames.derivatives.corners(frames.normals);
            }
        }
        Ok(frames)
    }

    fn authored_tangents(
        &self,
        triangle: TriangleSource,
        map: NormalMapFrame,
        frames: &SurfaceFrames,
    ) -> Result<Option<CornerTangents>, EvalError> {
        let Some(TangentStream {
            domain,
            values,
            uv_set,
        }) = self.tangents
        else {
            return Ok(None);
        };
        let Some([u, orientation]) = map.authored_transform else {
            return Ok(None);
        };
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
                placement.tangent_at(vertex, authored, frames.normals[i].to_array())?
            } else {
                authored
            };
            let tangent = orthogonalize(Vec3::new(x, y, z).normalize_or_zero(), frames.normals[i]);
            if tangent == Vec3::ZERO
                || !matches!(sign, -1.0 | 1.0)
                || sign != *handedness.get_or_insert(sign)
            {
                return Ok(None);
            }
            *direction = u * tangent;
        }
        // A known UV set lets raw-UV and image-up Mikk frames use the same orientation.
        let authored_sign = (uv_set.is_none() || frames.derivatives.sign.is_none())
            .then(|| handedness.unwrap_or(1.0) * orientation);
        Ok(Some(CornerTangents {
            directions,
            authored_sign,
        }))
    }
}

#[derive(Clone, Copy)]
pub(super) struct NormalMapFrame {
    uv_set: u32,
    authored_transform: Option<[f32; 2]>,
    strength: f32,
    reconstruct_z: bool,
}

impl NormalMapFrame {
    pub(super) fn new(binding: &TextureBinding) -> Self {
        let ([[u, _], [v_from_u, v]], _) = binding.transform.to_affine2d();
        // Mixing the axes needs position derivatives, which retain each axis's scale.
        let authored_transform = (v_from_u == 0.0 && u != 0.0 && v != 0.0)
            .then(|| [u.signum() as f32, (u * v).signum() as f32]);
        Self {
            uv_set: binding.uv_set,
            authored_transform,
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
    tangents: Option<CornerTangents>,
    derivatives: UvDerivatives,
    pub(super) used_tangent_fallback: bool,
}

struct CornerTangents {
    directions: [Vec3; 3],
    authored_sign: Option<f32>,
}

impl SurfaceFrames {
    pub(super) fn clip(&mut self, weights: Barycentric) {
        self.normals = weights.directions(self.normals);
        if let Some(tangents) = &mut self.tangents {
            tangents.directions = weights.directions(tangents.directions);
        }
    }

    pub(super) fn flat(normal: Vec3) -> Self {
        Self {
            geometric: normal,
            normals: [normal; 3],
            tangents: None,
            derivatives: UvDerivatives::default(),
            used_tangent_fallback: false,
        }
    }

    pub(super) fn normal(
        &mut self,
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
                .tangents
                .as_ref()
                .and_then(|corners| {
                    let tangent = orthogonalize(interpolate(corners.directions, weights), normal);
                    (tangent != Vec3::ZERO).then(|| {
                        let sign = corners
                            .authored_sign
                            .unwrap_or_else(|| self.derivatives.handedness(normal, self.geometric));
                        (tangent, sign)
                    })
                })
                .unwrap_or_else(|| {
                    self.used_tangent_fallback = true;
                    self.derivatives.frame(normal, self.geometric)
                });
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
    sign: Option<f32>,
}

impl UvDerivatives {
    fn new(points: TrianglePoints, [origin, second, third]: [[f64; 2]; 3]) -> Self {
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
        let [first, second] = points.edges();
        let sign = determinant.signum();
        let values = std::array::from_fn(|i| (first[i] * v2 - second[i] * v1) * sign);
        let length = values.iter().map(|v| v * v).sum::<f64>().sqrt();
        if length == 0.0 {
            return Self::default();
        }
        // UVs address top-first rows. Negate V's orientation for the image-up frame.
        Self {
            tangent: Vec3::from(values.map(|value| (value / length) as f32)),
            sign: Some(-sign as f32),
        }
    }

    fn corners(&self, normals: [Vec3; 3]) -> Option<CornerTangents> {
        self.sign?;
        let directions = normals.map(|normal| orthogonalize(self.tangent, normal));
        (!directions.contains(&Vec3::ZERO)).then_some(CornerTangents {
            directions,
            authored_sign: None,
        })
    }

    fn handedness(&self, normal: Vec3, geometric: Vec3) -> f32 {
        let sign = self.sign.unwrap_or(1.0);
        // The derivative cross product is parallel to the geometric normal.
        if normal.dot(geometric) < 0.0 {
            -sign
        } else {
            sign
        }
    }

    fn frame(&self, normal: Vec3, geometric: Vec3) -> (Vec3, f32) {
        let tangent = orthogonalize(self.tangent, normal);
        if tangent == Vec3::ZERO {
            return (orthogonal_tangent(normal), 1.0);
        }
        (tangent, self.handedness(normal, geometric))
    }
}

fn interpolate([a, b, c]: [Vec3; 3], [x, y, z]: [f32; 3]) -> Vec3 {
    x * a + y * b + z * c
}

fn orthogonalize(tangent: Vec3, normal: Vec3) -> Vec3 {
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
