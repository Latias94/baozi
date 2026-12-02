//! Runtime sampling for supported `KHR_animation_pointer` properties.
//!
//! The authored value supplies the type and source-default fallback for camera, light,
//! material, and node visibility tracks.

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationPointerValue as Value,
    AnimationTarget, AnimationValues, GltfAnimationPointer, Scene,
};

use super::{Sample, check_sample_count, narrow};
use crate::EvalError;

pub(crate) fn sample(
    clip: &AnimationClip,
    time: f64,
    scene: &Scene,
    output: &mut Vec<(GltfAnimationPointer, Value)>,
) -> Result<(), EvalError> {
    for channel in &clip.channels {
        let AnimationTarget::Pointer(path) = &channel.target else {
            continue;
        };
        let pointer = GltfAnimationPointer::parse(path)
            .ok_or(EvalError::Unsupported("animation pointer path"))?;
        let base = pointer.base_value(scene).ok_or(EvalError::InvalidData(
            "animation pointer property is undefined",
        ))?;
        let value = sample_channel(channel, time, pointer, base)?;
        // Preserve the authored ior == 0 sentinel for specular-glossiness compatibility
        // after validating the sample. Animated IOR keys require values of at least one.
        if pointer.accepts_value(base.as_slice())
            && !pointer.accepts_animated_value(base.as_slice())
        {
            continue;
        }
        output.try_reserve(1)?;
        output.push((pointer, value));
    }
    Ok(())
}

pub(super) fn sample_channel(
    channel: &AnimationChannel,
    time: f64,
    pointer: GltfAnimationPointer,
    base: Value,
) -> Result<Value, EvalError> {
    // Visibility is discrete. STEP selects a boolean key without blending states.
    if pointer.is_bool() && channel.interpolation != AnimationInterpolation::Step {
        return Err(EvalError::InvalidData(
            "boolean animation pointers require STEP interpolation",
        ));
    }
    let stride = match channel.interpolation {
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier => 3,
        AnimationInterpolation::Step | AnimationInterpolation::Linear => 1,
        _ => return Err(EvalError::Unsupported("animation pointer interpolation")),
    };
    let count = channel
        .timestamps
        .len()
        .checked_mul(stride)
        .ok_or(EvalError::InvalidData("animation sample count overflow"))?;
    let sample = Sample::at(channel, time, stride)?;
    match (&channel.values, base) {
        (AnimationValues::Bool(rows), Value::Bool(base)) => {
            check_sample_count(rows.len(), count)?;
            let value = match sample {
                Some(Sample::Key(index)) => rows[index],
                None => base,
                _ => unreachable!("STEP interpolation only samples keys"),
            };
            Ok(Value::Bool(value))
        }
        (AnimationValues::Scalar(rows), Value::Scalar(base)) => {
            let [value] = components(
                rows.as_chunks::<1>().0,
                count,
                sample,
                stride,
                pointer,
                [base],
            )?;
            Ok(Value::Scalar(value))
        }
        (AnimationValues::Vec2(rows), Value::Vec2(base)) => {
            components(rows, count, sample, stride, pointer, base).map(Value::Vec2)
        }
        (AnimationValues::Vec3(rows), Value::Vec3(base)) => {
            components(rows, count, sample, stride, pointer, base).map(Value::Vec3)
        }
        (AnimationValues::Vec4(rows), Value::Vec4(base)) => {
            components(rows, count, sample, stride, pointer, base).map(Value::Vec4)
        }
        _ => Err(EvalError::InvalidData(
            "animation pointer target and values disagree",
        )),
    }
}

fn components<const N: usize>(
    rows: &[[f32; N]],
    count: usize,
    sample: Option<Sample>,
    stride: usize,
    pointer: GltfAnimationPointer,
    base: [f32; N],
) -> Result<[f32; N], EvalError> {
    check_sample_count(rows.len(), count)?;
    let Some(sample) = sample else {
        check_value(&base, pointer.accepts_value(&base))?;
        return Ok(base);
    };
    // Property ranges constrain the source value keys. Spline tangents and Bézier control
    // points can fall outside those ranges while still defining a valid segment.
    let source_keys = match sample {
        Sample::Key(index) | Sample::Tangent { value: index, .. } => [Some(index), None],
        Sample::Line { from, to, .. } => [Some(from), (stride == 1).then_some(to)],
        Sample::Cubic { first_sample, .. } => [Some(first_sample), Some(first_sample + stride)],
    };
    for index in source_keys.into_iter().flatten() {
        check_value(&rows[index], pointer.accepts_animated_value(&rows[index]))?;
    }
    let mut value = [0.0; N];
    for (part, sampled) in value.iter_mut().zip(sample.components(rows)) {
        *part = narrow(sampled)?;
    }
    Ok(value)
}

fn check_value(value: &[f32], accepted: bool) -> Result<(), EvalError> {
    if value.iter().any(|component| !component.is_finite()) {
        return Err(EvalError::NonFinite("animation sample"));
    }
    if !accepted {
        return Err(EvalError::InvalidData(
            "animation pointer value is outside its property range",
        ));
    }
    Ok(())
}
