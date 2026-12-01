use std::mem::size_of;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    Scene,
};
use baozi_import::util::{
    alloc::try_reserve_exact,
    number::{parse_f64, parse_u64},
    text::TextScanner,
};
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError};

use super::{DECODED_BYTES, Joint, Span, Tokens, finite_f32, recover, reserve_bytes};

const DEFAULT_FRAME_TIME: f64 = 1.0 / 30.0;

pub(super) fn read(
    mut tokens: Tokens<'_>,
    scene: &mut Scene,
    joints: &[Joint],
    scene_bytes: &mut ByteReservation,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let frames = tokens.label("Frames", ctx)?;
    let declared = parse_u64(frames.text).map_err(|_| {
        frames
            .span
            .invalid(ctx, "BVH requires a nonnegative frame count")
    })?;
    tokens.expect("Frame", ctx)?;
    let time = tokens.label("Time", ctx)?;
    let mut interval = frame_time(parse_f64(time.text).ok(), time.span, ctx)?;
    let eof = tokens.eof;
    let rows = tokens.into_rows(ctx)?;
    ctx.report_progress("bvh-motion", None)?;

    let track_count = joints.iter().try_fold(0usize, |count, joint| {
        count
            .checked_add(joint.channels.track_count())
            .ok_or_else(count_overflow)
    })?;
    let width = track_count.checked_mul(3).ok_or_else(count_overflow)?;
    let frames = complete_frames(rows.clone(), width, declared, eof, ctx)?;
    if frames == 0 {
        return Ok(());
    }
    let last_frame = (frames - 1) as f64;
    if !(last_frame * interval).is_finite() {
        interval = frame_time(None, time.span, ctx)?;
    }

    let samples = frames.checked_mul(track_count).ok_or_else(count_overflow)?;
    let key_bytes = size_of::<f64>() + size_of::<[f32; 3]>();
    let animation_bytes = track_count
        .checked_mul(size_of::<AnimationChannel>())
        .and_then(|bytes| bytes.checked_add(size_of::<AnimationClip>()))
        .and_then(|bytes| bytes.checked_add(samples.checked_mul(key_bytes)?))
        .ok_or_else(count_overflow)?;
    DecodeBudget::new(*ctx.limits(), ctx.budget())
        .with_resource(DECODED_BYTES)
        .check_array::<u8>(animation_bytes)?;
    reserve_bytes(scene_bytes, animation_bytes, 1)?;
    let mut channels = Vec::new();
    try_reserve_exact(&mut channels, track_count, DECODED_BYTES)?;
    for joint in joints {
        ctx.check_cancelled()?;
        if joint.channels.translation.is_some() {
            channels.push(track(AnimationTarget::NodeTranslation(joint.id), frames)?);
        }
        channels.push(track(
            AnimationTarget::NodeEulerRotation {
                node: joint.id,
                order: joint.channels.order,
            },
            frames,
        )?);
    }
    decode_rows(rows, frames, interval, joints, &mut channels, ctx)?;
    try_reserve_exact(&mut scene.animations, 1, DECODED_BYTES)?;
    scene
        .animations
        .push(AnimationClip::new(last_frame * interval, channels));
    Ok(())
}

fn frame_time(
    value: Option<f64>,
    span: Span,
    ctx: &mut ImportContext<'_>,
) -> Result<f64, ImportError> {
    if let Some(value) = value.filter(|value| value.is_finite() && *value > 0.0) {
        return Ok(value);
    }
    recover(
        ctx,
        "bvh.invalid_frame_time",
        "BVH Frame Time must be positive and produce a finite timeline",
        span,
    )?;
    Ok(DEFAULT_FRAME_TIME)
}

fn complete_frames(
    rows: TextScanner<'_>,
    width: usize,
    declared: u64,
    eof: Span,
    ctx: &mut ImportContext<'_>,
) -> Result<usize, ImportError> {
    let mut frames = 0;
    for line in rows {
        ctx.check_cancelled()?;
        let row = line.text.trim_ascii();
        if row.is_empty() {
            continue;
        }
        let span = Span::line(line);
        if frames as u64 == declared {
            return Err(span.invalid(ctx, "BVH contains more rows than the declared frame count"));
        }
        let mut columns = 0;
        for _ in row.split_ascii_whitespace() {
            if columns == width {
                return Err(span.invalid(
                    ctx,
                    "BVH frame row contains more values than declared channels",
                ));
            }
            if columns % 256 == 0 {
                ctx.check_cancelled()?;
            }
            columns += 1;
        }
        if columns != width {
            truncated(frames, declared, span, ctx)?;
            return Ok(frames);
        }
        frames += 1;
    }
    if frames as u64 != declared {
        truncated(frames, declared, eof, ctx)?;
    }
    Ok(frames)
}

fn truncated(
    frames: usize,
    declared: u64,
    span: Span,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    recover(
        ctx,
        "bvh.truncated_frames",
        format!(
            "BVH contains {frames} complete frame rows before truncation, with {declared} declared"
        ),
        span,
    )
}

fn count_overflow() -> ImportError {
    ImportError::invalid_data("BVH animation count overflow")
}

fn track(target: AnimationTarget, frames: usize) -> Result<AnimationChannel, ImportError> {
    let mut times = Vec::new();
    let mut values = Vec::new();
    try_reserve_exact(&mut times, frames, DECODED_BYTES)?;
    try_reserve_exact(&mut values, frames, DECODED_BYTES)?;
    Ok(AnimationChannel::new(
        target,
        AnimationInterpolation::Linear,
        times,
        AnimationValues::Vec3(values),
    ))
}

fn decode_rows(
    rows: TextScanner<'_>,
    frames: usize,
    interval: f64,
    joints: &[Joint],
    channels: &mut [AnimationChannel],
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut frame = 0;
    for line in rows {
        ctx.check_cancelled()?;
        let mut columns = line.text.split_ascii_whitespace().peekable();
        if columns.peek().is_none() {
            continue;
        }
        let timestamp = frame as f64 * interval;
        let span = Span::line(line);
        let mut track = 0;
        for (index, joint) in joints.iter().enumerate() {
            if index % 256 == 0 {
                ctx.check_cancelled()?;
            }
            let mut values = [0.0; 6];
            for value in &mut values[..joint.channels.track_count() * 3] {
                *value = columns
                    .next()
                    .and_then(finite_f32)
                    .ok_or_else(|| span.invalid(ctx, "BVH frames require finite channel values"))?;
            }
            if let Some(axes) = joint.channels.translation {
                let [x, y, z] = axes.map(|axis| values[axis]);
                let [ox, oy, oz] = joint.offset;
                let translation = [x + ox, y + oy, z + oz];
                if !translation.into_iter().all(f32::is_finite) {
                    return Err(span.invalid(ctx, "BVH local translation overflow"));
                }
                key(&mut channels[track], timestamp, translation);
                track += 1;
            }
            let angles = joint
                .channels
                .rotation
                .map(|axis| values[axis].to_radians());
            key(&mut channels[track], timestamp, angles);
            track += 1;
        }
        frame += 1;
        if frame == frames {
            break;
        }
    }
    Ok(())
}

fn key(channel: &mut AnimationChannel, time: f64, sample: [f32; 3]) {
    if let AnimationValues::Vec3(samples) = &mut channel.values {
        channel.timestamps.push(time);
        samples.push(sample);
    }
}
