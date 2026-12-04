use std::collections::BTreeMap;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
};

use super::SceneLowerer;
use crate::error::{ModelError, ModelErrorKind};
use crate::recipe::{AnimationTrackDef, TrackInterpolation, TrackValues};

impl SceneLowerer<'_> {
    pub(crate) fn animations(&mut self, tracks: &[AnimationTrackDef]) -> Result<(), ModelError> {
        let mut clips = Vec::<AnimationClip>::new();
        let mut indices = BTreeMap::new();
        for track in tracks {
            self.control.check()?;
            let node = self.named.get(&track.target).copied().ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::UnknownReference,
                    format!("unknown animation placement {:?}", track.target),
                )
            })?;
            self.ledger
                .charge_buffer(track.timestamps.len(), size_of::<(f64, [f32; 4])>())?;
            let (target, values) = match &track.values {
                TrackValues::Translation(values) => (
                    AnimationTarget::NodeTranslation(node),
                    AnimationValues::Vec3(values.clone()),
                ),
                TrackValues::Rotation(values) => (
                    AnimationTarget::NodeRotation(node),
                    AnimationValues::Quat(values.clone()),
                ),
                TrackValues::Scale(values) => (
                    AnimationTarget::NodeScale(node),
                    AnimationValues::Vec3(values.clone()),
                ),
            };
            let interpolation = match track.interpolation {
                TrackInterpolation::Linear => AnimationInterpolation::Linear,
                TrackInterpolation::Step => AnimationInterpolation::Step,
                TrackInterpolation::Slerp => AnimationInterpolation::Slerp,
            };
            let index = *indices.entry(track.clip.as_deref()).or_insert_with(|| {
                let mut clip = AnimationClip::new(0.0, Vec::new());
                clip.name.clone_from(&track.clip);
                clips.push(clip);
                clips.len() - 1
            });
            let clip = &mut clips[index];
            clip.duration = clip
                .duration
                .max(track.timestamps.last().copied().unwrap_or_default());
            clip.channels.push(AnimationChannel::new(
                target,
                interpolation,
                track.timestamps.clone(),
                values,
            ));
        }
        self.scene.animations.extend(clips);
        Ok(())
    }
}
