use std::borrow::Cow;

use baozi::{
    Scene,
    scene::{
        AnimationChannel, AnimationExtrapolation, AnimationInterpolation as Interpolation,
        AnimationTarget, AnimationValues, EulerOrder,
    },
};
use bevy::{
    animation::{
        AnimationTargetId, VariableCurve, animated_field,
        animation_curves::{AnimatableCurve, WeightsCurve},
        gltf_curves::{
            CubicKeyframeCurve, CubicRotationCurve, SteppedKeyframeCurve, WideLinearKeyframeCurve,
            WideSteppedKeyframeCurve,
        },
    },
    asset::LoadContext,
    curve::{
        ConstantCurve, Curve, Interval, UnevenSampleAutoCurve,
        cores::{ChunkedUnevenCore, InterpolationDatum},
        iterable::IterableCurve,
    },
    prelude::{AnimationClip, AnimationGraph, Handle, Quat, Reflect, Transform, Vec3, Vec4},
};

use crate::{BaoziAnimationEntry, BaoziLoadError, labeled, report::ProjectionDiagnostics};

pub(crate) struct AnimationAssets {
    pub(crate) graph: Handle<AnimationGraph>,
    pub(crate) entries: Vec<BaoziAnimationEntry>,
}

pub(crate) fn project(
    source: &Scene,
    nodes: &[AnimationTargetId],
    instances: &[AnimationTargetId],
    context: &mut LoadContext<'_>,
    warnings: &mut ProjectionDiagnostics<'_>,
) -> Result<Option<AnimationAssets>, BaoziLoadError> {
    if source.animations.is_empty() {
        return Ok(None);
    }
    let mut clips = Vec::with_capacity(source.animations.len());
    for (index, clip) in source.animations.iter().enumerate() {
        let duration = clip.duration as f32;
        if !duration.is_finite() {
            return Err(BaoziLoadError::Projection(format!(
                "animation {index} duration exceeds f32"
            )));
        }
        let mut asset = AnimationClip::default();
        for (channel_index, channel) in clip.channels.iter().enumerate() {
            let mapped = map_channel(channel, nodes, instances).map_err(|reason| {
                BaoziLoadError::Projection(format!(
                    "animation {index}, channel {channel_index}: {reason}"
                ))
            })?;
            let Some((target, curve)) = mapped else {
                let message = format_args!(
                    "Baozi animation {index} cannot project channel {:?}",
                    channel.target
                );
                bevy::log::warn!("{message}");
                warnings.warning("bevy-animation-channel", message);
                continue;
            };
            if channel.extrapolation != AnimationExtrapolation::Clamp
                && (channel.timestamps[0] > 0.0
                    || channel.timestamps.last() != Some(&clip.duration))
            {
                let message = format_args!(
                    "Baozi animation {index}, channel {channel_index}: Bevy clamps outside the keyed range"
                );
                bevy::log::warn!("{message}");
                warnings.warning("bevy-animation-extrapolation", message);
            }
            asset.add_variable_curve_to_target(target, curve);
        }
        asset.set_duration(duration);
        clips.push(labeled(context, format!("Animation{index}"), asset));
    }
    let (graph, indices) = AnimationGraph::from_clips(clips.iter().cloned());
    let entries = source
        .animations
        .iter()
        .zip(clips)
        .zip(indices)
        .enumerate()
        .map(
            |(index, ((source, clip), node_index))| BaoziAnimationEntry {
                index,
                name: source.name.clone(),
                duration_seconds: source.duration as f32,
                clip,
                node_index,
            },
        )
        .collect();
    Ok(Some(AnimationAssets {
        graph: labeled(context, "AnimationGraph".into(), graph),
        entries,
    }))
}

fn map_channel(
    channel: &AnimationChannel,
    nodes: &[AnimationTargetId],
    instances: &[AnimationTargetId],
) -> Result<Option<(AnimationTargetId, VariableCurve)>, &'static str> {
    use AnimationTarget::{
        MeshInstanceMorphWeights, NodeEulerRotation, NodeRotation, NodeScale, NodeTranslation,
    };
    use AnimationValues::{MorphWeights, Quat as Rotations, Vec3 as Vectors};

    let curve = match (&channel.target, &channel.values) {
        (NodeTranslation(node), Vectors(values)) => {
            let curve = VectorCurve::new(channel, values)?;
            (
                nodes[node.index()],
                VariableCurve::new(AnimatableCurve::new(
                    animated_field!(Transform::translation),
                    curve,
                )),
            )
        }
        (NodeScale(node), Vectors(values)) => {
            let curve = VectorCurve::new(channel, values)?;
            (
                nodes[node.index()],
                VariableCurve::new(AnimatableCurve::new(
                    animated_field!(Transform::scale),
                    curve,
                )),
            )
        }
        (NodeEulerRotation { node, order }, Vectors(values)) => {
            let curve = EulerCurve {
                angles: VectorCurve::new(channel, values)?,
                order: *order,
            };
            (
                nodes[node.index()],
                VariableCurve::new(AnimatableCurve::new(
                    animated_field!(Transform::rotation),
                    curve,
                )),
            )
        }
        (NodeRotation(node), Rotations(values)) => {
            (nodes[node.index()], rotation(channel, values)?)
        }
        (
            MeshInstanceMorphWeights(instance),
            MorphWeights {
                target_count,
                values,
            },
        ) => (
            instances[instance.index()],
            weights(channel, *target_count, values)?,
        ),
        _ => return Ok(None),
    };
    Ok(Some(curve))
}

