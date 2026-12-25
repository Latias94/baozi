use baozi_core::{AnimationChannel, AnimationInterpolation, AnimationValues, Scene};

use super::{
    align_quaternion_hemispheres, canonical_zero, clamp_marker_duration, normalize_quat_f64,
    quat_dot_f64_raw, quat_norm_f64, unit_quat_f64,
};
use crate::{PassContext, PostProcessError, PostProcessPass, passes::topology::checkpoint};

const NAME: &str = "sanitize_animations";
const UNIT_EPS: f64 = 1e-6;

/// Direct mutation counts from [`SanitizeAnimations`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SanitizeAnimationsStats {
    /// Clips modified by sanitization.
    pub clips_modified: usize,
    /// Channels dropped because they contained no keys.
    pub channels_dropped: usize,
    /// Channels whose keys had to be sorted by timestamp.
    pub channels_reordered: usize,
    /// Keys merged because they were duplicate or within `min_key_interval_sec`.
    pub keys_merged: usize,
    /// Quaternion key samples normalized or replaced from zero/non-finite values.
    pub quaternions_normalized: usize,
    /// Consecutive quaternion key samples negated for hemisphere continuity (`dot >= 0`).
    pub hemispheres_flipped: usize,
    /// Markers clamped, dropped, sorted, or deduplicated.
    pub markers_repaired: usize,
}

/// Repairs dirty animation timelines and normalizes valid clips for downstream engines and
/// exporters.
///
/// Handles both unvalidated inputs (negative timestamps, unsorted/duplicate keys, zero
/// quaternions, stale `clip.duration`) and valid scenes (non-unit non-cubic quaternions,
/// double-cover hemisphere sign flips, sub-threshold timestamps that would collide in `f32` or
/// nanosecond clocks, and unsorted/duplicate markers). Cubic quaternion key magnitudes are
/// preserved so componentwise Hermite/Bézier curves remain exact.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SanitizeAnimations {
    /// Shift clips containing negative key or marker times so all times are nonnegative.
    pub rebase_negative_times: bool,
    /// Minimum allowed gap in seconds between consecutive keys in one channel.
    /// Keys separated by at most this threshold are merged. Defaults to `0.0` (merge only
    /// exact duplicate timestamps while preserving distinct `f64` key times). Set to e.g.
    /// `1e-6` or `1e-9` to prevent downstream `f32` or nanosecond timestamp collisions.
    pub min_key_interval_sec: f64,
    /// Normalize non-cubic quaternion key samples to unit length and repair zero/non-finite keys.
    pub normalize_quaternions: bool,
    /// Enforce continuous quaternion hemisphere (`q[i-1].dot(q[i]) >= 0`) on non-cubic channels.
    pub align_quaternion_hemispheres: bool,
    /// Sort clip markers by `(time, name)` and remove exact duplicates.
    pub sort_and_dedup_markers: bool,
    /// Drop channels that have zero keys.
    pub drop_empty_channels: bool,
}

impl Default for SanitizeAnimations {
    fn default() -> Self {
        Self {
            rebase_negative_times: true,
            min_key_interval_sec: 0.0,
            normalize_quaternions: true,
            align_quaternion_hemispheres: true,
            sort_and_dedup_markers: true,
            drop_empty_channels: true,
        }
    }
}

impl SanitizeAnimations {
    /// Configures whether negative clip timestamps are rebased to start at `0.0`.
    #[must_use]
    pub const fn with_rebase_negative_times(mut self, value: bool) -> Self {
        self.rebase_negative_times = value;
        self
    }

    /// Sets the minimum separation between consecutive keys in seconds.
    #[must_use]
    pub const fn with_min_key_interval_sec(mut self, value: f64) -> Self {
        self.min_key_interval_sec = value;
        self
    }

    /// Configures quaternion unit-length normalization.
    #[must_use]
    pub const fn with_normalize_quaternions(mut self, value: bool) -> Self {
        self.normalize_quaternions = value;
        self
    }

    /// Configures consecutive quaternion hemisphere alignment.
    #[must_use]
    pub const fn with_align_quaternion_hemispheres(mut self, value: bool) -> Self {
        self.align_quaternion_hemispheres = value;
        self
    }

