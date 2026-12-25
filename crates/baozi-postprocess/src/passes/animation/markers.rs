use std::collections::HashMap;

use baozi_core::AnimationMarker;

use super::{canonical_zero, clamp_marker_duration};
use crate::{PassContext, PostProcessError, passes::topology::checkpoint};

pub(super) fn sanitize_markers(
    markers: &mut Vec<AnimationMarker>,
    clip_duration: f64,
    sort_and_dedup: bool,
    min_key_interval_sec: f64,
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
        // Group kept indices by (name, duration_bits) so dense simultaneous markers with
        // distinct names deduplicate in O(N) instead of scanning all intervening names.
        let mut unique: Vec<AnimationMarker> = Vec::new();
        unique.try_reserve(markers.len())?;
        let mut buckets: HashMap<(String, Option<u64>), Vec<usize>> = HashMap::new();
        for (idx, marker) in markers.drain(..).enumerate() {
            checkpoint(Some(ctx), idx)?;
            let key = (marker.name.clone(), marker.duration.map(f64::to_bits));
            let mut is_dup = false;
            if let Some(indices) = buckets.get(&key) {
                for (scan, &prev_idx) in indices.iter().rev().enumerate() {
                    checkpoint(Some(ctx), scan)?;
                    let existing = &unique[prev_idx];
                    let within = if min_key_interval_sec > 0.0 {
                        marker.time - existing.time <= min_key_interval_sec
                    } else {
                        existing.time.to_bits() == marker.time.to_bits()
                    };
                    if !within {
                        break;
                    }
                    if existing.metadata == marker.metadata {
                        is_dup = true;
                        break;
                    }
                }
            }
            if is_dup {
                repairs += 1;
            } else {
                let out_idx = unique.len();
                unique.push(marker);
                let bucket = buckets.entry(key).or_default();
                // Prune indices older than the active dedup window to bound bucket scan work.
                if min_key_interval_sec == 0.0
                    && bucket.last().is_some_and(|&i| {
                        unique[i].time.to_bits() != unique[out_idx].time.to_bits()
                    })
                {
                    bucket.clear();
                }
                bucket.push(out_idx);
            }
        }
        *markers = unique;
    }
    Ok(repairs)
}
