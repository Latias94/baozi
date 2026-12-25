use std::collections::{HashMap, hash_map::Entry};

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationExtrapolation,
    AnimationInterpolation as Interpolation, AnimationTarget, AnimationValues, MeshInstanceId,
    Scene,
};
use baozi_export::{ExportContext, ExportError};

use super::CHECK_ROWS;

// Limit the number of output scalars, including static lanes and cubic tangents.
const MAX_KEYS: usize = 1 << 20;
const MAX_SUBDIVISIONS: usize = 16;

pub(super) struct Group<'a> {
    first_channel: usize,
    has_dense: bool,
    has_duplicates: bool,
    tracks: HashMap<usize, Option<&'a AnimationChannel>>,
}

pub(super) fn collect<'a>(
    clip: &'a AnimationClip,
    ctx: &ExportContext<'_>,
) -> Result<HashMap<MeshInstanceId, Group<'a>>, ExportError> {
    let mut groups = HashMap::new();
    for (index, channel) in clip.channels.iter().enumerate() {
        ctx.check_cancelled()?;
        let AnimationTarget::SparseMorphWeight {
            instance,
            target_index,
        } = channel.target
        else {
            continue;
        };
        groups.try_reserve(1).map_err(|_| capacity_error())?;
        let group = groups.entry(instance).or_insert_with(|| Group {
            first_channel: index,
            has_dense: false,
            has_duplicates: false,
            tracks: HashMap::new(),
        });
        group.tracks.try_reserve(1).map_err(|_| capacity_error())?;
        match group.tracks.entry(target_index as usize) {
            Entry::Occupied(mut entry) => {
                entry.insert(None);
                group.has_duplicates = true;
            }
            Entry::Vacant(entry) => {
                entry.insert(Some(channel));
            }
        }
    }
    if !groups.is_empty() {
        for channel in &clip.channels {
            ctx.check_cancelled()?;
            if let AnimationTarget::MeshInstanceMorphWeights(instance) = channel.target
                && let Some(group) = groups.get_mut(&instance)
            {
                group.has_dense = true;
            }
        }
    }
    Ok(groups)
}