    /// Runs animation sanitization and returns mutation statistics.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<SanitizeAnimationsStats, PostProcessError> {
        ctx.check_cancelled()?;
        self.validate(scene)?;
        let mut stats = SanitizeAnimationsStats::default();

        for (clip_index, clip) in scene.animations.iter_mut().enumerate() {
            ctx.check_cancelled()?;
            let mut clip_changed = false;

            // 0. Drop unkeepable empty-name or non-finite-time markers before computing any shift.
            let mut dropped_markers = 0usize;
            clip.markers.retain(|marker| {
                let keep = !marker.name.is_empty() && marker.time.is_finite();
                dropped_markers += usize::from(!keep);
                keep
            });
            if dropped_markers != 0 {
                stats.markers_repaired += dropped_markers;
                clip_changed = true;
                ctx.warn(
                    NAME,
                    format!(
                        "animation clip {clip_index}: dropped {dropped_markers} invalid animation markers"
                    ),
                );
            }

            // 1. Optional clip-wide negative-time rebase to preserve cross-channel sync.
            if self.rebase_negative_times {
                let mut min_time = 0.0_f64;
                for channel in &clip.channels {
                    for (idx, &t) in channel.timestamps.iter().enumerate() {
                        checkpoint(Some(ctx), idx)?;
                        if !t.is_finite() {
                            return Err(PostProcessError::invalid(format!(
                                "animation clip {clip_index} contains a non-finite key timestamp"
                            )));
                        }
                        if t < min_time {
                            min_time = t;
                        }
                    }
                }
                for (idx, marker) in clip.markers.iter().enumerate() {
                    checkpoint(Some(ctx), idx)?;
                    if marker.time < min_time {
                        min_time = marker.time;
                    }
                }
                if min_time < 0.0 {
                    let shift = -min_time;
                    if !shift.is_finite() {
                        return Err(PostProcessError::invalid(format!(
                            "animation clip {clip_index}: negative timestamp shift overflows f64"
                        )));
                    }
                    for channel in &mut clip.channels {
                        for (idx, t) in channel.timestamps.iter_mut().enumerate() {
                            checkpoint(Some(ctx), idx)?;
                            let shifted = *t + shift;
                            if !shifted.is_finite() {
                                return Err(PostProcessError::invalid(format!(
                                    "animation clip {clip_index}: shifted timestamp overflows f64"
                                )));
                            }
                            *t = canonical_zero(shifted.max(0.0));
                        }
                    }
                    for (idx, marker) in clip.markers.iter_mut().enumerate() {
                        checkpoint(Some(ctx), idx)?;
                        let shifted = marker.time + shift;
                        if !shifted.is_finite() {
                            return Err(PostProcessError::invalid(format!(
                                "animation clip {clip_index}: shifted marker timestamp overflows f64"
                            )));
                        }
                        marker.time = canonical_zero(shifted.max(0.0));
                    }
                    if clip.duration.is_finite() {
                        let shifted = clip.duration + shift;
                        clip.duration = if shifted.is_finite() {
                            canonical_zero(shifted.max(0.0))
                        } else {
                            return Err(PostProcessError::invalid(format!(
                                "animation clip {clip_index}: shifted duration overflows f64"
                            )));
                        };
                    }
                    clip_changed = true;
                    ctx.warn(
                        NAME,
                        format!(
                            "animation clip {clip_index}: shifted negative timestamps by +{shift}s"
                        ),
                    );
                }
            }

            // 2. Sanitize each channel.
            let mut kept_channels = Vec::new();
            kept_channels.try_reserve(clip.channels.len())?;
            let mut max_key_time = 0.0_f64;

            for (ch_index, mut channel) in clip.channels.drain(..).enumerate() {
                ctx.check_cancelled()?;
                if channel.timestamps.is_empty() {
                    if self.drop_empty_channels {
                        stats.channels_dropped += 1;
                        clip_changed = true;
                        ctx.warn(
                            NAME,
                            format!("animation clip {clip_index}: dropped empty animation channel"),
                        );
                        continue;
                    }
                    kept_channels.push(channel);
                    continue;
                }
                let channel_changed =
                    sanitize_channel(&mut channel, clip_index, ch_index, self, &mut stats, ctx)?;
                clip_changed |= channel_changed;
                if let Some(&last) = channel.timestamps.last() {
                    max_key_time = max_key_time.max(last);
                }
                kept_channels.push(channel);
            }
            clip.channels = kept_channels;

            // 3. Reconcile clip duration so every key timestamp fits within [0, duration].
            if !clip.duration.is_finite() || clip.duration < max_key_time {
                clip.duration = canonical_zero(max_key_time.max(0.0));
                clip_changed = true;
            } else if clip.duration == 0.0 {
                clip.duration = 0.0;
            }

            // 4. Sanitize and optionally sort/dedup clip markers.
            let marker_edits = sanitize_markers(
                &mut clip.markers,
                clip.duration,
                self.sort_and_dedup_markers,
                ctx,
            )?;
            if marker_edits != 0 {
                stats.markers_repaired += marker_edits;
                clip_changed = true;
            }

            stats.clips_modified += usize::from(clip_changed);
        }
        Ok(stats)
    }
}

