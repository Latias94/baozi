use baozi_core::{AnimationTarget, AnimationValues, EulerOrder, GltfAnimationPointer, Scene};

use super::{Basis, SpaceMap};
use crate::{PassContext, PostProcessError};

pub(super) fn warn_unconverted_texture_animation(
    scene: &Scene,
    ctx: &mut PassContext<'_>,
    pass: &'static str,
) -> Result<(), PostProcessError> {
    for channel in scene.animations.iter().flat_map(|clip| &clip.channels) {
        ctx.check_cancelled()?;
        if let AnimationTarget::Pointer(path) = &channel.target
            && GltfAnimationPointer::parse(path)
                .is_some_and(|pointer| pointer.parent_path().ends_with("/KHR_texture_transform"))
        {
            ctx.warn_with_code(
                pass,
                "space.uv_animation_pointer",
                "texture transform animation pointer values retained without UV conversion",
            );
            break;
        }
    }
    Ok(())
}

impl SpaceMap {
    pub(super) fn convert_animations(
        &self,
        scene: &mut Scene,
        ctx: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        let mut has_pointer = false;
        for channel in scene
            .animations
            .iter_mut()
            .flat_map(|clip| &mut clip.channels)
        {
            ctx.check_cancelled()?;
            match (&mut channel.target, &mut channel.values) {
                (AnimationTarget::NodeTranslation(_), AnimationValues::Vec3(values)) => {
                    for value in values {
                        *value = self.point32(*value)?;
                    }
                }
                (AnimationTarget::NodeRotation(_), AnimationValues::Quat(values)) => {
                    for value in values {
                        *value = self.basis.quaternion(*value);
                    }
                }
                (AnimationTarget::NodeScale(_), AnimationValues::Vec3(values)) => {
                    for value in values {
                        *value = self.basis.scale(*value);
                    }
                }
                (
                    AnimationTarget::NodeEulerRotation { order, .. },
                    AnimationValues::Vec3(values),
                ) => {
                    *order = self.basis.euler_order(*order)?;
                    for value in values {
                        *value = self.basis.axial(*value);
                    }
                }
                (AnimationTarget::Pointer(_), _) => has_pointer = true,
                _ => {}
            }
        }
        Ok(has_pointer)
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