impl Group<'_> {
    pub(super) fn should_write(
        &self,
        channel_index: usize,
        ctx: &mut ExportContext<'_>,
    ) -> Result<bool, ExportError> {
        // Emit the grouped sampler at the first sparse channel's position in the clip.
        if self.first_channel != channel_index {
            return Ok(false);
        }
        if self.has_dense {
            ctx.warn_loss(
                "gltf.animation_target",
                "omitted sparse morph tracks that conflict with a grouped morph channel",
            )?;
            return Ok(false);
        }
        if self.has_duplicates {
            ctx.warn_loss(
                "gltf.animation_target",
                "omitted duplicate sparse morph tracks for the same target",
            )?;
        }
        Ok(self.tracks.values().any(Option::is_some))
    }

    pub(super) fn synthesize(
        &self,
        scene: &Scene,
        id: MeshInstanceId,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(AnimationChannel, bool), ExportError> {
        let instance = &scene[id];
        let mesh = &scene[instance.mesh];
        let target_count = mesh.morph_targets.len();
        if target_count > MAX_KEYS {
            return Err(capacity_error());
        }
        let base = instance
            .morph_weights
            .as_deref()
            .unwrap_or(&mesh.default_morph_weights);
        let mut tracks = reserve(self.tracks.len())?;
        for (&lane, &channel) in &self.tracks {
            ctx.check_cancelled()?;
            if let Some(channel) = channel {
                let AnimationValues::Scalar(values) = &channel.values else {
                    return Err(ExportError::invalid_data(
                        "sparse morph keys must be scalar",
                    ));
                };
                tracks.push(Track {
                    lane,
                    channel,
                    values,
                    base: base[lane],
                });
            }
        }
        tracks.sort_unstable_by_key(|track| track.lane);

        let first = tracks
            .first()
            .expect("at least one nonconflicting track")
            .channel;
        let all_clamp = tracks
            .iter()
            .all(|track| track.channel.extrapolation == AnimationExtrapolation::Clamp);
        let all_cubic_or_bezier = tracks.iter().all(|track| {
            matches!(
                track.channel.interpolation,
                Interpolation::CubicSpline | Interpolation::Bezier
            )
        });
        let has_bezier = tracks
            .iter()
            .any(|track| track.channel.interpolation == Interpolation::Bezier);
        let lowered_bezier: Option<Vec<AnimationChannel>> = if all_clamp
            && all_cubic_or_bezier
            && has_bezier
            && same_times(&tracks, &first.timestamps, ctx)?
        {
            // Lower Bezier tracks against the actual quantized f32 glTF timestamps so Hermite
            // derivatives match the exported interval durations (preventing shape drift when f64
            // times round to distinct f32 grid points). Fall back to linear resampling if f32
            // timestamps collide or lowering overflows.
            let mut quantized_times = Vec::with_capacity(first.timestamps.len());
            let mut prev = f32::NEG_INFINITY;
            let mut monotonic = true;
            for &source in &first.timestamps {
                let q = source as f32;
                if !q.is_finite() || q <= prev {
                    monotonic = false;
                    break;
                }
                quantized_times.push(f64::from(q));
                prev = q;
            }
            if monotonic {
                tracks
                    .iter()
                    .map(|track| {
                        let mut channel = track.channel.clone();
                        if channel.interpolation == Interpolation::Bezier {
                            channel.timestamps = quantized_times.clone();
                            let mut cubic =
                                baozi_core::lower_bezier_to_cubic_spline(&channel).ok()?;
                            // Preserve original f64 timestamps so write_sampler still detects
                            // quantization and reports gltf.animation_time_precision.
                            cubic.timestamps = track.channel.timestamps.clone();
                            Some(cubic)
                        } else {
                            Some(channel)
                        }
                    })
                    .collect()
            } else {
                None
            }
        } else {
            None
        };
        if let Some(lowered) = &lowered_bezier {
            for (track, channel) in tracks.iter_mut().zip(lowered) {
                let AnimationValues::Scalar(values) = &channel.values else {
                    return Err(ExportError::invalid_data(
                        "sparse morph keys must be scalar",
                    ));
                };
                track.channel = channel;
                track.values = values;
            }
        }
        let first = tracks
            .first()
            .expect("at least one nonconflicting track")
            .channel;
        let uniform = tracks
            .iter()
            .all(|track| track.channel.interpolation == first.interpolation);
        let exact = all_clamp
            && uniform
            && match first.interpolation {
                Interpolation::Linear | Interpolation::Step => true,
                Interpolation::CubicSpline => same_times(&tracks, &first.timestamps, ctx)?,
                _ => false,
            };
        let interpolation = match (exact, first.interpolation) {
            // A single clamped cubic sample is constant. glTF requires two cubic keys.
            (true, Interpolation::CubicSpline) if first.timestamps.len() == 1 => {
                Interpolation::Step
            }
            (true, interpolation) => interpolation,
            (false, Interpolation::Step) if uniform => Interpolation::Step,
            _ => Interpolation::Linear,
        };
        if !exact {
            ctx.warn_loss(
                "gltf.animation_morph_resample",
                "resampled independent morph tracks onto a common glTF weights timeline",
            )?;
        }
        if !all_clamp {
            ctx.warn_loss(
                "gltf.animation_extrapolation",
                "glTF clamps the combined morph animation outside its key interval",
            )?;
        }

        let cubic = interpolation == Interpolation::CubicSpline;
        let stride = target_count
            .checked_mul(if cubic { 3 } else { 1 })
            .ok_or_else(capacity_error)?;
        let key_limit = MAX_KEYS / stride;
        let (keys, collided) = if cubic {
            // Exact cubic synthesis already established a shared timeline.
            union_times(&tracks[..1], key_limit, ctx)?
        } else {
            union_times(&tracks, key_limit, ctx)?
        };
        let (interpolation, stride) = if cubic && keys.len() == 1 {
            // Rounding can turn a cubic curve into one sample. Keep its value as a step.
            (Interpolation::Step, target_count)
        } else {
            (interpolation, stride)
        };
        let cubic = interpolation == Interpolation::CubicSpline;
        let times = if exact {
            keys.into_iter().map(|key| key.time).collect()
        } else {
            resample_times(&tracks, &keys, key_limit, interpolation, ctx)?
        };
        let count = times.len().checked_mul(stride).ok_or_else(capacity_error)?;
        let mut values = reserve(count)?;
        for &time in &times {
            ctx.check_cancelled()?;
            let cubic_key = cubic.then(|| {
                first
                    .timestamps
                    .binary_search_by(|key| key.total_cmp(&time))
                    .expect("retained cubic key")
            });
            let start = values.len();
            if cubic {
                values.resize(start + target_count, 0.0);
            }
            values.extend_from_slice(base);
            if cubic {
                values.resize(start + stride, 0.0);
            }
            for chunk in tracks.chunks(CHECK_ROWS) {
                ctx.check_cancelled()?;
                for track in chunk {
                    let offset = start + track.lane;
                    if let Some(key) = cubic_key {
                        for row in 0..3 {
                            values[offset + row * target_count] = track.values[3 * key + row];
                        }
                    } else {
                        values[offset] = track.sample(time)?;
                    }
                }
            }
        }
        Ok((
            AnimationChannel::new(
                AnimationTarget::MeshInstanceMorphWeights(id),
                interpolation,
                times,
                AnimationValues::MorphWeights {
                    target_count,
                    values,
                },
            ),
            collided,
        ))
    }
}