#[derive(Clone, Debug, Reflect)]
enum VectorCurve {
    Constant(ConstantCurve<Vec3>),
    Step(SteppedKeyframeCurve<Vec3>),
    Linear(UnevenSampleAutoCurve<Vec3>),
    Cubic(CubicKeyframeCurve<Vec3>),
}

impl VectorCurve {
    fn new(channel: &AnimationChannel, values: &[[f32; 3]]) -> Result<Self, &'static str> {
        let timing = Timing::new(channel)?;
        let cooked = timing.values(values.as_flattened(), 3)?;
        let vectors = cooked
            .as_chunks::<3>()
            .0
            .iter()
            .copied()
            .map(Vec3::from_array);
        Ok(if timing.single() {
            Self::Constant(ConstantCurve::new(
                Interval::EVERYWHERE,
                vectors.clone().nth(timing.sample()).unwrap(),
            ))
        } else {
            match timing.kind {
                Interpolation::Step => Self::Step(keyframes(SteppedKeyframeCurve::new(
                    timing.times.into_iter().zip(vectors),
                ))?),
                Interpolation::Linear => Self::Linear(keyframes(UnevenSampleAutoCurve::new(
                    timing.times.into_iter().zip(vectors),
                ))?),
                Interpolation::CubicSpline | Interpolation::Bezier => {
                    Self::Cubic(keyframes(CubicKeyframeCurve::new(timing.times, vectors))?)
                }
                _ => return Err("unsupported vector interpolation"),
            }
        })
    }
}

impl Curve<Vec3> for VectorCurve {
    fn domain(&self) -> Interval {
        match self {
            Self::Constant(curve) => curve.domain(),
            Self::Step(curve) => curve.domain(),
            Self::Linear(curve) => curve.domain(),
            Self::Cubic(curve) => curve.domain(),
        }
    }

    fn sample_unchecked(&self, time: f32) -> Vec3 {
        match self {
            Self::Constant(curve) => curve.sample_unchecked(time),
            Self::Step(curve) => curve.sample_unchecked(time),
            Self::Linear(curve) => curve.sample_unchecked(time),
            Self::Cubic(curve) => curve.sample_unchecked(time),
        }
    }
}

#[derive(Clone, Debug, Reflect)]
#[reflect(from_reflect = false)]
struct EulerCurve {
    angles: VectorCurve,
    #[reflect(ignore)]
    order: EulerOrder,
}

impl Curve<Quat> for EulerCurve {
    fn domain(&self) -> Interval {
        self.angles.domain()
    }

    fn sample_unchecked(&self, time: f32) -> Quat {
        Quat::from_array(
            self.order
                .to_quat(self.angles.sample_unchecked(time).to_array())
                .to_array(),
        )
    }
}

fn rotation(
    channel: &AnimationChannel,
    values: &[[f32; 4]],
) -> Result<VariableCurve, &'static str> {
    let timing = Timing::new(channel)?;
    let property = animated_field!(Transform::rotation);
    let normalize = |value| {
        Quat::from_array(
            baozi::Quat::from_array(value)
                .normalize_or_identity()
                .to_array(),
        )
    };
    if timing.single() {
        return Ok(VariableCurve::new(AnimatableCurve::new(
            property,
            ConstantCurve::new(Interval::EVERYWHERE, normalize(values[timing.sample()])),
        )));
    }
    let cooked = timing.values(values.as_flattened(), 4)?;
    Ok(match timing.kind {
        Interpolation::Step => VariableCurve::new(AnimatableCurve::new(
            property,
            keyframes(SteppedKeyframeCurve::new(
                timing
                    .times
                    .into_iter()
                    .zip(values.iter().copied().map(normalize)),
            ))?,
        )),
        Interpolation::Linear | Interpolation::Slerp => VariableCurve::new(AnimatableCurve::new(
            property,
            keyframes(UnevenSampleAutoCurve::new(
                timing
                    .times
                    .into_iter()
                    .zip(values.iter().copied().map(normalize)),
            ))?,
        )),
        Interpolation::CubicSpline | Interpolation::Bezier => {
            VariableCurve::new(AnimatableCurve::new(
                property,
                keyframes(CubicRotationCurve::new(
                    timing.times,
                    cooked
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .copied()
                        .map(Vec4::from_array),
                ))?,
            ))
        }
        _ => return Err("unsupported rotation interpolation"),
    })
}

