use baozi_core::{
    AttributeDomain, Mat4, Primitive, SceneSpace, TangentAttribute, TangentBasis, TypedAttribute,
    Vec3,
};

use crate::PostProcessError;

use super::super::{
    normals::{dot, sub, unit},
    tangents::{MikkGeometry, TANGENT_SPACE_TEXTURE_ROLES},
};
use super::budget::{Work, bytes};
use super::geometry::{Placement, Triangle, geometric_normal, interpolate};
use super::material::byte;

pub(super) fn generate(
    primitive: &mut Primitive,
    uv_set: u32,
    space: SceneSpace,
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    for target in &primitive.morph_deltas {
        work.step()?;
        if target.tangents.is_some() {
            return Err(PostProcessError::invalid(
                "projected tangents would invalidate authored morph tangent deltas",
            ));
        }
    }
    if primitive.normals.is_none() {
        let mut normals = work.buffer();
        normals.reserve(primitive.face_count())?;
        for face in 0..primitive.face_count() {
            work.step()?;
            let points = [0, 1, 2].map(|i| {
                primitive
                    .positions
                    .get_f64(primitive.vertex_index(face * 3 + i))
            });
            let normal = geometric_normal(points, super::super::space::invert_cross_sign(space))
                .ok_or_else(|| {
                    PostProcessError::invalid(
                        "projected normals require nondegenerate triangle faces",
                    )
                })?;
            normals.push(normal.to_array())?;
        }
        primitive.normals = Some(TypedAttribute::new(
            AttributeDomain::Face,
            normals.into_retained(),
        ));
    }
    let normals = primitive
        .normals
        .as_ref()
        .expect("authored or generated normals");
    let uv = primitive.texcoord(uv_set).expect("staged projection UV");
    work.charge_steps(primitive.corner_count())?;
    let (mut geometry, zero_normals) = MikkGeometry::new(
        primitive,
        normals,
        uv,
        space,
        work.remaining(),
        work.context,
    )?;
    if zero_normals != 0 {
        return Err(PostProcessError::invalid(
            "projected normals require nonzero authored normals",
        ));
    }
    geometry.check_workspace(work.remaining(), work.context)?;
    work.context.check_cancelled()?;
    mikktspace::generate_tangents(&mut geometry).map_err(|error| {
        PostProcessError::invalid(format!("projected normal MikkTSpace: {error}"))
    })?;
    work.context.check_cancelled()?;
    let tangents = geometry.into_strict_tangents(work.context)?;
    work.charge(bytes::<[f32; 4]>(tangents.capacity())?)?
        .retain();
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Corner,
        tangents,
        TangentBasis::MikkTSpace(uv_set),
    ));
    primitive.bitangents = None;
    Ok(())
}

pub(super) fn check_bindings(
    primitive: &Primitive,
    scene: &baozi_core::Scene,
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    // A primitive has a single stored tangent basis. The regenerated frame can replace the base
    // normal map's basis. Other tangent-space maps need their original charts and frames.
    for (id, variant) in primitive.material.iter().map(|id| (*id, false)).chain(
        primitive
            .material_variants
            .iter()
            .map(|(_, id)| (*id, true)),
    ) {
        work.step()?;
        for binding in &scene[id].bindings {
            work.step()?;
            if TANGENT_SPACE_TEXTURE_ROLES.contains(&binding.role)
                && (variant || binding.role != baozi_core::TextureRole::Normal)
            {
                return Err(PostProcessError::invalid(
                    "projected normals conflict with an unprojected tangent-space texture on the same primitive",
                ));
            }
        }
    }
    Ok(())
}

pub(super) struct Frame {
    normals: [[f64; 3]; 3],
    tangents: Option<([[f64; 3]; 3], f32)>,
}

impl Frame {
    pub fn new(
        primitive: &Primitive,
        triangle: Triangle,
        placement: &Placement,
        baked_normal: bool,
    ) -> Result<Self, PostProcessError> {
        let flat = triangle.normal.to_array().map(f64::from);
        let mut normals = [flat; 3];
        if let Some(attribute) = &primitive.normals {
            let normal_transform = placement.normal_transform;
            for (normal, index) in normals.iter_mut().zip(triangle.rows(attribute.domain)) {
                let row = attribute.values.get(index).ok_or_else(|| {
                    PostProcessError::invalid("projection encountered an invalid normal stream")
                })?;
                if let Some(transformed) =
                    normal_transform.and_then(|matrix| matrix.transform_f64(row.map(f64::from)))
                {
                    *normal = transformed;
                } else if baked_normal {
                    return Err(frame_error());
                }
            }
        }
        let tangents = if baked_normal {
            let tangents = primitive.tangents.as_ref().expect("projected tangents");
            let [a, b, c] = triangle
                .rows(tangents.domain)
                .map(|row| tangents.values[row]);
            if a[3] != b[3] || a[3] != c[3] {
                return Err(frame_error());
            }
            let mut directions = [[0.0; 3]; 3];
            for ((direction, [x, y, z, _]), normal) in
                directions.iter_mut().zip([a, b, c]).zip(normals)
            {
                *direction = world_tangent(placement.world, [x, y, z].map(f64::from), normal)
                    .ok_or_else(frame_error)?;
            }
            let sign = if placement.reflected { -a[3] } else { a[3] };
            Some((directions, sign))
        } else {
            None
        };
        Ok(Self { normals, tangents })
    }

    pub fn normal(&self, weights: [f64; 3]) -> Option<Vec3> {
        unit(interpolate(self.normals, weights)).map(|v| Vec3::from_array(v.map(|x| x as f32)))
    }

    pub fn encode(
        &self,
        w: [f64; 3],
        normal: Vec3,
        projected: Option<[f64; 3]>,
    ) -> Result<[u8; 4], PostProcessError> {
        let (tangents, sign) = self.tangents.expect("projected normal frame");
        let t = Vec3::from_array(interpolate(tangents, w).map(|x| x as f32));
        let t = (t - normal * t.dot(normal)).normalize_or_zero();
        if t == Vec3::ZERO || normal == Vec3::ZERO {
            return Err(frame_error());
        }
        let Some(projected) = projected.and_then(unit) else {
            return Ok([128, 128, 255, 255]);
        };
        let projected = Vec3::from_array(projected.map(|x| x as f32));
        let b = normal.cross(t) * sign;
        let [r, g, b] = [t, b, normal].map(|axis| byte(projected.dot(axis) * 0.5 + 0.5));
        Ok([r, g, b, 255])
    }
}

fn world_tangent(world: Mat4, tangent: [f64; 3], normal: [f64; 3]) -> Option<[f64; 3]> {
    let t = world.transform_vector3_f64(tangent);
    let projection = dot(t, normal);
    unit(sub(t, normal.map(|n| n * projection)))
}

fn frame_error() -> PostProcessError {
    PostProcessError::invalid("multiview projection encountered a degenerate world tangent frame")
}
