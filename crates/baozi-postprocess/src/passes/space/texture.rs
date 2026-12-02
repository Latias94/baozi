use std::collections::HashMap;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationExtrapolation, AnimationInterpolation,
    AnimationPointerValue, AnimationTarget, AnimationValues, GltfAnimationPointer, GltfPointerHost,
    MaterialId, Scene, TextureTransform, Vec2,
};

use super::super::topology::{CHECK_INTERVAL, checkpoint};
use super::super::vertex_map::reserved;
use super::map_rows;
use crate::{PassContext, PostProcessError};

pub(super) fn flip_transform(transform: &mut TextureTransform) -> Result<(), PostProcessError> {
    // F * T * F for F(u, v) = (u, 1 - v). A zero pivot is required by glTF pointers.
    if transform.pivot == Vec2::ZERO {
        transform.offset = flip_offset(
            transform.offset.to_array().map(f64::from),
            transform.rotation,
            f64::from(transform.scale.y),
            false,
        )?
        .into();
    } else {
        transform.pivot.y = 1.0 - transform.pivot.y;
        transform.offset.y = -transform.offset.y;
    }
    transform.rotation = -transform.rotation;
    Ok(())
}

fn flip_offset(
    [u, v]: [f64; 2],
    rotation: f32,
    scale_y: f64,
    derivative: bool,
) -> Result<[f32; 2], PostProcessError> {
    let (sin, cos) = f64::from(rotation).sin_cos();
    let origin_v = if derivative { 0.0 } else { 1.0 };
    let converted = [u - sin * scale_y, origin_v - v - cos * scale_y];
    let converted = converted.map(|value| value as f32);
    if !converted.into_iter().all(f32::is_finite) {
        return Err(PostProcessError::invalid(
            "converted zero-pivot texture offset exceeds f32 range",
        ));
    }
    Ok(converted)
}

fn transform_pointer(path: &str) -> Option<GltfAnimationPointer> {
    GltfAnimationPointer::parse(path)
        .filter(|pointer| pointer.parent_path().ends_with("/KHR_texture_transform"))
}

pub(super) fn is_transform_pointer(path: &str) -> bool {
    transform_pointer(path).is_some()
}

pub(super) fn flip_animations(
    scene: &mut Scene,
    ctx: &mut PassContext<'_>,
    pass: &'static str,
    uv_animation_loss: impl FnMut(usize, usize) -> Result<(), PostProcessError>,
) -> Result<(), PostProcessError> {
    // Resolve the authored material values before the bindings themselves are flipped.
    let mut clips = std::mem::take(&mut scene.animations);
    let result = flip_clips(scene, &mut clips, ctx, pass, uv_animation_loss);
    scene.animations = clips;
    result
}

