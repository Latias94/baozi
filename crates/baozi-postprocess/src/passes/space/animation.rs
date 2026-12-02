use baozi_core::{AnimationTarget, AnimationValues, EulerOrder, GltfAnimationPointer, Scene};

use super::{Basis, SpaceMap, map_rows, texture::is_transform_pointer};
use crate::{PassContext, PostProcessError};

impl SpaceMap {
    pub(super) fn convert_animations(
        &self,
        scene: &mut Scene,
        flip_uv: bool,
        ctx: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        let mut has_unconverted_pointer = false;
        for channel in scene
            .animations
            .iter_mut()
            .flat_map(|clip| &mut clip.channels)
        {
            ctx.check_cancelled()?;
            match (&mut channel.target, &mut channel.values) {
                (AnimationTarget::NodeTranslation(_), AnimationValues::Vec3(values)) => {
                    map_rows(values, ctx, |value| self.point32(value))?;
                }
                (AnimationTarget::NodeRotation(_), AnimationValues::Quat(values)) => {
                    map_rows(values, ctx, |value| Ok(self.basis.quaternion(value)))?;
                }
                (AnimationTarget::NodeScale(_), AnimationValues::Vec3(values)) => {
                    map_rows(values, ctx, |value| Ok(self.basis.scale(value)))?;
                }
                (
                    AnimationTarget::NodeEulerRotation { order, .. },
                    AnimationValues::Vec3(values),
                ) => {
                    *order = self.basis.euler_order(*order)?;
                    map_rows(values, ctx, |value| Ok(self.basis.axial(value)))?;
                }
                (AnimationTarget::Pointer(path), values) => {
                    let visibility = matches!(values, AnimationValues::Bool(_))
                        && GltfAnimationPointer::parse(path)
                            .is_some_and(GltfAnimationPointer::is_bool);
                    has_unconverted_pointer |=
                        !(visibility || flip_uv && is_transform_pointer(path));
                }
                _ => {}
            }
        }
        Ok(has_unconverted_pointer)
    }
}

impl Basis {
    fn euler_order(self, order: EulerOrder) -> Result<EulerOrder, PostProcessError> {
        use EulerOrder::{Xyz, Xzy, Yxz, Yzx, Zxy, Zyx};
        let target_lane = |source| {
            self.lanes
                .iter()
                .position(|&lane| lane == source)
                .expect("axis permutation")
        };
        let [x, y, z] = match order {
            Xyz => [0, 1, 2],
            Xzy => [0, 2, 1],
            Yxz => [1, 0, 2],
            Yzx => [1, 2, 0],
            Zxy => [2, 0, 1],
            Zyx => [2, 1, 0],
            _ => return Err(PostProcessError::invalid("unsupported Euler order")),
        }
        .map(target_lane);
        Ok(match [x, y, z] {
            [0, 1, 2] => Xyz,
            [0, 2, 1] => Xzy,
            [1, 0, 2] => Yxz,
            [1, 2, 0] => Yzx,
            [2, 0, 1] => Zxy,
            [2, 1, 0] => Zyx,
            _ => unreachable!("axis permutation"),
        })
    }
}