struct Track<'a> {
    lane: usize,
    channel: &'a AnimationChannel,
    values: &'a [f32],
    base: f32,
}

impl Track<'_> {
    fn is_curved(&self) -> bool {
        matches!(
            self.channel.interpolation,
            Interpolation::CubicSpline | Interpolation::Bezier
        )
    }

    fn is_periodic(&self) -> bool {
        matches!(
            self.channel.extrapolation,
            AnimationExtrapolation::Repeat | AnimationExtrapolation::PingPong
        )
    }

    fn key_value_index(&self, key: usize) -> usize {
        if self.is_curved() { 3 * key + 1 } else { key }
    }

    fn sample(&self, mut time: f64) -> Result<f32, ExportError> {
        let times = &self.channel.timestamps;
        let first = times[0];
        let last = times[times.len() - 1];
        if time < first || time > last {
            let before = time < first;
            match self.channel.extrapolation {
                AnimationExtrapolation::SourceDefault => return Ok(self.base),
                AnimationExtrapolation::Linear
                    if times.len() > 1 && self.channel.interpolation != Interpolation::Step =>
                {
                    return self.extend_linearly(time, before);
                }
                AnimationExtrapolation::Repeat | AnimationExtrapolation::PingPong
                    if times.len() > 1 =>
                {
                    let span = last - first;
                    let mirrored = self.channel.extrapolation == AnimationExtrapolation::PingPong;
                    let scale = if mirrored && span > f64::MAX / 2.0 {
                        0.5
                    } else {
                        1.0
                    };
                    let period = span * scale * if mirrored { 2.0 } else { 1.0 };
                    let phase =
                        ((time * scale) % period - (first * scale) % period).rem_euclid(period);
                    let offset = if mirrored {
                        phase.min(period - phase)
                    } else {
                        phase
                    };
                    time = (first + offset / scale).min(last);
                }
                _ => {
                    return Ok(
                        self.values[self.key_value_index(if before { 0 } else { times.len() - 1 })]
                    );
                }
            }
        }
        let right = times.partition_point(|&key| key <= time);
        let left = right.saturating_sub(1);
        let sample = self.key_value_index(left);
        let start_value = self.values[sample];
        let interpolation = self.channel.interpolation;
        if right == 0
            || right == times.len()
            || time == times[left]
            || interpolation == Interpolation::Step
        {
            return Ok(start_value);
        }

        let duration = times[right] - times[left];
        let t = (time - times[left]) / duration;
        let u = 1.0 - t;
        let start = f64::from(start_value);
        let value = match interpolation {
            Interpolation::Linear => start + (f64::from(self.values[right]) - start) * t,
            Interpolation::CubicSpline | Interpolation::Bezier => {
                let [outgoing, incoming, end] =
                    std::array::from_fn(|i| f64::from(self.values[sample + 1 + i]));
                if interpolation == Interpolation::CubicSpline {
                    let a = (1.0 + 2.0 * t) * u * u;
                    let d = (1.0 + 2.0 * u) * t * t;
                    (a * start + d * end) + (t * u * u * outgoing - t * t * u * incoming) * duration
                } else {
                    (u * u * u * start + t * t * t * end)
                        + (3.0 * u * u * t * outgoing + 3.0 * u * t * t * incoming)
                }
            }
            _ => {
                return Err(ExportError::invalid_data(
                    "unsupported sparse morph interpolation",
                ));
            }
        };
        finite_weight(value)
    }

    fn extend_linearly(&self, time: f64, before: bool) -> Result<f32, ExportError> {
        let times = &self.channel.timestamps;
        let last = times.len() - 1;
        let (edge, neighbor) = if before { (0, 1) } else { (last, last - 1) };
        let index = self.key_value_index(edge);
        let value = f64::from(self.values[index]);
        let interval = times[neighbor] - times[edge];
        let elapsed = time - times[edge];
        let control = || f64::from(self.values[if before { index + 1 } else { index - 1 }]);
        let (delta, factor) = match self.channel.interpolation {
            Interpolation::CubicSpline => (control(), elapsed),
            Interpolation::Bezier => (control() - value, 3.0 * (elapsed / interval)),
            _ => (
                f64::from(self.values[self.key_value_index(neighbor)]) - value,
                elapsed / interval,
            ),
        };
        finite_weight(if delta == 0.0 {
            value
        } else {
            value + delta * factor
        })
    }

    fn authored_key(&self, index: usize, time: f64) -> TimeKey {
        let first = index == 0;
        let last = index == self.channel.timestamps.len() - 1;
        let step = self.channel.interpolation == Interpolation::Step;
        let mode = self.channel.extrapolation;
        TimeKey {
            time,
            guard_before: (first
                && matches!(
                    mode,
                    AnimationExtrapolation::Repeat | AnimationExtrapolation::SourceDefault
                ))
                || (step && !first && self.values[index - 1] != self.values[index]),
            guard_after: last
                && (matches!(
                    mode,
                    AnimationExtrapolation::Repeat | AnimationExtrapolation::SourceDefault
                ) || (step && mode == AnimationExtrapolation::PingPong)),
        }
    }

    fn append_periodic_keys(
        &self,
        min: f64,
        max: f64,
        keys: &mut Vec<TimeKey>,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let times = &self.channel.timestamps;
        if !self.is_periodic() || times.len() < 2 {
            return Ok(());
        }
        let first = times[0];
        let last = times[times.len() - 1];
        let span = last - first;
        let start = ((min - first) / span).floor();
        let end = ((max - first) / span).floor();
        if end - start > MAX_KEYS as f64 {
            return Err(capacity_error());
        }
        let repeat = self.channel.extrapolation == AnimationExtrapolation::Repeat;
        let step = self.channel.interpolation == Interpolation::Step;
        for cycle in start as i64..=end as i64 {
            ctx.check_cancelled()?;
            if cycle == 0 {
                continue;
            }
            let mirrored = !repeat && cycle % 2 != 0;
            for (chunk_index, chunk) in times.chunks(CHECK_ROWS).enumerate() {
                ctx.check_cancelled()?;
                for (index, &time) in chunk.iter().enumerate() {
                    let offset = if mirrored { last - time } else { time - first };
                    let time = span.mul_add(cycle as f64, first + offset);
                    if !(min..=max).contains(&time) || (first..=last).contains(&time) {
                        continue;
                    }
                    if keys.len() == MAX_KEYS {
                        return Err(capacity_error());
                    }
                    keys.try_reserve(1).map_err(|_| capacity_error())?;
                    let seam = repeat && (offset == 0.0 || offset == span);
                    let index = chunk_index * CHECK_ROWS + index;
                    let step_edge =
                        step && index != 0 && self.values[index - 1] != self.values[index];
                    keys.push(TimeKey {
                        time,
                        guard_before: seam || (step_edge && !mirrored),
                        guard_after: seam || (step_edge && (mirrored || offset == span)),
                    });
                }
            }
        }
        Ok(())
    }
}

