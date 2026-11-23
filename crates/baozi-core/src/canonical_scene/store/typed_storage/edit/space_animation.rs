//! Source-bound spatial conversion of retained animation curves.
//!
//! The accepted source supplies capacity and initialized byte counts. Numeric preflight
//! visits each unique curve under control. One conversion per TRS tuple supplies
//! the scalar actions in that tuple. The host admits all tables and pools before writing.
//! The complete Scene plan keeps this source binding through checked materialization and
//! publication. Unchanged scalar bits share the original owner.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::SceneAnimationSamplePart;
use crate::animation::{AnimationCurveKind, AnimationInterpolation};
use crate::math::Quat;
use crate::space_conversion::{NumericConversionError, SpaceConversion};

use super::super::animation::{AnimationStorage, StoredAnimationCurve};
use super::super::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, append, append_bytes, push,
};

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum AnimationSpacePlanError<E> {
    Control(E),
    Numeric {
        /// Flat ordinal of the curve's first channel binding.
        channel: usize,
        part: SceneAnimationSamplePart,
        /// Zero-based key ordinal within the curve and stream.
        key: usize,
        source: NumericConversionError,
    },
    Plan(StorePlanError),
    Invariant,
}

/// Fixed-size recipe borrowing the exact immutable source checked by preflight.
#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct AnimationSpacePlan<'a> {
    source: &'a AnimationStorage,
    conversion: SpaceConversion,
    changes_storage: bool,
}

impl<'a> AnimationSpacePlan<'a> {
    /// Successful preflight costs one action per curve plus one per value/in/out scalar.
    pub(in crate::canonical_scene::store) fn try_new<C: TypedStorageBuildControl>(
        source: &'a AnimationStorage,
        conversion: SpaceConversion,
        control: &mut C,
    ) -> Result<Self, AnimationSpacePlanError<C::Error>> {
        source.capacities().map_err(AnimationSpacePlanError::Plan)?;
        let mut changes_storage = false;
        for &curve in &source.curves {
            let streams = control
                .run_unit(|| curve_streams(source, curve))
                .map_err(AnimationSpacePlanError::Control)?
                .ok_or(AnimationSpacePlanError::Invariant)?;
            for (part, values) in streams.parts() {
                let mut converted = [0.0; 4];
                for scalar in 0..values.len() {
                    let changed = control
                        .run_unit(|| {
                            convert_scalar(
                                conversion,
                                curve.kind,
                                part,
                                values,
                                scalar,
                                &mut converted,
                            )
                            .map(|value| value.to_bits() != values[scalar].to_bits())
                        })
                        .map_err(AnimationSpacePlanError::Control)?
                        .map_err(|source| AnimationSpacePlanError::Numeric {
                            channel: curve.first_channel as usize,
                            part,
                            key: scalar / streams.width,
                            source,
                        })?;
                    changes_storage |= changed;
                }
            }
        }
        Ok(Self {
            source,
            conversion,
            changes_storage,
        })
    }

    pub(in crate::canonical_scene::store) fn capacities(
        self,
    ) -> Result<[CapacityPlan; 9], StorePlanError> {
        self.source.capacities()
    }

    pub(in crate::canonical_scene::store) fn name_bytes(self) -> usize {
        self.source.names.len()
    }

    /// Actual scalar-bit changes, including signed zeros.
    pub(in crate::canonical_scene::store) const fn changes_storage(self) -> bool {
        self.changes_storage
    }

