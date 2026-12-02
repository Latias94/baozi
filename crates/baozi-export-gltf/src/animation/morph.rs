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
    ) -> Result<AnimationChannel, ExportError> {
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
                "glTF clamps animation outside the authored key interval",
            )?;
        }

        let cubic = interpolation == Interpolation::CubicSpline;
        let stride = target_count
            .checked_mul(if cubic { 3 } else { 1 })
            .ok_or_else(capacity_error)?;
        let key_limit = MAX_KEYS / stride;
        let mut times = if cubic {
            // Exact cubic synthesis already established a shared timeline.
            union_times(&tracks[..1], key_limit, ctx)?
        } else {
            union_times(&tracks, key_limit, ctx)?
        };
        if !exact && interpolation == Interpolation::Linear {
            times = resample_times(&tracks, times, key_limit, ctx)?;
        }
        let count = times.len().checked_mul(stride).ok_or_else(capacity_error)?;
        let mut values = reserve(count)?;
        for (key, &time) in times.iter().enumerate() {
            ctx.check_cancelled()?;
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
                    if cubic {
                        for row in 0..3 {
                            values[offset + row * target_count] = track.values[3 * key + row];
                        }
                    } else {
                        values[offset] = track.sample(time)?;
                    }
                }
            }
        }
        Ok(AnimationChannel::new(
            AnimationTarget::MeshInstanceMorphWeights(id),
            interpolation,
            times,
            AnimationValues::MorphWeights {
                target_count,
                values,
            },
        ))
    }
}

struct Track<'a> {
    lane: usize,
    channel: &'a AnimationChannel,
    values: &'a [f32],
}

impl Track<'_> {
    fn is_curved(&self) -> bool {
        matches!(
            self.channel.interpolation,
            Interpolation::CubicSpline | Interpolation::Bezier
        )
    }

    fn sample(&self, time: f64) -> Result<f32, ExportError> {
        let times = &self.channel.timestamps;
        let right = times.partition_point(|&key| key <= time);
        let left = right.saturating_sub(1);
        let sample = if self.is_curved() { left * 3 + 1 } else { left };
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
        } as f32;
        if !value.is_finite() {
            return Err(ExportError::invalid_data(
                "non-finite resampled morph weight",
            ));
        }
        Ok(value)
    }

    fn has_step_edge(&self, time: f64) -> bool {
        self.channel.interpolation == Interpolation::Step
            && self
                .channel
                .timestamps
                .binary_search_by(|key| key.total_cmp(&time))
                .is_ok_and(|key| key != 0 && self.values[key - 1] != self.values[key])
    }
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

fn union_times(
    tracks: &[Track<'_>],
    limit: usize,
    ctx: &ExportContext<'_>,
) -> Result<Vec<f64>, ExportError> {
    // The sum cannot exceed width * union length because each lane has unique key times.
    let count = tracks.iter().try_fold(0_usize, |count, track| {
        if track.channel.timestamps.len() > limit {
            return Err(capacity_error());
        }
        count
            .checked_add(track.channel.timestamps.len())
            .filter(|&count| count <= MAX_KEYS)
            .ok_or_else(capacity_error)
    })?;
    let mut times = reserve(count)?;
    for track in tracks {
        for chunk in track.channel.timestamps.chunks(CHECK_ROWS) {
            ctx.check_cancelled()?;
            times.extend_from_slice(chunk);
        }
    }
    if tracks.len() > 1 {
        times.sort_unstable_by(f64::total_cmp);
        times.dedup();
    }
    ctx.check_cancelled()?;
    if times.len() > limit {
        return Err(capacity_error());
    }
    Ok(times)
}

#[derive(Clone, Copy)]
struct Interval {
    curved: bool,
    step_guard: Option<f64>,
}

fn resample_times(
    tracks: &[Track<'_>],
    times: Vec<f64>,
    limit: usize,
    ctx: &ExportContext<'_>,
) -> Result<Vec<f64>, ExportError> {
    let mut spare = limit - times.len();
    if spare == 0 || times.len() < 2 {
        return Ok(times);
    }
    let mut intervals = reserve(times.len() - 1)?;
    let mut curved_count = 0;
    for pair in times.windows(2) {
        ctx.check_cancelled()?;
        let (left, right) = (pair[0], pair[1]);
        // Confine a mixed step/linear transition to adjacent glTF timestamps when possible.
        let guard = (right as f32).next_down();
        let step_guard = (spare > 0
            && guard > left as f32
            && tracks.iter().any(|track| track.has_step_edge(right)))
        .then_some(f64::from(guard));
        spare -= usize::from(step_guard.is_some());
        let curved = tracks.iter().any(|track| {
            let keys = &track.channel.timestamps;
            track.is_curved() && keys[0] <= left && right <= keys[keys.len() - 1]
        });
        curved_count += usize::from(curved);
        intervals.push(Interval { curved, step_guard });
    }
    let max_cuts = spare.checked_div(curved_count).unwrap_or(0);
    let steps = 1 << (1 + max_cuts).min(MAX_SUBDIVISIONS).ilog2();
    let count = limit - spare + curved_count * (steps - 1);
    if count == times.len() {
        return Ok(times);
    }
    let mut grid = reserve(count)?;
    grid.push(times[0]);
    for (pair, interval) in times.windows(2).zip(intervals) {
        ctx.check_cancelled()?;
        let (left, right) = (pair[0], pair[1]);
        if interval.curved {
            let end = interval.step_guard.unwrap_or(right);
            for cut in 1..steps {
                let fraction = cut as f64 / steps as f64;
                let time = (right - left).mul_add(fraction, left) as f32;
                // Keep generated cuts representable and skip cuts collapsed by f32 spacing.
                if time > *grid.last().expect("initialized grid") as f32 && time < end as f32 {
                    grid.push(f64::from(time));
                }
            }
        }
        grid.extend(interval.step_guard);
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
