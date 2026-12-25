use std::collections::HashSet;

use crate::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, AuthoredTransform,
    GltfAnimationPointer, GltfPointerHost, Quat, Scene, ValidationError,
};

use super::{ValidationCheck, check_id};

impl Scene {
    pub(super) fn validate_animations(
        &self,
        allow_sparse_morph_conflicts: bool,
        check: ValidationCheck<'_>,
    ) -> Result<(), ValidationError> {
        for (index, clip) in self.animations.iter().enumerate() {
            check.at(index)?;
            if !clip.duration.is_finite() || clip.duration < 0.0 {
                return Err(ValidationError::InvalidAnimation(index));
            }
            let mut targets = HashSet::new();
            let mut rotations = HashSet::new();
            let mut grouped_morphs = HashSet::new();
            let mut sparse_morphs = HashSet::new();
            for (offset, channel) in clip.channels.iter().enumerate() {
                check.at(offset)?;
                let unique = match &channel.target {
                    AnimationTarget::NodeRotation(node)
                    | AnimationTarget::NodeEulerRotation { node, .. } => rotations.insert(node),
                    AnimationTarget::MeshInstanceMorphWeights(instance) => {
                        (allow_sparse_morph_conflicts || !sparse_morphs.contains(instance))
                            && grouped_morphs.insert(instance)
                    }
                    AnimationTarget::SparseMorphWeight { .. } if allow_sparse_morph_conflicts => {
                        true
                    }
                    AnimationTarget::SparseMorphWeight { instance, .. } => {
                        sparse_morphs.insert(instance);
                        !grouped_morphs.contains(instance) && targets.insert(&channel.target)
                    }
                    _ => targets.insert(&channel.target),
                };
                if !unique || !self.valid_channel(channel, clip.duration, check)? {
                    return Err(ValidationError::InvalidAnimation(index));
                }
            }
            for (offset, marker) in clip.markers.iter().enumerate() {
                check.at(offset)?;
                if marker.name.is_empty()
                    || !marker.time.is_finite()
                    || !(0.0..=clip.duration).contains(&marker.time)
                {
                    return Err(ValidationError::InvalidAnimation(index));
                }
                if let Some(duration) = marker.duration {
                    let end = marker.time + duration;
                    if !duration.is_finite()
                        || duration < 0.0
                        || !end.is_finite()
                        || end > clip.duration
                    {
                        return Err(ValidationError::InvalidAnimation(index));
                    }
                }
            }
        }
        Ok(())
    }

    fn valid_channel(
        &self,
        channel: &AnimationChannel,
        duration: f64,
        check: ValidationCheck<'_>,
    ) -> Result<bool, ValidationError> {
        if channel.interpolation == AnimationInterpolation::Slerp
            && !matches!(channel.values, AnimationValues::Quat(_))
        {
            return Ok(false);
        }
        let keys = &channel.timestamps;
        let cubic = matches!(
            channel.interpolation,
            AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier
        );
        let stride = if cubic { 3 } else { 1 };
        if keys.is_empty()
            || !check.all(keys.iter(), |time| (0.0..=duration).contains(time))?
            || !check.all(keys.windows(2), |pair| pair[0] < pair[1])?
        {
            return Ok(false);
        }
        let Some(samples) = keys.len().checked_mul(stride) else {
            return Ok(false);
        };
        let valid = match &channel.values {
            AnimationValues::Bool(v) => {
                channel.interpolation == AnimationInterpolation::Step && v.len() == keys.len()
            }
            AnimationValues::Scalar(v) => {
                v.len() == samples && check.all(v.iter(), |x| x.is_finite())?
            }
            AnimationValues::Vec2(v) => finite_samples(v, samples, check)?,
            AnimationValues::Vec3(v) => finite_samples(v, samples, check)?,
            AnimationValues::Vec4(v) => finite_samples(v, samples, check)?,
            AnimationValues::Quat(v) => {
                finite_samples(v, samples, check)?
                    && check.all(v.iter().skip(usize::from(cubic)).step_by(stride), |&q| {
                        Quat::from(q).is_admissible_rotation()
                    })?
            }
            AnimationValues::MorphWeights {
                target_count,
                values,
            } => {
                *target_count != 0
                    && samples.checked_mul(*target_count) == Some(values.len())
                    && check.all(values.iter(), |weight| weight.is_finite())?
            }
        };
        let compatible = match &channel.target {
            AnimationTarget::NodeTranslation(node)
            | AnimationTarget::NodeScale(node)
            | AnimationTarget::NodeEulerRotation { node, .. } => {
                check_id("node", node.0, self.nodes.len())?;
                matches!(self[*node].transform, AuthoredTransform::Trs { .. })
                    && matches!(channel.values, AnimationValues::Vec3(_))
            }
            AnimationTarget::NodeRotation(node) => {
                check_id("node", node.0, self.nodes.len())?;
                matches!(self[*node].transform, AuthoredTransform::Trs { .. })
                    && matches!(channel.values, AnimationValues::Quat(_))
            }
            AnimationTarget::MeshInstanceMorphWeights(instance) => {
                check_id("mesh instance", instance.0, self.mesh_instances.len())?;
                let mesh = self[*instance].mesh;
                matches!(channel.values, AnimationValues::MorphWeights { target_count, .. } if target_count == self[mesh].morph_targets.len())
            }
            AnimationTarget::SparseMorphWeight {
                instance,
                target_index,
            } => {
                check_id("mesh instance", instance.0, self.mesh_instances.len())?;
                let mesh = self[*instance].mesh;
                matches!(channel.values, AnimationValues::Scalar(_))
                    && (*target_index as usize) < self[mesh].morph_targets.len()
            }
            AnimationTarget::Pointer(path) => self.valid_pointer_channel(path, &channel.values)?,
        };
        Ok(valid && compatible)
    }

    fn valid_pointer_channel(
        &self,
        path: &str,
        values: &AnimationValues,
    ) -> Result<bool, ValidationError> {
        let Some(pointer) = GltfAnimationPointer::parse(path) else {
            return Ok(!path.is_empty() && !matches!(values, AnimationValues::Bool(_)));
        };
        match pointer.host() {
            GltfPointerHost::Material(id) => check_id("material", id.0, self.materials.len())?,
            GltfPointerHost::Camera(id) => check_id("camera", id.0, self.cameras.len())?,
            GltfPointerHost::Light(id) => check_id("light", id.0, self.lights.len())?,
            GltfPointerHost::Node(id) => check_id("node", id.0, self.nodes.len())?,
        }
        if pointer.is_bool() {
            return Ok(matches!(values, AnimationValues::Bool(_)));
        }
        Ok(matches!(
            (pointer.components(), values),
            (1, AnimationValues::Scalar(_))
                | (2, AnimationValues::Vec2(_))
                | (3, AnimationValues::Vec3(_))
                | (4, AnimationValues::Vec4(_))
        ))
    }
}

fn finite_samples<const N: usize>(
    samples: &[[f32; N]],
    expected: usize,
    check: ValidationCheck<'_>,
) -> Result<bool, ValidationError> {
    Ok(samples.len() == expected
        && check.all(samples.iter().flatten(), |value| value.is_finite())?)
}