    pub(in crate::canonical_scene::store) fn materialize<C: TypedStorageBuildControl>(
        self,
        control: &mut C,
    ) -> BuildResult<(AnimationStorage, u64), C::Error> {
        let capacities = self
            .capacities()
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let [
            clips,
            channels,
            curves,
            time_tracks,
            times,
            values,
            input,
            output,
            names,
        ] = capacities;
        let mut actual = AnimationStorage::allocate(capacities)?;
        append(&mut actual.clips, clips, &self.source.clips, control)?;
        append(
            &mut actual.channels,
            channels,
            &self.source.channels,
            control,
        )?;
        append(
            &mut actual.time_tracks,
            time_tracks,
            &self.source.time_tracks,
            control,
        )?;
        append(&mut actual.times, times, &self.source.times, control)?;
        for &curve in &self.source.curves {
            let streams =
                curve_streams(self.source, curve).ok_or(TypedStorageBuildError::Invariant)?;
            push(&mut actual.curves, curves, curve, control)?;
            // Construction packed each pool in curve order. Keep the original ranges.
            for ((part, source), (target, capacity)) in streams.parts().into_iter().zip([
                (&mut actual.values, values),
                (&mut actual.in_tangents, input),
                (&mut actual.out_tangents, output),
            ]) {
                let mut converted = [0.0; 4];
                for scalar in 0..source.len() {
                    if target.len() >= capacity.desired_capacity() {
                        return Err(TypedStorageBuildError::Invariant);
                    }
                    control
                        .run_unit(|| -> BuildResult<(), C::Error> {
                            let value = convert_scalar(
                                self.conversion,
                                curve.kind,
                                part,
                                source,
                                scalar,
                                &mut converted,
                            )
                            .map_err(|_| TypedStorageBuildError::Invariant)?;
                            target.push(value);
                            Ok(())
                        })
                        .map_err(TypedStorageBuildError::Control)??;
                }
            }
        }
        append_bytes(&mut actual.names, names, &self.source.names, control)?;
        let bytes = actual.backing_bytes(capacities)?;
        Ok((actual, bytes))
    }
}

struct CurveStreams<'a> {
    width: usize,
    values: &'a [f32],
    input: &'a [f32],
    output: &'a [f32],
}

impl<'a> CurveStreams<'a> {
    fn parts(&self) -> [(SceneAnimationSamplePart, &'a [f32]); 3] {
        [
            (SceneAnimationSamplePart::Values, self.values),
            (SceneAnimationSamplePart::InTangents, self.input),
            (SceneAnimationSamplePart::OutTangents, self.output),
        ]
    }
}

fn curve_streams(
    source: &AnimationStorage,
    curve: StoredAnimationCurve,
) -> Option<CurveStreams<'_>> {
    let time_track = source.time_tracks.get(curve.time_track as usize)?;
    let width = curve.value_width(time_track.len())?;
    let values = curve.values.get(&source.values)?;
    let (input, output) = match (curve.interpolation, curve.in_tangents, curve.out_tangents) {
        (AnimationInterpolation::CubicSpline, Some(input), Some(output)) => {
            let input = input.get(&source.in_tangents)?;
            let output = output.get(&source.out_tangents)?;
            (input.len() == values.len() && output.len() == values.len()).then_some(())?;
            (input, output)
        }
        (AnimationInterpolation::Step | AnimationInterpolation::Linear, None, None) => {
            (&[][..], &[][..])
        }
        _ => return None,
    };
    Some(CurveStreams {
        width,
        values,
        input,
        output,
    })
}

/// Converts the next scalar of a shape-checked stream in order.
/// The first scalar converts the tuple for subsequent actions.
fn convert_scalar(
    conversion: SpaceConversion,
    kind: AnimationCurveKind,
    part: SceneAnimationSamplePart,
    values: &[f32],
    scalar: usize,
    converted: &mut [f32; 4],
) -> Result<f32, NumericConversionError> {
    match kind {
        AnimationCurveKind::Translation | AnimationCurveKind::Scale => {
            let lane = scalar % 3;
            if lane == 0 {
                let tuple = [values[scalar], values[scalar + 1], values[scalar + 2]];
                let result = if kind == AnimationCurveKind::Translation {
                    conversion.point(tuple)?
                } else {
                    conversion.scale(tuple)?
                };
                converted[..3].copy_from_slice(&result);
            }
            Ok(converted[lane])
        }
        AnimationCurveKind::Rotation => {
            let lane = scalar % 4;
            if lane == 0 {
                let rotation = conversion.rotation(Quat::from_xyzw(
                    values[scalar],
                    values[scalar + 1],
                    values[scalar + 2],
                    values[scalar + 3],
                ))?;
                *converted = [rotation.x, rotation.y, rotation.z, rotation.w];
            }
            if part == SceneAnimationSamplePart::Values
                && lane == 3
                && !Quat::from_xyzw(converted[0], converted[1], converted[2], converted[3])
                    .is_admissible_rotation()
            {
                return Err(NumericConversionError::InvalidAuthoredTransform {
                    source: crate::entity::AuthoredTransformError::ZeroLengthRotation,
                });
            }
            Ok(converted[lane])
        }
        AnimationCurveKind::MorphWeights => {
            let value = values[scalar];
            if value.is_finite() {
                Ok(value)
            } else {
                Err(NumericConversionError::NonFiniteOutput)
            }
        }
    }
}
