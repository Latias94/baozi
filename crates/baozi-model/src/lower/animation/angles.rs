use baozi_core::{AnimationChannel, AnimationInterpolation, EulerOrder, NodeId, Quat};

use super::{checked_steps, invalid_animation};
use crate::budget::overflow;
use crate::error::{ModelError, ModelErrorKind};
use crate::lower::SceneLowerer;
use crate::math::{Vec3D, normalize};
use crate::recipe::{AnimationTrackDef, EulerOrderDef, TrackInterpolation};

impl SceneLowerer<'_> {
    pub(super) fn axis_angle_track(
        &mut self,
        node: NodeId,
        track: &AnimationTrackDef,
        axis: Vec3D,
        angles: &[f64],
    ) -> Result<AnimationChannel, ModelError> {
        let axis = unit_axis(axis)?;
        self.angle_track(
            node,
            track,
            angles.as_chunks::<1>().0,
            |[delta]| dyadic_steps(delta.abs() / 45.0),
            |[angle]| axis_rotation(axis, angle),
        )
    }

    pub(super) fn euler_track(
        &mut self,
        node: NodeId,
        track: &AnimationTrackDef,
        order: EulerOrderDef,
        angles: &[Vec3D],
    ) -> Result<AnimationChannel, ModelError> {
        let order = match order {
            EulerOrderDef::Xyz => EulerOrder::Xyz,
            EulerOrderDef::Xzy => EulerOrder::Xzy,
            EulerOrderDef::Yxz => EulerOrder::Yxz,
            EulerOrderDef::Yzx => EulerOrder::Yzx,
            EulerOrderDef::Zxy => EulerOrder::Zxy,
            EulerOrderDef::Zyx => EulerOrder::Zyx,
        };
        self.angle_track(node, track, angles, euler_steps, |angles| {
            order.to_quat(angles.map(|angle| (angle % 720.0).to_radians() as f32))
        })
    }

    fn angle_track<const N: usize>(
        &mut self,
        node: NodeId,
        track: &AnimationTrackDef,
        angles: &[[f64; N]],
        subdivisions: impl Fn([f64; N]) -> Result<usize, ModelError>,
        rotation: impl Fn([f64; N]) -> Quat,
    ) -> Result<AnimationChannel, ModelError> {
        if angles.is_empty() || angles.len() != track.timestamps.len() {
            return Err(invalid_animation(
                "expected one angle sample per timestamp and at least one key",
            ));
        }
        self.ledger.charge_work(angles.len())?;
        let step = track.interpolation == TrackInterpolation::Step;
        let segments = angles.windows(2).zip(track.timestamps.windows(2));
        let interval_steps = |deltas| if step { Ok(1) } else { subdivisions(deltas) };
        let mut count = 1_usize;
        let mut previous = f64::NEG_INFINITY;
        for (&time, row) in track.timestamps.iter().zip(angles) {
            self.control.check()?;
            if !time.is_finite() || time < 0.0 || time <= previous {
                return Err(invalid_animation(
                    "angle track timestamps must be finite, nonnegative and strictly increasing",
                ));
            }
            if !row.iter().all(|angle| angle.is_finite()) {
                return Err(invalid_animation("angle track values must be finite"));
            }
            previous = time;
        }
        for (pair, _) in segments.clone() {
            self.control.check()?;
            let steps = interval_steps(deltas(pair[0], pair[1]))?;
            count = count.checked_add(steps).ok_or_else(overflow)?;
            if count > self.ledger.budget().max_procedural_keyframes {
                return Err(ModelError::new(
                    ModelErrorKind::BudgetExceeded,
                    "expanded angle track exceeds the procedural keyframe limit",
                ));
            }
        }
        let mut keys = self.keyframes(count)?;
        keys.push_rotation(track.timestamps[0], rotation(angles[0]))?;
        for (pair, times) in segments {
            let delta = deltas(pair[0], pair[1]);
            let steps = interval_steps(delta)?;
            for index in 1..=steps {
                self.control.check()?;
                let (time, sample) = if index == steps {
                    (times[1], pair[1])
                } else {
                    let fraction = index as f64 / steps as f64;
                    let time = (times[1] - times[0]).mul_add(fraction, times[0]);
                    let sample = std::array::from_fn(|lane| {
                        delta[lane].mul_add(fraction, pair[0][lane] % 720.0)
                    });
                    (time, sample)
                };
                keys.push_rotation(time, rotation(sample))?;
            }
        }
        let interpolation = if step {
            AnimationInterpolation::Step
        } else {
            AnimationInterpolation::Slerp
        };
        Ok(keys.rotation_channel(node, interpolation))
    }
}

fn deltas<const N: usize>(first: [f64; N], last: [f64; N]) -> [f64; N] {
    std::array::from_fn(|lane| last[lane] - first[lane])
}

fn dyadic_steps(min_steps: f64) -> Result<usize, ModelError> {
    checked_steps(min_steps)?
        .checked_next_power_of_two()
        .ok_or_else(overflow)
}

/// Matches the exporter's dyadic cuts. For angular travel `a`, both unit
/// quaternion curves have second derivative bounded by `(a/2)^2`, and their
/// errors from their common chord bound their mutual distance by `a^2/16`.
fn euler_steps(deltas: Vec3D) -> Result<usize, ModelError> {
    let deltas = deltas.map(f64::abs);
    let curved = deltas.iter().filter(|&&delta| delta != 0.0).count() > 1;
    let cap_deg = if curved { 0.05_f64.to_degrees() } else { 90.0 };
    dyadic_steps(deltas.into_iter().sum::<f64>() / cap_deg)
}

pub(super) fn unit_axis(axis: Vec3D) -> Result<Vec3D, ModelError> {
    normalize(axis).ok_or_else(|| invalid_animation("animation axis must be finite and nonzero"))
}

pub(super) fn axis_rotation(axis: Vec3D, degrees: f64) -> Quat {
    let (sin, cos) = (0.5 * (degrees % 720.0).to_radians()).sin_cos();
    let [axis_x, axis_y, axis_z] = axis.map(|part| (part * sin) as f32);
    Quat::from_xyzw(axis_x, axis_y, axis_z, cos as f32)
}