fn flip_clips(
    scene: &Scene,
    clips: &mut [AnimationClip],
    ctx: &mut PassContext<'_>,
    pass: &'static str,
    mut uv_animation_loss: impl FnMut(usize, usize) -> Result<(), PostProcessError>,
) -> Result<(), PostProcessError> {
    for (clip_index, clip) in clips.iter_mut().enumerate() {
        ctx.check_cancelled()?;
        let mut slot_indices = HashMap::<(MaterialId, &'static str), usize>::new();
        let mut slots = Vec::<Channels>::new();
        for (index, channel) in clip.channels.iter().enumerate() {
            checkpoint(Some(ctx), index)?;
            let AnimationTarget::Pointer(path) = &channel.target else {
                continue;
            };
            let Some(pointer) = transform_pointer(path) else {
                continue;
            };
            let GltfPointerHost::Material(material) = pointer.host() else {
                continue;
            };
            let key = (material, pointer.parent_path());
            let slot = if let Some(&slot) = slot_indices.get(&key) {
                slot
            } else {
                slot_indices.try_reserve(1)?;
                slots.try_reserve(1)?;
                let slot = slots.len();
                slots.push(Channels::default());
                slot_indices.insert(key, slot);
                slot
            };
            slots[slot].record(pointer, index);
        }
        for channels in slots {
            ctx.check_cancelled()?;
            let paths = channels.paths(clip);
            let reason = if let Some(base) = BaseValues::resolve(scene, &paths) {
                if channels.flip(clip, base, &paths.offset, ctx)? {
                    continue;
                }
                "could not preserve the exact UV offset curve; the offset correction uses the authored rotation and scale"
            } else {
                "has no unambiguous zero-pivot binding; values were retained without UV conversion"
            };
            warn(ctx, pass, &paths.offset, reason);
            for index in [channels.offset, channels.scale, channels.rotation]
                .into_iter()
                .flatten()
            {
                uv_animation_loss(clip_index, index)?;
            }
        }
    }
    Ok(())
}

fn warn(ctx: &mut PassContext<'_>, pass: &'static str, path: &str, reason: &str) {
    ctx.warn_with_code(
        pass,
        "space.uv_animation_pointer",
        format!("texture transform animation pointer {path} {reason}"),
    );
}

struct BaseValues {
    offset: [f32; 2],
    rotation: f32,
    scale_y: f32,
}

impl BaseValues {
    fn resolve(scene: &Scene, paths: &Paths) -> Option<Self> {
        let base = |path| GltfAnimationPointer::parse(path)?.base_value(scene);
        let AnimationPointerValue::Vec2(offset) = base(&paths.offset)? else {
            return None;
        };
        let AnimationPointerValue::Scalar(rotation) = base(&paths.rotation)? else {
            return None;
        };
        let AnimationPointerValue::Vec2([_, scale_y]) = base(&paths.scale)? else {
            return None;
        };
        Some(Self {
            offset,
            rotation,
            scale_y,
        })
    }
}

struct Paths {
    offset: String,
    scale: String,
    rotation: String,
}

#[derive(Default)]
struct Channels {
    offset: Option<usize>,
    scale: Option<usize>,
    rotation: Option<usize>,
}

impl Channels {
    fn record(&mut self, pointer: GltfAnimationPointer, index: usize) {
        match pointer.property_name() {
            "offset" => self.offset = Some(index),
            "scale" => self.scale = Some(index),
            "rotation" => self.rotation = Some(index),
            _ => {}
        }
    }

    fn paths(&self, clip: &AnimationClip) -> Paths {
        let index = self
            .offset
            .or(self.scale)
            .or(self.rotation)
            .expect("texture transform channel");
        let AnimationTarget::Pointer(path) = &clip.channels[index].target else {
            unreachable!("texture transform pointer");
        };
        let (parent, _) = path.rsplit_once('/').expect("parsed property path");
        Paths {
            offset: format!("{parent}/offset"),
            scale: format!("{parent}/scale"),
            rotation: format!("{parent}/rotation"),
        }
    }

    fn flip(
        &self,
        clip: &mut AnimationClip,
        base: BaseValues,
        offset_path: &str,
        ctx: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        let vec2 = |index: Option<usize>| match index {
            Some(index) => match &clip.channels[index].values {
                AnimationValues::Vec2(rows) => Curve::new(&clip.channels[index], rows).map(Some),
                _ => Err(invalid_curve()),
            },
            None => Ok(None),
        };
        let offset = vec2(self.offset)?;
        let scale = changing_curve(vec2(self.scale)?, base.scale_y, |row| row[1], ctx)?;
        let rotation = match self.rotation.map(|index| &clip.channels[index]) {
            Some(channel) => match &channel.values {
                AnimationValues::Scalar(rows) => Some(Curve::new(channel, rows)?),
                _ => return Err(invalid_curve()),
            },
            None => None,
        };
        let rotation = if scale.is_some() || base.scale_y != 0.0 {
            changing_curve(rotation, base.rotation, |value| value, ctx)?
        } else {
            None
        };
        let channels = [
            offset.map(|curve| curve.channel),
            scale.map(|curve| curve.channel),
            rotation.map(|curve| curve.channel),
        ];
        // With constant rotation the correction is affine in scale. Varying rotation can
        // be represented on compatible step curves, where it adds only piecewise constants.
        let (template, exact) = {
            let mut inputs = channels.into_iter().flatten();
            let template = inputs.next();
            let exact = match template {
                Some(template)
                    if rotation.is_none()
                        || template.interpolation == AnimationInterpolation::Step =>
                {
                    same_timeline(template, inputs, ctx)?
                }
                Some(_) => false,
                None => true,
            };
            (template, exact)
        };
        let merged = match (exact, offset, scale) {
            (false, Some(offset), Some(scale)) => {
                union_linear_offset(offset, scale, base.rotation, rotation, ctx)?
            }
            _ => None,
        };
        let (template, scale, rotation) = if exact {
            (template, scale, rotation)
        } else {
            (offset.map(|curve| curve.channel), None, None)
        };

        let exact = exact || merged.is_some();
        if let Some(merged) = merged {
            let channel = &mut clip.channels[self.offset.expect("merged offset channel")];
            channel.timestamps = merged.timestamps;
            channel.values = AnimationValues::Vec2(merged.rows);
        } else if let Some(template) = template {
            let count = row_count(template).ok_or_else(invalid_curve)?;
            let mut rows = reserved(count)?;
            for index in 0..count {
                checkpoint(Some(ctx), index)?;
                let derivative = is_derivative(template, index);
                let offset = offset
                    .map_or(if derivative { [0.0; 2] } else { base.offset }, |curve| {
                        curve.rows[index]
                    });
                let scale_y = scale.map_or(if derivative { 0.0 } else { base.scale_y }, |curve| {
                    curve.rows[index][1]
                });
                let rotation = rotation.map_or(base.rotation, |curve| curve.rows[index]);
                rows.push(flip_offset(
                    offset.map(f64::from),
                    rotation,
                    f64::from(scale_y),
                    derivative,
                )?);
            }
            let values = AnimationValues::Vec2(rows);
            if let Some(index) = self.offset {
                clip.channels[index].values = values;
            } else {
                let mut timestamps = reserved(template.timestamps.len())?;
                for chunk in template.timestamps.chunks(CHECK_INTERVAL) {
                    ctx.check_cancelled()?;
                    timestamps.extend_from_slice(chunk);
                }
                let mut channel = AnimationChannel::new(
                    AnimationTarget::Pointer(offset_path.into()),
                    template.interpolation,
                    timestamps,
                    values,
                );
                channel.extrapolation = template.extrapolation;
                clip.channels.try_reserve(1)?;
                clip.channels.push(channel);
            }
        }
        if let Some(index) = self.rotation
            && let AnimationValues::Scalar(rows) = &mut clip.channels[index].values
        {
            map_rows(rows, ctx, |value| Ok(-value))?;
        }
        Ok(exact)
    }
}

struct OffsetKeys {
    timestamps: Vec<f64>,
    rows: Vec<[f32; 2]>,
}

fn union_linear_offset(
    offset: Curve<'_, [f32; 2]>,
    scale: Curve<'_, [f32; 2]>,
    base_rotation: f32,
    rotation: Option<Curve<'_, f32>>,
    ctx: &PassContext<'_>,
) -> Result<Option<OffsetKeys>, PostProcessError> {
    use AnimationExtrapolation::{Clamp, Linear, PingPong, Repeat, SourceDefault};

    if offset.channel.interpolation != AnimationInterpolation::Linear
        || scale.channel.interpolation != AnimationInterpolation::Linear
        || offset.channel.extrapolation != scale.channel.extrapolation
    {
        return Ok(None);
    }
    let offset_times = &offset.channel.timestamps;
    let scale_times = &scale.channel.timestamps;
    if offset_times.is_empty() || scale_times.is_empty() {
        return Err(invalid_curve());
    }
    let extrapolation = offset.channel.extrapolation;
    let compatible = match extrapolation {
        Clamp | Linear => true,
        SourceDefault | Repeat | PingPong => {
            offset_times.first() == scale_times.first() && offset_times.last() == scale_times.last()
        }
        _ => false,
    };
    if !compatible {
        return Ok(None);
    }
    let rotation = if let Some(curve) = rotation {
        if extrapolation == SourceDefault {
            return Ok(None);
        }
        let Some(angle) = curve.constant_value(ctx)? else {
            return Ok(None);
        };
        angle
    } else {
        base_rotation
    };

    let capacity = offset_times.len().saturating_add(scale_times.len());
    let mut timestamps = reserved(capacity)?;
    let mut rows = reserved(capacity)?;
    let (mut next_offset, mut next_scale) = (0, 0);
    while let Some(time) = offset_times
        .get(next_offset)
        .copied()
        .into_iter()
        .chain(scale_times.get(next_scale).copied())
        .reduce(f64::min)
    {
        checkpoint(Some(ctx), timestamps.len())?;
        if !(0.0..=f64::MAX).contains(&time) || timestamps.last().is_some_and(|&last| last >= time)
        {
            return Err(invalid_curve());
        }
        let sampled_offset = offset.sample_linear(time, &mut next_offset);
        let [_, sampled_scale_y] = scale.sample_linear(time, &mut next_scale);
        rows.push(flip_offset(
            sampled_offset,
            rotation,
            sampled_scale_y,
            false,
        )?);
        timestamps.push(time);
    }
    Ok(Some(OffsetKeys { timestamps, rows }))
}

#[derive(Clone, Copy)]
struct Curve<'a, T> {
    channel: &'a AnimationChannel,
    rows: &'a [T],
}