fn weights(
    channel: &AnimationChannel,
    count: usize,
    values: &[f32],
) -> Result<VariableCurve, &'static str> {
    let timing = Timing::new(channel)?;
    if timing.single() {
        let start = timing.sample() * count;
        return Ok(VariableCurve::new(WeightsCurve(ConstantCurve::new(
            Interval::EVERYWHERE,
            values[start..start + count].to_vec(),
        ))));
    }
    let cooked = timing.values(values, count)?;
    Ok(match timing.kind {
        Interpolation::Step => VariableCurve::new(WeightsCurve(keyframes(
            WideSteppedKeyframeCurve::new(timing.times, cooked.iter().copied()),
        )?)),
        Interpolation::Linear => VariableCurve::new(WeightsCurve(keyframes(
            WideLinearKeyframeCurve::new(timing.times, cooked.iter().copied()),
        )?)),
        Interpolation::CubicSpline | Interpolation::Bezier => {
            VariableCurve::new(WeightsCurve(CubicWeightCurve(keyframes(
                ChunkedUnevenCore::new(timing.times, cooked.into_owned(), count * 3),
            )?)))
        }
        _ => return Err("unsupported weight interpolation"),
    })
}

#[derive(Clone, Debug, Reflect)]
struct CubicWeightCurve(ChunkedUnevenCore<f32>);

impl IterableCurve<f32> for CubicWeightCurve {
    fn domain(&self) -> Interval {
        self.0.domain()
    }

    fn sample_iter_unchecked(&self, time: f32) -> impl Iterator<Item = f32> {
        let width = self.0.width() / 3;
        let (left, segment) = match self.0.sample_interp_timed(time) {
            InterpolationDatum::Exact((_, key))
            | InterpolationDatum::LeftTail((_, key))
            | InterpolationDatum::RightTail((_, key)) => (key, None),
            InterpolationDatum::Between((start, left), (end, right), fraction) => {
                let duration = end - start;
                let square = fraction * fraction;
                let cube = square * fraction;
                let coefficients = [
                    2.0 * cube - 3.0 * square + 1.0,
                    (cube - 2.0 * square + fraction) * duration,
                    (cube - square) * duration,
                    -2.0 * cube + 3.0 * square,
                ];
                (left, Some((right, coefficients)))
            }
        };
        (0..width).map(move |lane| {
            let value = left[lane + width];
            match segment {
                Some((right, [value_start, tangent_out, tangent_in, value_end])) => {
                    value_start * value
                        + tangent_out * left[lane + 2 * width]
                        + tangent_in * right[lane]
                        + value_end * right[lane + width]
                }
                None => value,
            }
        })
    }
}

struct Timing<'a> {
    original: &'a [f64],
    times: Vec<f32>,
    kind: Interpolation,
}

impl<'a> Timing<'a> {
    fn new(channel: &'a AnimationChannel) -> Result<Self, &'static str> {
        let times: Vec<_> = channel.timestamps.iter().map(|&time| time as f32).collect();
        if times.is_empty()
            || times.iter().any(|time| !time.is_finite())
            || times.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err("key times are not distinct finite f32 values");
        }
        Ok(Self {
            original: &channel.timestamps,
            times,
            kind: channel.interpolation,
        })
    }

    fn single(&self) -> bool {
        self.times.len() == 1
    }

    fn sample(&self) -> usize {
        usize::from(matches!(
            self.kind,
            Interpolation::CubicSpline | Interpolation::Bezier
        ))
    }

    fn values<'v>(&self, values: &'v [f32], width: usize) -> Result<Cow<'v, [f32]>, &'static str> {
        if self.kind != Interpolation::Bezier || self.single() {
            return Ok(Cow::Borrowed(values));
        }
        let mut derivatives = Vec::with_capacity(values.len());
        for (index, entry) in values.chunks_exact(3 * width).enumerate() {
            let (incoming, pair) = entry.split_at(width);
            let (key, outgoing) = pair.split_at(width);
            let previous = index
                .checked_sub(1)
                .map(|previous| self.original[index] - self.original[previous]);
            let next = self
                .original
                .get(index + 1)
                .map(|&next| next - self.original[index]);
            derivatives.extend(key.iter().zip(incoming).map(|(&key, &control)| {
                previous.map_or(0.0, |dt| {
                    (3.0 * (f64::from(key) - f64::from(control)) / dt) as f32
                })
            }));
            derivatives.extend_from_slice(key);
            derivatives.extend(key.iter().zip(outgoing).map(|(&key, &control)| {
                next.map_or(0.0, |dt| {
                    (3.0 * (f64::from(control) - f64::from(key)) / dt) as f32
                })
            }));
        }
        if derivatives.iter().any(|value| !value.is_finite()) {
            return Err("Bézier tangent exceeds f32");
        }
        Ok(Cow::Owned(derivatives))
    }
}

fn keyframes<T, E>(value: Result<T, E>) -> Result<T, &'static str> {
    value.map_err(|_| "Bevy rejected the keyframe data")
}
