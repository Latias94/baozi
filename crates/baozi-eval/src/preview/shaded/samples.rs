use std::mem::size_of;

use baozi_core::{
    AlphaMode, AnimationPointerValue, AnimationTarget, GltfAnimationPointer, GltfPointerHost,
    Material, MaterialId, ShadingModel, TextureBinding, TextureRole, Vec2,
};

use crate::animation::pointers::sample_channel;
use crate::{EvalError, check_cancelled, checkpoint};

use super::super::PreviewError;
use super::super::albedo::unit;
use super::super::budget::within;
use super::super::scene::SceneInput;

const BASE_COLOR_TRANSFORM: &str =
    "/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform";
const TRANSMISSION: &str = "/extensions/KHR_materials_transmission";

#[derive(Default)]
pub(in crate::preview) struct MaterialSamples(Vec<MaterialSample>);

impl MaterialSamples {
    pub(in crate::preview) fn new(
        input: &SceneInput<'_>,
        memory_limit: usize,
    ) -> Result<Self, PreviewError> {
        let mut samples = Self::default();
        let Some((clip, time)) = input.pose.and_then(|pose| pose.clip_sample()) else {
            return Ok(samples);
        };
        let clip = input
            .scene
            .animation(clip)
            .ok_or(EvalError::InvalidData("shaded pose animation is missing"))?;
        for (index, channel) in clip.channels.iter().enumerate() {
            checkpoint(input.cancellation, index)?;
            let AnimationTarget::Pointer(path) = &channel.target else {
                continue;
            };
            let Some(pointer) = GltfAnimationPointer::parse(path) else {
                continue;
            };
            let GltfPointerHost::Material(id) = pointer.host() else {
                continue;
            };
            let property = (pointer.parent_path(), pointer.property_name());
            if !matches!(
                property,
                ("/pbrMetallicRoughness", "baseColorFactor")
                    | ("", "alphaCutoff")
                    | (BASE_COLOR_TRANSFORM, "offset" | "rotation" | "scale")
                    | (TRANSMISSION, "transmissionFactor")
            ) {
                continue;
            }
            let base = pointer
                .base_value(input.scene)
                .ok_or(EvalError::InvalidData(
                    "animated shaded property is undefined",
                ))?;
            let value = sample_channel(channel, time, pointer, base)?;
            if samples.0.is_empty() {
                let count = input.scene.materials.len();
                within(
                    "memory_bytes",
                    count.checked_mul(size_of::<MaterialSample>()),
                    memory_limit,
                )?;
                samples
                    .0
                    .try_reserve_exact(count)
                    .map_err(EvalError::from)?;
                while samples.0.len() < count {
                    check_cancelled(input.cancellation)?;
                    let end = samples.0.len().saturating_add(1024).min(count);
                    samples.0.resize(end, MaterialSample::default());
                }
            }
            let sample = &mut samples.0[id.index()];
            match (property, value) {
                ((_, "baseColorFactor"), AnimationPointerValue::Vec4(factor)) => {
                    sample.factor = Some(factor)
                }
                ((_, "alphaCutoff"), AnimationPointerValue::Scalar(cutoff)) => {
                    sample.cutoff = Some(cutoff.max(0.0))
                }
                ((_, "offset"), AnimationPointerValue::Vec2(offset)) => {
                    sample.offset = Some(offset.into())
                }
                ((_, "rotation"), AnimationPointerValue::Scalar(rotation)) => {
                    sample.rotation = Some(rotation)
                }
                ((_, "scale"), AnimationPointerValue::Vec2(scale)) => {
                    sample.scale = Some(scale.into())
                }
                ((_, "transmissionFactor"), AnimationPointerValue::Scalar(factor)) => {
                    sample.transmission = Some(factor)
                }
                _ => return Err(EvalError::InvalidData("invalid animated shaded value").into()),
            }
        }
        Ok(samples)
    }

    pub(in crate::preview) fn get(&self, material: Option<MaterialId>) -> MaterialSample {
        material
            .and_then(|id| self.0.get(id.index()))
            .copied()
            .unwrap_or_default()
    }

    pub(in crate::preview) fn bytes(&self) -> Option<usize> {
        self.0.capacity().checked_mul(size_of::<MaterialSample>())
    }
}

#[derive(Clone, Copy, Default)]
pub(in crate::preview) struct MaterialSample {
    pub(super) factor: Option<[f32; 4]>,
    cutoff: Option<f32>,
    offset: Option<Vec2>,
    rotation: Option<f32>,
    scale: Option<Vec2>,
    transmission: Option<f32>,
}

impl MaterialSample {
    pub(super) fn alpha_mode(self, material: &Material) -> AlphaMode {
        match (material.alpha_mode, self.cutoff) {
            (AlphaMode::Mask { .. }, Some(cutoff)) => AlphaMode::Mask { cutoff },
            (alpha, _) => alpha,
        }
    }

    pub(super) fn transmission(self, material: &Material) -> f32 {
        if material.shading_model == ShadingModel::Unlit {
            return 0.0;
        }
        self.transmission
            .or_else(|| {
                material
                    .transmission
                    .map(|transmission| transmission.factor)
            })
            .map_or(0.0, unit)
    }

    pub(super) fn base_binding(self, mut binding: TextureBinding) -> TextureBinding {
        if binding.role == TextureRole::BaseColor {
            binding.transform.offset = self.offset.unwrap_or(binding.transform.offset);
            binding.transform.rotation = self.rotation.unwrap_or(binding.transform.rotation);
            binding.transform.scale = self.scale.unwrap_or(binding.transform.scale);
        }
        binding
    }
}
