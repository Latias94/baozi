use super::{Evaluator, ModelError, invalid};
use crate::math::{transform_point, transform_vec};
use crate::recipe::{DecalProjection, NodeDef};
use crate::selector::FaceSelector;

#[derive(Clone)]
pub(super) struct ResolvedProjection {
    pub(super) projection: DecalProjection,
    pub(super) facing: Option<FaceSelector>,
}

impl Evaluator<'_, '_> {
    pub(super) fn resolve_projection(
        &mut self,
        node: &NodeDef,
    ) -> Result<ResolvedProjection, ModelError> {
        let NodeDef::ProjectDecal {
            projection,
            frame,
            max_angle_deg,
            ..
        } = node
        else {
            unreachable!("projection dispatch");
        };
        let Some(frame) = frame else {
            if max_angle_deg.is_some() {
                return Err(invalid("decal max_angle_deg requires a frame"));
            }
            return Ok(ResolvedProjection {
                projection: *projection,
                facing: None,
            });
        };
        let DecalProjection::Planar {
            origin,
            u_axis,
            v_axis,
            width_m,
            height_m,
            max_depth_m,
            front_facing_only,
        } = *projection
        else {
            return Err(invalid("frame decals require a planar projection"));
        };
        let angle_tol_deg = max_angle_deg.unwrap_or(45.0);
        if !(0.0..=180.0).contains(&angle_tol_deg) {
            return Err(invalid("decal max_angle_deg must be in 0..=180"));
        }
        let frame = self.resolve_frame(frame, 1)?;
        let matrix = frame.matrix();
        Ok(ResolvedProjection {
            projection: DecalProjection::Planar {
                origin: transform_point(&matrix, origin),
                u_axis: transform_vec(&matrix, u_axis),
                v_axis: transform_vec(&matrix, v_axis),
                width_m,
                height_m,
                max_depth_m,
                front_facing_only,
            },
            facing: Some(FaceSelector::Facing {
                dir: frame.axes()[2],
                angle_tol_deg,
            }),
        })
    }
}
