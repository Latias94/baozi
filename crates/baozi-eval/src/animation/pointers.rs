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
) -> Result<Vec<(GltfAnimationPointer, Value)>, EvalError> {
    let mut output = Vec::new();
    for channel in &clip.channels {
        let AnimationTarget::Pointer(path) = &channel.target else {
            continue;
        };
        let pointer = GltfAnimationPointer::parse(path)
            .ok_or(EvalError::Unsupported("animation pointer path"))?;
        let base = pointer.base_value(scene).ok_or(EvalError::InvalidData(
            "animation pointer property is undefined",
        ))?;
        let value = sample_channel(channel, time, base)?;
        if !pointer.accepts_value(value.as_slice()) {
            return Err(EvalError::InvalidData(
                "animation pointer value is outside its property range",
            ));
        }
        output.try_reserve(1)?;
        output.push((pointer, value));
    }
    Ok(output)
}

fn sample_channel(channel: &AnimationChannel, time: f64, base: Value) -> Result<Value, EvalError> {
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
        (AnimationValues::Scalar(rows), Value::Scalar(base)) => {
            check_sample_count(rows.len(), count)?;
            let value = match sample {
                Some(sample) => narrow(sample.component(|index| rows[index]))?,
                None => base,
            };
            Ok(Value::Scalar(value))
        }
        (AnimationValues::Vec2(rows), Value::Vec2(base)) => {
            components(rows, count, sample, base).map(Value::Vec2)
        }
        (AnimationValues::Vec3(rows), Value::Vec3(base)) => {
            components(rows, count, sample, base).map(Value::Vec3)
        }
        (AnimationValues::Vec4(rows), Value::Vec4(base)) => {
            components(rows, count, sample, base).map(Value::Vec4)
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
    base: [f32; N],
) -> Result<[f32; N], EvalError> {
    check_sample_count(rows.len(), count)?;
    let Some(sample) = sample else {
        return Ok(base);
    };
    let mut value = [0.0; N];
    for (part, sampled) in value.iter_mut().zip(sample.components(rows)) {
        *part = narrow(sampled)?;
    }
    Ok(value)
}
