use std::collections::{BTreeMap, BTreeSet, HashSet};

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    NodeId, Quat,
};

use super::SceneLowerer;
use crate::budget::overflow;
use crate::error::{DiagnosticSeverity, ModelDiagnostic, ModelError, ModelErrorKind};
use crate::recipe::{AnimationTrackDef, MotionDef, TrackInterpolation, TrackValues};

mod angles;
mod motion;

impl SceneLowerer<'_> {
    pub(crate) fn animations(
        &mut self,
        tracks: &[AnimationTrackDef],
        motions: &[MotionDef],
        diagnostics: &mut Vec<ModelDiagnostic>,
    ) -> Result<(), ModelError> {
        let mut clips = Clips::default();
        for track in tracks {
            self.control.check()?;
            let channel = self
                .track_channel(track)
                .map_err(|err| err.at_node(&track.target))?;
            clips.push(track.clip.as_deref(), &track.target, channel)?;
            if let TrackValues::Rotation(values) = &track.values
                && let [first, last] = values.as_slice()
                && track.timestamps.len() == 2
                && possible_collapse(*first, *last)
            {
                diagnostics.push(ModelDiagnostic {
                    code: "animation.possible_quat_collapse".into(),
                    severity: DiagnosticSeverity::Info,
                    message: "Two quaternion keys describe nearly the same orientation. An axis-angle track or spin motion can preserve a full turn.".into(),
                    node: Some(track.target.clone()),
                });
            }
        }
        for motion in motions {
            self.control.check()?;
            let (clip, name) = match motion {
                MotionDef::Spin { clip, target, .. }
                | MotionDef::Oscillate { clip, target, .. }
                | MotionDef::Orbit { clip, target, .. } => (clip.as_deref(), target),
            };
            let node = self.animation_target(name)?;
            let (channel, extra) = self
                .motion_channels(node, motion)
                .map_err(|err| err.at_node(name))?;
            clips.push(clip, name, channel)?;
            if let Some(channel) = extra {
                clips.push(clip, name, channel)?;
            }
        }
        self.scene.animations.extend(clips.clips);
        self.disambiguate_external_clip_names()?;
        Ok(())
    }

    fn disambiguate_external_clip_names(&mut self) -> Result<(), ModelError> {
        if self.rig_targets.external.is_empty() || self.scene.animations.len() <= 1 {
            return Ok(());
        }
        let mut counts = BTreeMap::<String, usize>::new();
        let mut used = BTreeSet::<String>::new();
        for clip in &self.scene.animations {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            if let Some(name) = clip.name.as_deref().filter(|name| !name.is_empty()) {
                *counts.entry(name.to_owned()).or_default() += 1;
                used.insert(name.to_owned());
            }
        }
        if !counts.values().any(|&count| count > 1) {
            return Ok(());
        }
        let mut renames = Vec::new();
        for (placement, asset) in &self.rig_targets.external {
            for &clip_id in &asset.map.animations {
                self.control.check()?;
                self.ledger.charge_work(1)?;
                let Some(name) = self.scene.animations[clip_id.index()]
                    .name
                    .as_deref()
                    .filter(|name| !name.is_empty())
                else {
                    continue;
                };
                if counts.get(name).copied().unwrap_or(0) <= 1 {
                    continue;
                }
                let base = format!("{placement}/{name}");
                let mut candidate = base.clone();
                let mut suffix = 2usize;
                while !used.insert(candidate.clone()) {
                    self.control.check()?;
                    candidate = format!("{base}#{suffix}");
                    suffix += 1;
                }
                self.ledger.charge_memory(candidate.len())?;
                renames.push((clip_id, candidate));
            }
        }
        for (clip_id, name) in renames {
            self.scene.animations[clip_id.index()].name = Some(name);
        }
        Ok(())
    }

    fn track_channel(&mut self, track: &AnimationTrackDef) -> Result<AnimationChannel, ModelError> {
        let interpolation = match track.interpolation {
            TrackInterpolation::Linear => AnimationInterpolation::Linear,
            TrackInterpolation::Step => AnimationInterpolation::Step,
            TrackInterpolation::Slerp => AnimationInterpolation::Slerp,
        };
        if let TrackValues::MorphWeight { channel, values } = &track.values {
            self.ledger.charge_work(values.len())?;
            track.validate_morph()?;
            let (instance, target_index) = self.resolve_morph_track(&track.target, channel)?;
            self.ledger
                .charge_buffer(values.len(), size_of::<f64>() + size_of::<f32>())?;
            return Ok(AnimationChannel::new(
                AnimationTarget::SparseMorphWeight {
                    instance,
                    target_index,
                },
                interpolation,
                track.timestamps.clone(),
                AnimationValues::Scalar(values.clone()),
            ));
        }
        let node = self.animation_target(&track.target)?;
        let (target, values) = match &track.values {
            TrackValues::AxisAngleDeg { axis, angles_deg } => {
                return self.axis_angle_track(node, track, *axis, angles_deg);
            }
            TrackValues::EulerDeg { order, values } => {
                return self.euler_track(node, track, *order, values);
            }
            values => {
                self.ledger
                    .charge_buffer(track.timestamps.len(), size_of::<(f64, [f32; 4])>())?;
                match values {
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
                    _ => unreachable!("angle and morph tracks use separate sample handling"),
                }
            }
        };
        Ok(AnimationChannel::new(
            target,
            interpolation,
            track.timestamps.clone(),
            values,
        ))
    }

    fn keyframes<T>(&mut self, count: usize) -> Result<Keyframes<T>, ModelError> {
        self.ledger.charge_procedural_keyframes(count)?;
        self.ledger.charge_work(count)?;
        self.ledger
            .charge_buffer(count, size_of::<f64>() + size_of::<T>())?;
        let mut times = Vec::new();
        let mut values = Vec::new();
        times.try_reserve_exact(count).map_err(|_| overflow())?;
        values.try_reserve_exact(count).map_err(|_| overflow())?;
        Ok(Keyframes { times, values })
    }
}