impl PostProcessPass for SanitizeAnimations {
    fn name(&self) -> &'static str {
        NAME
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if !self.min_key_interval_sec.is_finite() || self.min_key_interval_sec < 0.0 {
            return Err(PostProcessError::invalid(
                "min_key_interval_sec must be finite and nonnegative",
            ));
        }
        Ok(())
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}

fn sanitize_channel(
    channel: &mut AnimationChannel,
    clip_index: usize,
    channel_index: usize,
    cfg: &SanitizeAnimations,
    stats: &mut SanitizeAnimationsStats,
    ctx: &mut PassContext<'_>,
) -> Result<bool, PostProcessError> {
    if channel.interpolation == AnimationInterpolation::Slerp
        && !matches!(channel.values, AnimationValues::Quat(_))
    {
        return Err(PostProcessError::invalid(format!(
            "animation clip {clip_index} channel {channel_index}: Slerp requires quaternion values"
        )));
    }
    if matches!(channel.values, AnimationValues::Bool(_))
        && channel.interpolation != AnimationInterpolation::Step
    {
        return Err(PostProcessError::invalid(format!(
            "animation clip {clip_index} channel {channel_index}: Bool values require Step interpolation"
        )));
    }

    let stride = match channel.interpolation {
        AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier => 3usize,
        AnimationInterpolation::Step
        | AnimationInterpolation::Linear
        | AnimationInterpolation::Slerp => 1usize,
        _ => return Ok(false),
    };
    let key_count = channel.timestamps.len();
    for (i, t) in channel.timestamps.iter_mut().enumerate() {
        checkpoint(Some(ctx), i)?;
        if !t.is_finite() || *t < 0.0 {
            return Err(PostProcessError::invalid(format!(
                "animation clip {clip_index} channel {channel_index}: invalid timestamp {t}"
            )));
        }
        *t = canonical_zero(*t);
    }
    check_value_len_and_finiteness(
        &channel.values,
        key_count,
        stride,
        clip_index,
        channel_index,
        ctx,
    )?;

    let mut changed = false;

    // Sort keys stably if timestamps are out of order.
    let needs_sort = channel.timestamps.windows(2).any(|pair| pair[0] > pair[1]);
    if needs_sort {
        let mut order: Vec<usize> = Vec::new();
        order.try_reserve_exact(key_count)?;
        order.extend(0..key_count);
        order.sort_by(|&a, &b| channel.timestamps[a].total_cmp(&channel.timestamps[b]));
        let mut sorted_times = Vec::new();
        sorted_times.try_reserve_exact(key_count)?;
        for (idx, &i) in order.iter().enumerate() {
            checkpoint(Some(ctx), idx)?;
            sorted_times.push(channel.timestamps[i]);
        }
        channel.timestamps = sorted_times;
        reorder_values(&mut channel.values, &order, stride, ctx)?;
        stats.channels_reordered += 1;
        changed = true;
    }

    // Collapse exact duplicates and keys within min_key_interval_sec.
    let needs_merge = channel
        .timestamps
        .windows(2)
        .any(|pair| pair[1] - pair[0] <= cfg.min_key_interval_sec);
    if needs_merge {
        let mut kept_indices: Vec<usize> = Vec::new();
        kept_indices.try_reserve(key_count)?;
        let mut kept_times: Vec<f64> = Vec::new();
        kept_times.try_reserve(key_count)?;
        for (i, &t) in channel.timestamps.iter().enumerate() {
            checkpoint(Some(ctx), i)?;
            if let Some(&prev_t) = kept_times.last()
                && t - prev_t <= cfg.min_key_interval_sec
            {
                let last_slot = kept_indices.len() - 1;
                kept_indices[last_slot] = i;
                if i + 1 == key_count
                    && kept_times.len() >= 2
                    && t > kept_times[kept_times.len() - 2]
                {
                    kept_times[last_slot] = t;
                }
                stats.keys_merged += 1;
                continue;
            }
            kept_indices.push(i);
            kept_times.push(t);
        }
        channel.timestamps = kept_times;
        reorder_values(&mut channel.values, &kept_indices, stride, ctx)?;
        changed = true;
    }

    // Quaternion repair, normalization (non-cubic only), and hemisphere continuity.
    if let AnimationValues::Quat(quats) = &mut channel.values {
        let sample_offset = usize::from(stride == 3);
        // Validate tangent/control slots are finite for cubic channels.
        if stride == 3 {
            for (idx, q) in quats.iter().enumerate() {
                checkpoint(Some(ctx), idx)?;
                if idx % 3 != 1 && !q.iter().all(|v| v.is_finite()) {
                    return Err(PostProcessError::invalid(format!(
                        "animation clip {clip_index} channel {channel_index}: non-finite cubic quaternion tangent/control point"
                    )));
                }
            }
        }

        if cfg.align_quaternion_hemispheres && stride == 1 && quats.len() > 1 {
            // Align hemispheres against original f64 unit vectors BEFORE any f32 normalization
            // so exact/near-180-degree arcs match baozi-eval.
            let flipped = align_quaternion_hemispheres(quats);
            if flipped != 0 {
                stats.hemispheres_flipped += flipped;
                changed = true;
            }
        }

        if cfg.normalize_quaternions {
            let mut zero_replaced = 0usize;
            if stride == 3 {
                // Preserve valid non-unit cubic quaternion magnitudes so componentwise
                // Hermite/Bezier curves stay exact; only repair zero/non-finite value keys.
                for (idx, q) in quats.iter_mut().skip(sample_offset).step_by(3).enumerate() {
                    checkpoint(Some(ctx), idx)?;
                    let norm = quat_norm_f64(*q);
                    if norm == 0.0 || !norm.is_finite() {
                        *q = [0.0, 0.0, 0.0, 1.0];
                        zero_replaced += 1;
                        stats.quaternions_normalized += 1;
                        changed = true;
                    }
                }
            } else {
                // Snapshot original f64 unit vectors so f32 normalization never inverts a
                // near-orthogonal hemisphere dot sign between adjacent keys.
                let mut orig_units = Vec::new();
                orig_units.try_reserve_exact(quats.len())?;
                for (idx, &q) in quats.iter().enumerate() {
                    checkpoint(Some(ctx), idx)?;
                    orig_units.push(unit_quat_f64(q));
                }

                let mut candidate = Vec::new();
                candidate.try_reserve_exact(quats.len())?;
                for (idx, &q) in quats.iter().enumerate() {
                    checkpoint(Some(ctx), idx)?;
                    let norm = quat_norm_f64(q);
                    if norm == 0.0 || !norm.is_finite() {
                        candidate.push(([0.0, 0.0, 0.0, 1.0], true, true));
                    } else if (norm - 1.0).abs() > UNIT_EPS {
                        let normalized = normalize_quat_f64(q).unwrap_or([0.0, 0.0, 0.0, 1.0]);
                        candidate.push((normalized, true, false));
                    } else {
                        candidate.push((q, false, false));
                    }
                }

                // Revert normalization on any pair where f32 rounding inverted the sign of a
                // near-orthogonal dot product relative to the original f64 unit vectors.
                for i in 1..quats.len() {
                    if let (Some(oa), Some(ob)) = (orig_units[i - 1], orig_units[i]) {
                        let orig_dot = quat_dot_f64_raw(oa, ob);
                        if let (Some(na), Some(nb)) = (
                            unit_quat_f64(candidate[i - 1].0),
                            unit_quat_f64(candidate[i].0),
                        ) {
                            let new_dot = quat_dot_f64_raw(na, nb);
                            if (orig_dot >= 0.0 && new_dot < 0.0)
                                || (orig_dot < 0.0 && new_dot >= 0.0)
                            {
                                if !candidate[i - 1].2 {
                                    candidate[i - 1] = (quats[i - 1], false, false);
                                }
                                if !candidate[i].2 {
                                    candidate[i] = (quats[i], false, false);
                                }
                            }
                        }
                    }
                }

                for (q, (new_q, did_change, was_zero)) in quats.iter_mut().zip(candidate) {
                    if did_change {
                        *q = new_q;
                        stats.quaternions_normalized += 1;
                        zero_replaced += usize::from(was_zero);
                        changed = true;
                    }
                }
            }
            if zero_replaced != 0 {
                ctx.warn(
                    NAME,
                    format!(
                        "animation clip {clip_index}: replaced {zero_replaced} zero or non-finite quaternion samples with identity"
                    ),
                );
            }
        }
    }

    Ok(changed)
}