fn finite_weight(value: f64) -> Result<f32, ExportError> {
    let value = value as f32;
    if !value.is_finite() {
        return Err(ExportError::invalid_data(
            "non-finite resampled morph weight",
        ));
    }
    Ok(value)
}

fn same_times(
    tracks: &[Track<'_>],
    times: &[f64],
    ctx: &ExportContext<'_>,
) -> Result<bool, ExportError> {
    for track in &tracks[1..] {
        let keys = &track.channel.timestamps;
        if keys.len() != times.len() {
            return Ok(false);
        }
        for (keys, times) in keys.chunks(CHECK_ROWS).zip(times.chunks(CHECK_ROWS)) {
            ctx.check_cancelled()?;
            if keys != times {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[derive(Clone, Copy)]
struct TimeKey {
    time: f64,
    guard_before: bool,
    guard_after: bool,
}

fn union_times(
    tracks: &[Track<'_>],
    limit: usize,
    ctx: &ExportContext<'_>,
) -> Result<(Vec<TimeKey>, bool), ExportError> {
    let count = tracks.iter().try_fold(0_usize, |count, track| {
        count
            .checked_add(track.channel.timestamps.len())
            .filter(|&count| count <= MAX_KEYS)
            .ok_or_else(capacity_error)
    })?;
    let mut times = reserve(count)?;
    let (mut min, mut max) = (f64::INFINITY, 0.0_f64);
    for track in tracks {
        let keys = &track.channel.timestamps;
        min = min.min(keys[0]);
        max = max.max(keys[keys.len() - 1]);
        for (chunk_index, chunk) in keys.chunks(CHECK_ROWS).enumerate() {
            ctx.check_cancelled()?;
            times.extend(
                chunk.iter().enumerate().map(|(index, &time)| {
                    track.authored_key(chunk_index * CHECK_ROWS + index, time)
                }),
            );
        }
    }
    for track in tracks {
        track.append_periodic_keys(min, max, &mut times, ctx)?;
    }
    times.sort_unstable_by(|a, b| a.time.total_cmp(&b.time));
    let mut collided = false;
    times.dedup_by(|later, earlier| {
        if later.time as f32 != earlier.time as f32 {
            return false;
        }
        collided |= later.time != earlier.time;
        // Keep the last source time in the bucket so a step key is sampled on its new side.
        earlier.time = later.time;
        earlier.guard_before |= later.guard_before;
        earlier.guard_after |= later.guard_after;
        true
    });
    ctx.check_cancelled()?;
    if times.len() > limit {
        return Err(capacity_error());
    }
    Ok((times, collided))
}

#[derive(Clone, Copy)]
struct Interval {
    curved: bool,
    after_left: Option<f32>,
    before_right: Option<f32>,
}

fn resample_times(
    tracks: &[Track<'_>],
    times: &[TimeKey],
    limit: usize,
    interpolation: Interpolation,
    ctx: &ExportContext<'_>,
) -> Result<Vec<f64>, ExportError> {
    let mut spare = limit - times.len();
    if spare == 0 || times.len() < 2 {
        return Ok(times.iter().map(|key| key.time).collect());
    }
    let mut intervals = reserve(times.len() - 1)?;
    let mut curved_count = 0;
    for pair in times.windows(2) {
        ctx.check_cancelled()?;
        let (left, right) = (pair[0].time, pair[1].time);
        // Confine discontinuities to adjacent glTF timestamps when possible.
        let next = (left as f32).next_up();
        let after_left = (spare > 0 && pair[0].guard_after && next < right as f32).then_some(next);
        spare -= usize::from(after_left.is_some());
        let previous = (right as f32).next_down();
        let before_right = (spare > 0
            && interpolation == Interpolation::Linear
            && pair[1].guard_before
            && previous > after_left.unwrap_or(left as f32))
        .then_some(previous);
        spare -= usize::from(before_right.is_some());
        let curved = interpolation == Interpolation::Linear
            && tracks.iter().any(|track| {
                let keys = &track.channel.timestamps;
                track.is_curved()
                    && (track.is_periodic() || (keys[0] <= left && right <= keys[keys.len() - 1]))
            });
        curved_count += usize::from(curved);
        intervals.push(Interval {
            curved,
            after_left,
            before_right,
        });
    }
    let max_cuts = spare.checked_div(curved_count).unwrap_or(0);
    let steps = 1 << (1 + max_cuts).min(MAX_SUBDIVISIONS).ilog2();
    let count = limit - spare + curved_count * (steps - 1);
    let mut grid = reserve(count)?;
    grid.push(times[0].time);
    for (pair, interval) in times.windows(2).zip(intervals) {
        ctx.check_cancelled()?;
        let (left, right) = (pair[0].time, pair[1].time);
        grid.extend(interval.after_left.map(f64::from));
        if interval.curved {
            let end = interval.before_right.unwrap_or(right as f32);
            for cut in 1..steps {
                let fraction = cut as f64 / steps as f64;
                let time = (right - left).mul_add(fraction, left) as f32;
                // Keep generated cuts representable and skip cuts collapsed by f32 spacing.
                if time > *grid.last().expect("initialized grid") as f32 && time < end {
                    grid.push(f64::from(time));
                }
            }
        }
        grid.extend(interval.before_right.map(f64::from));
        grid.push(right);
    }
    Ok(grid)
}

fn reserve<T>(count: usize) -> Result<Vec<T>, ExportError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| capacity_error())?;
    Ok(values)
}

fn capacity_error() -> ExportError {
    ExportError::invalid_data("combined morph animation exceeds the output key capacity")
}