#[derive(Default)]
struct Clips<'a> {
    clips: Vec<AnimationClip>,
    indices: BTreeMap<Option<&'a str>, usize>,
    targets: HashSet<(usize, AnimationTarget)>,
}

impl<'a> Clips<'a> {
    fn push(
        &mut self,
        name: Option<&'a str>,
        target_name: &str,
        channel: AnimationChannel,
    ) -> Result<(), ModelError> {
        let index = *self.indices.entry(name).or_insert_with(|| {
            let mut clip = AnimationClip::new(0.0, Vec::new());
            clip.name = name.map(str::to_owned);
            self.clips.push(clip);
            self.clips.len() - 1
        });
        if !self.targets.insert((index, channel.target.clone())) {
            return Err(invalid_animation(format!(
                "conflicting animation channels for {:?} in clip {name:?}",
                channel.target,
            ))
            .at_node(target_name));
        }
        let clip = &mut self.clips[index];
        clip.duration = clip
            .duration
            .max(channel.timestamps.last().copied().unwrap_or_default());
        clip.channels.push(channel);
        Ok(())
    }
}

struct Keyframes<T> {
    times: Vec<f64>,
    values: Vec<T>,
}

impl<T> Keyframes<T> {
    fn push(&mut self, authored_time: f64, value: T) -> Result<(), ModelError> {
        let time = delivered_time(authored_time, self.times.last().copied())?;
        self.times.push(time);
        self.values.push(value);
        Ok(())
    }
}

fn delivered_time(authored_time: f64, previous: Option<f64>) -> Result<f64, ModelError> {
    let time = f64::from(authored_time as f32);
    if !time.is_finite() || previous.is_some_and(|previous| time <= previous) {
        return Err(invalid_animation(format!(
            "procedural key time {authored_time} must be finite and strictly increasing after f32 quantization",
        )));
    }
    Ok(time)
}

impl Keyframes<[f32; 4]> {
    fn push_rotation(&mut self, time: f64, rotation: Quat) -> Result<(), ModelError> {
        let mut rotation = rotation
            .normalize()
            .ok_or_else(|| invalid_animation("invalid procedural quaternion"))?;
        if let Some(&previous) = self.values.last()
            && quaternion_dot(previous, rotation.to_array()) < 0.0
        {
            rotation = -rotation;
        }
        self.push(time, rotation.to_array())
    }

    fn rotation_channel(
        self,
        node: NodeId,
        interpolation: AnimationInterpolation,
    ) -> AnimationChannel {
        AnimationChannel::new(
            AnimationTarget::NodeRotation(node),
            interpolation,
            self.times,
            AnimationValues::Quat(self.values),
        )
    }
}

impl Keyframes<[f32; 3]> {
    fn vector_channel(self, target: AnimationTarget) -> AnimationChannel {
        AnimationChannel::new(
            target,
            AnimationInterpolation::Linear,
            self.times,
            AnimationValues::Vec3(self.values),
        )
    }
}

/// Checks interval counts and leaves room for the final key.
fn checked_steps(steps: f64) -> Result<usize, ModelError> {
    let steps = steps.ceil();
    if !steps.is_finite() || steps >= usize::MAX as f64 {
        return Err(overflow());
    }
    Ok(steps.max(1.0) as usize)
}

fn possible_collapse(first: [f32; 4], last: [f32; 4]) -> bool {
    let norm_product = (quaternion_dot(first, first) * quaternion_dot(last, last)).sqrt();
    norm_product > 0.0 && quaternion_dot(first, last).abs() > 0.999_999 * norm_product
}

fn quaternion_dot(first: [f32; 4], last: [f32; 4]) -> f64 {
    first
        .into_iter()
        .zip(last)
        .map(|(lhs, rhs)| f64::from(lhs) * f64::from(rhs))
        .sum()
}

fn invalid_animation(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