impl<'a, T> Curve<'a, T> {
    fn new(channel: &'a AnimationChannel, rows: &'a [T]) -> Result<Self, PostProcessError> {
        if row_count(channel) != Some(rows.len()) {
            return Err(invalid_curve());
        }
        Ok(Self { channel, rows })
    }
}

impl Curve<'_, f32> {
    fn constant_value(self, ctx: &PassContext<'_>) -> Result<Option<f32>, PostProcessError> {
        if !matches!(
            self.channel.extrapolation,
            AnimationExtrapolation::Clamp
                | AnimationExtrapolation::Linear
                | AnimationExtrapolation::Repeat
                | AnimationExtrapolation::PingPong
        ) {
            return Ok(None);
        }
        let key = usize::from(matches!(
            self.channel.interpolation,
            AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier
        ));
        let value = *self.rows.get(key).ok_or_else(invalid_curve)?;
        Ok(changing_curve(Some(self), value, |sample| sample, ctx)?
            .is_none()
            .then_some(value))
    }
}

impl Curve<'_, [f32; 2]> {
    fn sample_linear(self, time: f64, next: &mut usize) -> [f64; 2] {
        let timestamps = &self.channel.timestamps;
        let row = |index: usize| self.rows[index].map(f64::from);
        if timestamps.get(*next) == Some(&time) {
            let value = row(*next);
            *next += 1;
            return value;
        }
        let last = timestamps.len() - 1;
        let extrapolates = self.channel.extrapolation == AnimationExtrapolation::Linear && last > 0;
        let (from, to) = match *next {
            0 if extrapolates => (0, 1),
            0 => return row(0),
            index if index > last && extrapolates => (last, last - 1),
            index if index > last => return row(last),
            index => (index - 1, index),
        };
        let factor = (time - timestamps[from]) / (timestamps[to] - timestamps[from]);
        let start = row(from);
        let end = row(to);
        std::array::from_fn(|lane| {
            let delta = end[lane] - start[lane];
            if delta == 0.0 {
                start[lane]
            } else {
                start[lane] + delta * factor
            }
        })
    }
}