fn check_value_len_and_finiteness(
    values: &AnimationValues,
    keys: usize,
    stride: usize,
    clip_index: usize,
    channel_index: usize,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    let expected = keys
        .checked_mul(stride)
        .ok_or_else(|| PostProcessError::invalid("animation sample count overflow"))?;
    let bad_len = || {
        PostProcessError::invalid(format!(
            "animation clip {clip_index} channel {channel_index}: payload length does not match timestamps and interpolation"
        ))
    };
    let non_finite = || {
        PostProcessError::invalid(format!(
            "animation clip {clip_index} channel {channel_index}: animation sample contains non-finite value"
        ))
    };
    match values {
        AnimationValues::Bool(v) => {
            if stride != 1 || v.len() != keys {
                return Err(bad_len());
            }
        }
        AnimationValues::Scalar(v) => {
            if v.len() != expected {
                return Err(bad_len());
            }
            for (idx, x) in v.iter().enumerate() {
                checkpoint(Some(ctx), idx)?;
                if !x.is_finite() {
                    return Err(non_finite());
                }
            }
        }
        AnimationValues::Vec2(v) => {
            if v.len() != expected {
                return Err(bad_len());
            }
            for (idx, row) in v.iter().enumerate() {
                checkpoint(Some(ctx), idx)?;
                if !row.iter().all(|x| x.is_finite()) {
                    return Err(non_finite());
                }
            }
        }
        AnimationValues::Vec3(v) => {
            if v.len() != expected {
                return Err(bad_len());
            }
            for (idx, row) in v.iter().enumerate() {
                checkpoint(Some(ctx), idx)?;
                if !row.iter().all(|x| x.is_finite()) {
                    return Err(non_finite());
                }
            }
        }
        AnimationValues::Vec4(v) => {
            if v.len() != expected {
                return Err(bad_len());
            }
            for (idx, row) in v.iter().enumerate() {
                checkpoint(Some(ctx), idx)?;
                if !row.iter().all(|x| x.is_finite()) {
                    return Err(non_finite());
                }
            }
        }
        AnimationValues::Quat(v) => {
            // Non-finite quaternion value keys are repaired by normalize_quaternions (when enabled),
            // while cubic tangents are validated separately above.
            if v.len() != expected {
                return Err(bad_len());
            }
        }
        AnimationValues::MorphWeights {
            target_count,
            values,
        } => {
            if *target_count == 0 || expected.checked_mul(*target_count) != Some(values.len()) {
                return Err(bad_len());
            }
            for (idx, w) in values.iter().enumerate() {
                checkpoint(Some(ctx), idx)?;
                if !w.is_finite() {
                    return Err(non_finite());
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn reorder_values(
    values: &mut AnimationValues,
    indices: &[usize],
    stride: usize,
    ctx: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    fn remap_slice<T: Copy>(
        src: &[T],
        indices: &[usize],
        stride: usize,
        ctx: &PassContext<'_>,
    ) -> Result<Vec<T>, PostProcessError> {
        let cap = indices
            .len()
            .checked_mul(stride)
            .ok_or_else(|| PostProcessError::invalid("animation value capacity overflow"))?;
        let mut out = Vec::new();
        out.try_reserve_exact(cap)?;
        for (idx, &k) in indices.iter().enumerate() {
            checkpoint(Some(ctx), idx)?;
            let start = k * stride;
            out.extend_from_slice(&src[start..start + stride]);
        }
        Ok(out)
    }
    match values {
        AnimationValues::Bool(v) => *v = remap_slice(v, indices, stride, ctx)?,
        AnimationValues::Scalar(v) => *v = remap_slice(v, indices, stride, ctx)?,
        AnimationValues::Vec2(v) => *v = remap_slice(v, indices, stride, ctx)?,
        AnimationValues::Vec3(v) => *v = remap_slice(v, indices, stride, ctx)?,
        AnimationValues::Vec4(v) => *v = remap_slice(v, indices, stride, ctx)?,
        AnimationValues::Quat(v) => *v = remap_slice(v, indices, stride, ctx)?,
        AnimationValues::MorphWeights {
            target_count,
            values,
        } => {
            *values = remap_slice(values, indices, stride * *target_count, ctx)?;
        }
        _ => {}
    }
    Ok(())
}

fn sanitize_markers(
    markers: &mut Vec<baozi_core::AnimationMarker>,
    clip_duration: f64,
    sort_and_dedup: bool,
    ctx: &PassContext<'_>,
) -> Result<usize, PostProcessError> {
    if markers.is_empty() {
        return Ok(0);
    }
    let mut repairs = 0usize;
    for (idx, marker) in markers.iter_mut().enumerate() {
        checkpoint(Some(ctx), idx)?;
        let clamped_time = canonical_zero(marker.time.clamp(0.0, clip_duration));
        if clamped_time.to_bits() != marker.time.to_bits() {
            marker.time = clamped_time;
            repairs += 1;
        }
        if let Some(dur) = marker.duration {
            if !dur.is_finite() || dur < 0.0 {
                marker.duration = None;
                repairs += 1;
            } else {
                let safe_dur = clamp_marker_duration(marker.time, dur, clip_duration);
                if safe_dur.to_bits() != dur.to_bits() {
                    marker.duration = Some(safe_dur);
                    repairs += 1;
                }
            }
        }
    }
    if sort_and_dedup && markers.len() > 1 {
        let was_sorted = markers.windows(2).all(|pair| {
            pair[0]
                .time
                .total_cmp(&pair[1].time)
                .then_with(|| pair[0].name.cmp(&pair[1].name))
                .is_le()
        });
        if !was_sorted {
            markers.sort_by(|a, b| a.time.total_cmp(&b.time).then_with(|| a.name.cmp(&b.name)));
            repairs += 1;
        }
        // Deduplicate identical markers across each `(time, name)` group (including non-adjacent
        // duplicates separated by differing durations or metadata), preserving first-seen order.
        let mut unique: Vec<baozi_core::AnimationMarker> = Vec::new();
        unique.try_reserve(markers.len())?;
        let mut group_start = 0usize;
        for (idx, marker) in markers.drain(..).enumerate() {
            checkpoint(Some(ctx), idx)?;
            if let Some(last) = unique.last()
                && (last.time.to_bits() != marker.time.to_bits() || last.name != marker.name)
            {
                group_start = unique.len();
            }
            let is_dup = unique[group_start..].iter().any(|existing| {
                existing.duration.map(f64::to_bits) == marker.duration.map(f64::to_bits)
                    && existing.metadata == marker.metadata
            });
            if is_dup {
                repairs += 1;
            } else {
                unique.push(marker);
            }
        }
        *markers = unique;
    }
    Ok(repairs)
}
