use std::{
    collections::{HashMap, hash_map::Entry},
    hash::{Hash, Hasher},
};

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
        // Borrow the sorted input until all decisions are made. Only kept markers
        // advance the window, so chains of near-duplicates keep their first event.
        let mut latest = HashMap::new();
        latest.try_reserve(markers.len())?;
        let mut keep = Vec::new();
        keep.try_reserve_exact(markers.len())?;
        for (idx, marker) in markers.iter().enumerate() {
            checkpoint(Some(ctx), idx)?;
            // NaN metadata/duration values are non-reflexive under equality, so a marker
            // containing NaN can never duplicate another distinct marker; bypass the map
            // to avoid O(N^2) hash bucket collisions on identical NaN bit patterns.
            if marker.duration.is_some_and(f64::is_nan)
                || crate::passes::metadata_hash::metadata_map_has_nan(&marker.metadata)
            {
                keep.push(true);
                continue;
            }
            let duplicate = match latest.entry(MarkerKey(marker)) {
                Entry::Vacant(slot) => {
                    slot.insert(marker.time);
                    false
                }
                Entry::Occupied(mut slot) => {
                    let previous = *slot.get();
                    let within = if min_key_interval_sec > 0.0 {
                        marker.time - previous <= min_key_interval_sec
                    } else {
                        previous.to_bits() == marker.time.to_bits()
                    };
                    if !within {
                        slot.insert(marker.time);
                    }
                    within
                }
            };
            keep.push(!duplicate);
            repairs += usize::from(duplicate);
        }
        drop(latest);
        let mut keep = keep.into_iter();
        markers.retain(|_| keep.next().expect("one decision per marker"));
    }
    Ok(repairs)
}

struct MarkerKey<'a>(&'a AnimationMarker);

impl Hash for MarkerKey<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.name.hash(state);
        self.0.duration.map(f64::to_bits).hash(state);
        crate::passes::metadata_hash::hash_metadata_map(&self.0.metadata, state);
    }
}

impl PartialEq for MarkerKey<'_> {
    fn eq(&self, other: &Self) -> bool {
        // Preserve reflexivity for a key containing NaN without merging distinct NaNs.
        std::ptr::eq(self.0, other.0)
            || (self.0.name == other.0.name
                && self.0.duration.map(f64::to_bits) == other.0.duration.map(f64::to_bits)
                && self.0.metadata == other.0.metadata)
    }
}
impl Eq for MarkerKey<'_> {}
