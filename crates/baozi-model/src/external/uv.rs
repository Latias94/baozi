use baozi_core::{
    Material, Primitive, SceneSpace, TexcoordValues, TextureTransform, UvOrigin, Vec2,
};

use super::asset_error;
use crate::csg::CsgControl;
use crate::error::ModelError;

pub(super) fn external_uvs_need_flip(space: SceneSpace) -> bool {
    space.uv_origin == Some(UvOrigin::BottomLeft)
}

pub(super) fn flip_uv<const N: usize>(mut uv: [f32; N]) -> [f32; N] {
    uv[1] = 1.0 - uv[1];
    uv
}

pub(crate) fn convert_external_primitive_uvs(
    space: SceneSpace,
    primitive: &mut Primitive,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    fn flip_rows<const N: usize>(
        rows: &mut [[f32; N]],
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        for rows in rows.chunks_mut(1024) {
            control.check()?;
            for uv in rows {
                *uv = flip_uv(*uv);
            }
        }
        Ok(())
    }

    if external_uvs_need_flip(space) {
        for channel in &mut primitive.texcoords {
            match &mut channel.values {
                TexcoordValues::Vec2(rows) => flip_rows(rows, control)?,
                TexcoordValues::Vec3(rows) => flip_rows(rows, control)?,
                _ => {
                    return Err(asset_error(
                        "external primitive uses an unsupported UV layout",
                    ));
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn convert_external_material_uvs(
    space: SceneSpace,
    materials: &mut [Material],
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if external_uvs_need_flip(space) {
        for material in materials {
            control.check()?;
            for binding in &mut material.bindings {
                flip_texture_transform(&mut binding.transform)?;
            }
            if let Some(toon) = &mut material.toon {
                toon.uv_animation_scroll_y = if toon.uv_animation_scroll_y == 0.0 {
                    0.0
                } else {
                    -toon.uv_animation_scroll_y
                };
                toon.uv_animation_rotation = if toon.uv_animation_rotation == 0.0 {
                    0.0
                } else {
                    -toon.uv_animation_rotation
                };
            }
        }
    }
    Ok(())
}

fn flip_texture_transform(transform: &mut TextureTransform) -> Result<(), ModelError> {
    // Conjugate the affine map by (u, v) -> (u, 1 - v). Keep zero pivots
    // zero so the converted transform retains the glTF binding representation.
    if transform.pivot == Vec2::ZERO {
        let ([[_, b], [_, d]], [x, y]) = transform.to_affine2d();
        transform.offset = Vec2::new((x + b) as f32, (1.0 - y - d) as f32);
    } else {
        transform.pivot = flip_uv(transform.pivot.to_array()).into();
        transform.offset.y = -transform.offset.y;
    }
    transform.rotation = -transform.rotation;
    if !transform.is_valid() {
        return Err(asset_error(
            "converted external texture transform exceeds f32 range",
        ));
    }
    Ok(())
}
