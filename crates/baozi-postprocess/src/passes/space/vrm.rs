use baozi_core::{
    Axis,
    vrm::{
        VrmAimAxis, VrmConstraintKind, VrmData, VrmRollAxis, VrmSpringBone, VrmTextureTransformBind,
    },
};

use super::{Basis, SpaceMap};
use crate::{PassContext, PostProcessError};

impl SpaceMap {
    pub(super) fn convert_vrm(
        &self,
        vrm: &mut VrmData,
        spatial: bool,
        flip_uv: bool,
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        if let Some(avatar) = &mut vrm.avatar {
            if spatial
                && let Some(look_at) = &mut avatar.look_at
                && let Some(offset) = &mut look_at.offset_from_head_bone
            {
                ctx.check_cancelled()?;
                *offset = self.point32(*offset)?;
            }
            if flip_uv && let Some(expressions) = &mut avatar.expressions {
                for expression in expressions
                    .preset
                    .values_mut()
                    .chain(expressions.custom.values_mut())
                {
                    ctx.check_cancelled()?;
                    for bind in &mut expression.texture_transform_binds {
                        flip_vrm_texture_transform(bind)?;
                    }
                }
            }
        }
        if spatial {
            if let Some(spring_bone) = &mut vrm.spring_bone {
                self.convert_spring_bone(spring_bone, ctx)?;
            }
            for binding in &mut vrm.node_constraints {
                ctx.check_cancelled()?;
                binding.constraint.kind = match binding.constraint.kind {
                    VrmConstraintKind::Roll(axis) => {
                        VrmConstraintKind::Roll(self.basis.vrm_roll_axis(axis))
                    }
                    VrmConstraintKind::Aim(axis) => {
                        VrmConstraintKind::Aim(self.basis.vrm_aim_axis(axis))
                    }
                    other => other,
                };
            }
        }
        Ok(())
    }

    fn convert_spring_bone(
        &self,
        spring_bone: &mut VrmSpringBone,
        ctx: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        for collider in &mut spring_bone.colliders {
            ctx.check_cancelled()?;
            self.convert_collider_shape(&mut collider.shape)?;
            if let Some(fallback) = &mut collider.extended_fallback {
                self.convert_collider_shape(fallback)?;
            }
        }
        for spring in &mut spring_bone.springs {
            for joint in &mut spring.joints {
                ctx.check_cancelled()?;
                joint.gravity_dir = self.basis.direction(joint.gravity_dir);
                joint.hit_radius =
                    self.scale_nonneg_length(joint.hit_radius, "VRM spring hit_radius")?;
                joint.stiffness =
                    self.scale_nonneg_length(joint.stiffness, "VRM spring stiffness")?;
                joint.gravity_power =
                    self.scale_nonneg_length(joint.gravity_power, "VRM spring gravity_power")?;
            }
        }
        Ok(())
    }

    fn convert_collider_shape(
        &self,
        shape: &mut baozi_core::vrm::VrmColliderShape,
    ) -> Result<(), PostProcessError> {
        if let Some(sphere) = &mut shape.sphere {
            sphere.offset = self.point32(sphere.offset)?;
            sphere.radius = self.scale_nonneg_length(sphere.radius, "VRM collider radius")?;
        }
        if let Some(capsule) = &mut shape.capsule {
            capsule.offset = self.point32(capsule.offset)?;
            capsule.tail = self.point32(capsule.tail)?;
            capsule.radius = self.scale_nonneg_length(capsule.radius, "VRM collider radius")?;
        }
        if let Some(plane) = &mut shape.plane {
            plane.offset = self.point32(plane.offset)?;
            plane.normal = self.basis.direction(plane.normal);
        }
        Ok(())
    }

    fn scale_nonneg_length(
        &self,
        value: f32,
        label: &'static str,
    ) -> Result<f32, PostProcessError> {
        let scaled = (f64::from(value) * self.units) as f32;
        if !scaled.is_finite() || scaled < 0.0 {
            return Err(PostProcessError::invalid(format!(
                "{label} is invalid after space conversion"
            )));
        }
        Ok(scaled)
    }
}

pub(super) fn flip_vrm_uvs(
    vrm: &mut VrmData,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if let Some(expressions) = vrm
        .avatar
        .as_mut()
        .and_then(|avatar| avatar.expressions.as_mut())
    {
        for expression in expressions
            .preset
            .values_mut()
            .chain(expressions.custom.values_mut())
        {
            ctx.check_cancelled()?;
            for bind in &mut expression.texture_transform_binds {
                flip_vrm_texture_transform(bind)?;
            }
        }
    }
    Ok(())
}

fn flip_vrm_texture_transform(bind: &mut VrmTextureTransformBind) -> Result<(), PostProcessError> {
    let offset_v = (1.0 - f64::from(bind.scale[1]) - f64::from(bind.offset[1])) as f32;
    if !offset_v.is_finite() {
        return Err(PostProcessError::invalid(
            "converted VRM expression texture offset exceeds f32 range",
        ));
    }
    bind.offset[1] = offset_v;
    Ok(())
}

impl Basis {
    fn vrm_roll_axis(self, axis: VrmRollAxis) -> VrmRollAxis {
        let mapped = match axis {
            VrmRollAxis::X => self.axis(Axis::PosX),
            VrmRollAxis::Y => self.axis(Axis::PosY),
            VrmRollAxis::Z => self.axis(Axis::PosZ),
            _ => return axis,
        };
        match mapped {
            Axis::PosX | Axis::NegX => VrmRollAxis::X,
            Axis::PosY | Axis::NegY => VrmRollAxis::Y,
            Axis::PosZ | Axis::NegZ => VrmRollAxis::Z,
        }
    }

    fn vrm_aim_axis(self, axis: VrmAimAxis) -> VrmAimAxis {
        let source = match axis {
            VrmAimAxis::PositiveX => Axis::PosX,
            VrmAimAxis::NegativeX => Axis::NegX,
            VrmAimAxis::PositiveY => Axis::PosY,
            VrmAimAxis::NegativeY => Axis::NegY,
            VrmAimAxis::PositiveZ => Axis::PosZ,
            VrmAimAxis::NegativeZ => Axis::NegZ,
            _ => return axis,
        };
        match self.axis(source) {
            Axis::PosX => VrmAimAxis::PositiveX,
            Axis::NegX => VrmAimAxis::NegativeX,
            Axis::PosY => VrmAimAxis::PositiveY,
            Axis::NegY => VrmAimAxis::NegativeY,
            Axis::PosZ => VrmAimAxis::PositiveZ,
            Axis::NegZ => VrmAimAxis::NegativeZ,
        }
    }
}
