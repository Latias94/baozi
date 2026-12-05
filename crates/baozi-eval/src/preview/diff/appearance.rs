use std::mem::size_of;

use baozi_core::{
    AlphaMode, AnimationPointerValue, AnimationTarget, GltfAnimationPointer, GltfPointerHost,
    Primitive, Scene, TextureRole, Vec2,
};

use crate::animation::pointers::sample_channel;
use crate::preview::albedo::{PrimitiveAlbedo, base_color, comparison_base_color_binding, unit};
use crate::preview::scene::SceneInput;
use crate::{EvalError, checkpoint};

#[derive(Clone, Copy, Default)]
struct AlbedoSample {
    factor: Option<[f32; 4]>,
    cutoff: Option<f32>,
    offset: Option<Vec2>,
    rotation: Option<f32>,
    scale: Option<Vec2>,
}

#[derive(Default)]
pub(super) struct AppearanceSamples(Vec<AlbedoSample>);

const BASE_COLOR_TRANSFORM: &str =
    "/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform";

impl AppearanceSamples {
    pub(super) fn bytes(scene: &Scene) -> Option<usize> {
        scene.materials.len().checked_mul(size_of::<AlbedoSample>())
    }

    pub(super) fn new(input: &SceneInput<'_>) -> Result<Self, EvalError> {
        let Some((clip, time)) = input.pose.and_then(|pose| pose.clip_sample()) else {
            return Ok(Self::default());
        };
        let mut samples = Vec::new();
        let clip = input.scene.animation(clip).ok_or(EvalError::InvalidData(
            "comparison pose animation is missing",
        ))?;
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
            ) {
                continue;
            }
            let base = pointer
                .base_value(input.scene)
                .ok_or(EvalError::InvalidData(
                    "animated albedo property is undefined",
                ))?;
            let value = sample_channel(channel, time, pointer, base)?;
            if samples.is_empty() {
                samples.try_reserve_exact(input.scene.materials.len())?;
                samples.resize(input.scene.materials.len(), AlbedoSample::default());
            }
            let sample = &mut samples[id.index()];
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
                _ => return Err(EvalError::InvalidData("invalid animated albedo value")),
            }
        }
        Ok(Self(samples))
    }

    pub(super) fn sampler<'a>(
        &self,
        input: &SceneInput<'a>,
        primitive: &'a Primitive,
    ) -> Appearance<'a> {
        let material = primitive.material.and_then(|id| input.scene.material(id));
        let update = primitive
            .material
            .and_then(|id| self.0.get(id.index()))
            .copied()
            .unwrap_or_default();
        let binding = material.map_or(Ok(None), comparison_base_color_binding);
        let unsupported_compositing = binding.is_err();
        let mut binding = binding.ok().flatten().copied();
        if let Some(binding) = binding
            .as_mut()
            .filter(|binding| binding.role == TextureRole::BaseColor)
        {
            binding.transform.offset = update.offset.unwrap_or(binding.transform.offset);
            binding.transform.rotation = update.rotation.unwrap_or(binding.transform.rotation);
            binding.transform.scale = update.scale.unwrap_or(binding.transform.scale);
        }
        let mut sampler =
            PrimitiveAlbedo::with_binding(input, primitive, material, binding.as_ref());
        sampler.factor = material
            .and_then(|m| base_color(m, update.factor))
            .unwrap_or([1.0; 4])
            .map(unit);
        sampler.cutoff = update.cutoff.or(sampler.cutoff);
        Appearance {
            sampler,
            missing_material: primitive.material.is_some() && material.is_none(),
            blend: material
                .is_some_and(|material| matches!(material.alpha_mode, AlphaMode::Blend(_))),
            unsupported_compositing,
        }
    }
}

pub(super) struct Appearance<'a> {
    pub(super) sampler: PrimitiveAlbedo<'a>,
    pub(super) missing_material: bool,
    pub(super) blend: bool,
    pub(super) unsupported_compositing: bool,
}