fn row_count(channel: &AnimationChannel) -> Option<usize> {
    let stride = match channel.interpolation {
        AnimationInterpolation::Step | AnimationInterpolation::Linear => 1,
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier => 3,
        _ => return None,
    };
    channel.timestamps.len().checked_mul(stride)
}

fn is_derivative(channel: &AnimationChannel, index: usize) -> bool {
    channel.interpolation == AnimationInterpolation::CubicSpline && index % 3 != 1
}

fn changing_curve<'a, T: Copy>(
    curve: Option<Curve<'a, T>>,
    base: f32,
    component: impl Fn(T) -> f32,
    ctx: &PassContext<'_>,
) -> Result<Option<Curve<'a, T>>, PostProcessError> {
    let Some(curve) = curve else {
        return Ok(None);
    };
    for (index, &row) in curve.rows.iter().enumerate() {
        checkpoint(Some(ctx), index)?;
        let expected = if is_derivative(curve.channel, index) {
            0.0
        } else {
            base
        };
        if component(row) != expected {
            return Ok(Some(curve));
        }
    }
    Ok(None)
}

fn same_timeline<'a>(
    template: &AnimationChannel,
    inputs: impl Iterator<Item = &'a AnimationChannel>,
    ctx: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    for channel in inputs {
        if template.interpolation != channel.interpolation
            || template.extrapolation != channel.extrapolation
            || template.timestamps.len() != channel.timestamps.len()
        {
            return Ok(false);
        }
        for (index, (a, b)) in template
            .timestamps
            .iter()
            .zip(&channel.timestamps)
            .enumerate()
        {
            checkpoint(Some(ctx), index)?;
            if a != b {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn invalid_curve() -> PostProcessError {
    PostProcessError::invalid("invalid texture transform animation pointer samples")
}
