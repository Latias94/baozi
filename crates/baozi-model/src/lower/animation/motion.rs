use std::f64::consts::TAU;

use baozi_core::{
    AnimationChannel, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AuthoredTransform, NodeId, Quat,
};

use super::angles::{axis_rotation, unit_axis};
use super::{checked_steps, invalid_animation};
use crate::budget::overflow;
use crate::error::ModelError;
use crate::lower::SceneLowerer;
use crate::math::{Vec3D, add, cross, is_finite, length, mul_scalar, orthonormal_frame, sub};
use crate::recipe::{MotionDef, OscillationChannel, TrackExtrapolation};

impl SceneLowerer<'_> {
    pub(super) fn motion_channels(
        &mut self,
        node: NodeId,
        motion: &MotionDef,
    ) -> Result<(AnimationChannel, Option<AnimationChannel>), ModelError> {
        let AuthoredTransform::Trs {
            translation,
            rotation,
            scale,
        } = self.scene[node].transform
        else {
            return Err(invalid_animation("motion target needs an authored TRS"));
        };
        let translation = translation.to_array().map(f64::from);
        let scale = scale.to_array().map(f64::from);
        let (mut channel, mut extra, extrapolation) = match *motion {
            MotionDef::Spin {
                axis,
                start_time,
                duration,
                start_angle_deg,
                angle_deg,
                max_step_deg,
                extrapolation,
                ..
            } => {
                let axis = unit_axis(axis)?;
                let time = MotionTime::new(start_time, duration)?;
                let valid_step = 0.0 < max_step_deg && max_step_deg <= 90.0;
                if !(start_angle_deg.is_finite() && angle_deg.is_finite() && valid_step) {
                    return Err(invalid_animation(
                        "spin angles must be finite and max_step_deg must be in (0, 90]",
                    ));
                }
                let min_steps = checked_steps(angle_deg.abs() / max_step_deg)?;
                let steps = time.prefer_dyadic(min_steps);
                let base = unit_rotation(rotation)?;
                let spin = self.motion_rotation(node, time, steps, |fraction| {
                    let angle = angle_deg.mul_add(fraction, start_angle_deg % 720.0);
                    base * axis_rotation(axis, angle)
                })?;
                (spin, None, extrapolation)
            }
            MotionDef::Oscillate {
                channel,
                start_time,
                duration,
                amplitude,
                cycles,
                phase_deg,
                samples_per_cycle,
                extrapolation,
                ..
            } => {
                let time = MotionTime::new(start_time, duration)?;
                let wave =
                    Oscillation::new(channel, amplitude, cycles, phase_deg, samples_per_cycle)?;
                let output = match channel {
                    OscillationChannel::Rotate { .. } => {
                        let base = unit_rotation(rotation)?;
                        self.motion_rotation(node, time, wave.steps, |fraction| {
                            base * axis_rotation(wave.axis, wave.offset(fraction))
                        })?
                    }
                    OscillationChannel::Translate { .. } => self.motion_vector(
                        AnimationTarget::NodeTranslation(node),
                        time,
                        wave.steps,
                        |fraction| {
                            Ok(add(
                                translation,
                                mul_scalar(wave.axis, wave.offset(fraction)),
                            ))
                        },
                    )?,
                    OscillationChannel::Scale { .. } => {
                        wave.check_scale(scale)?;
                        self.motion_vector(
                            AnimationTarget::NodeScale(node),
                            time,
                            wave.steps,
                            |fraction| wave.scale_sample(scale, fraction),
                        )?
                    }
                };
                (output, None, extrapolation)
            }
            MotionDef::Orbit {
                center,
                axis,
                start_time,
                duration,
                angle_deg,
                orient_to_tangent,
                samples,
                extrapolation,
                ..
            } => {
                let time = MotionTime::new(start_time, duration)?;
                let orbit = Orbit::new(translation, center, axis, angle_deg, orient_to_tangent)?;
                let steps = samples.max(checked_steps(angle_deg.abs() / 15.0)?);
                let output = self.motion_vector(
                    AnimationTarget::NodeTranslation(node),
                    time,
                    steps,
                    |fraction| Ok(orbit.position(fraction)),
                )?;
                let oriented = orbit
                    .orientation
                    .map(|base| {
                        self.motion_rotation(node, time, steps, |fraction| {
                            axis_rotation(orbit.axis, angle_deg * fraction) * base
                        })
                    })
                    .transpose()?;
                (output, oriented, extrapolation)
            }
        };
        let extrapolation = match extrapolation {
            TrackExtrapolation::Clamp => AnimationExtrapolation::Clamp,
            TrackExtrapolation::Repeat => AnimationExtrapolation::Repeat,
            TrackExtrapolation::PingPong => AnimationExtrapolation::PingPong,
        };
        channel.extrapolation = extrapolation;
        if let Some(channel) = &mut extra {
            channel.extrapolation = extrapolation;
        }
        Ok((channel, extra))
    }

    fn motion_rotation(
        &mut self,
        node: NodeId,
        time: MotionTime,
        steps: usize,
        sample: impl Fn(f64) -> Quat,
    ) -> Result<AnimationChannel, ModelError> {
        let mut keys = self.keyframes(steps.checked_add(1).ok_or_else(overflow)?)?;
        for index in 0..=steps {
            self.control.check()?;
            let fraction = index as f64 / steps as f64;
            keys.push_rotation(time.at(index, steps), sample(fraction))?;
        }
        Ok(keys.rotation_channel(node, AnimationInterpolation::Slerp))
    }

    fn motion_vector(
        &mut self,
        target: AnimationTarget,
        time: MotionTime,
        steps: usize,
        sample: impl Fn(f64) -> Result<Vec3D, ModelError>,
    ) -> Result<AnimationChannel, ModelError> {
        let mut keys = self.keyframes(steps.checked_add(1).ok_or_else(overflow)?)?;
        for index in 0..=steps {
            self.control.check()?;
            let fraction = index as f64 / steps as f64;
            let value = sample(fraction)?.map(|lane| lane as f32);
            if !value.into_iter().all(f32::is_finite) {
                return Err(invalid_animation("procedural sample is not finite in f32"));
            }
            keys.push(time.at(index, steps), value)?;
        }
        Ok(keys.vector_channel(target))
    }
}

#[derive(Clone, Copy)]
struct MotionTime {
    start: f64,
    duration: f64,
}

impl MotionTime {
    fn new(start: f64, duration: f64) -> Result<Self, ModelError> {
        if !start.is_finite() || start < 0.0 || !duration.is_finite() || duration <= 0.0 {
            return Err(invalid_animation(
                "motion start_time must be finite and nonnegative and duration must be finite and positive",
            ));
        }
        let end = (start + duration) as f32;
        if !end.is_finite() || end <= start as f32 {
            return Err(invalid_animation(
                "motion endpoints must be finite and strictly increasing after f32 quantization",
            ));
        }
        Ok(Self { start, duration })
    }

    fn at(self, index: usize, steps: usize) -> f64 {
        self.start + self.duration * index as f64 / steps as f64
    }

    /// Pad only when the dyadic stride fits even at the coarse end of the grid.
    fn prefer_dyadic(self, steps: usize) -> usize {
        let Some(padded) = steps.checked_next_power_of_two() else {
            return steps;
        };
        if padded == steps || padded > steps.saturating_mul(2) {
            return steps;
        }
        let stride = self.duration / padded as f64;
        let end = self.start + self.duration;
        let before_end = self.at(padded - 1, padded);
        if stride > 0.0
            && end - before_end == stride
            && [self.start, before_end, end]
                .into_iter()
                .all(|time| f64::from(time as f32) == time)
        {
            padded
        } else {
            steps
        }
    }
}

struct Oscillation {
    axis: Vec3D,
    amplitude: f64,
    cycles: f64,
    phase_turns: f64,
    steps: usize,
}

impl Oscillation {
    fn new(
        channel: OscillationChannel,
        amplitude: f64,
        cycles: f64,
        phase_deg: f64,
        samples_per_cycle: usize,
    ) -> Result<Self, ModelError> {
        if !amplitude.is_finite() || !phase_deg.is_finite() || !cycles.is_finite() || cycles <= 0.0
        {
            return Err(invalid_animation(
                "oscillation amplitude, cycles and phase_deg must be finite with positive cycles",
            ));
        }
        if !(4..=256).contains(&samples_per_cycle) {
            return Err(invalid_animation(
                "oscillation samples_per_cycle must be in 4..=256",
            ));
        }
        let (axis, per_cycle) = match channel {
            OscillationChannel::Rotate { axis } => {
                let min_density = (amplitude.abs() / 45.0) * TAU;
                (axis, min_density.max(samples_per_cycle as f64))
            }
            OscillationChannel::Translate { axis } | OscillationChannel::Scale { axis } => {
                (axis, samples_per_cycle as f64)
            }
        };
        Ok(Self {
            axis: unit_axis(axis)?,
            amplitude,
            cycles,
            phase_turns: (phase_deg % 360.0) / 360.0,
            steps: checked_steps(cycles * per_cycle)?,
        })
    }

    fn offset(&self, fraction: f64) -> f64 {
        let turns = self.cycles.mul_add(fraction, self.phase_turns) % 1.0;
        self.amplitude * (TAU * turns).sin()
    }

    fn check_scale(&self, base: Vec3D) -> Result<(), ModelError> {
        let minima = std::array::from_fn(|lane| {
            let multiplier = (-self.axis[lane].abs()).mul_add(self.amplitude.abs(), 1.0);
            base[lane] * multiplier
        });
        if !self.positive_scale(base) || !self.positive_scale(minima) {
            return Err(invalid_animation(
                "scale oscillation requires positive f32 scale on affected axes at its continuous extremes",
            ));
        }
        Ok(())
    }

    fn scale_sample(&self, base: Vec3D, fraction: f64) -> Result<Vec3D, ModelError> {
        let offset = self.offset(fraction);
        let scale = std::array::from_fn(|lane| base[lane] * self.axis[lane].mul_add(offset, 1.0));
        if !self.positive_scale(scale) {
            return Err(invalid_animation(
                "scale oscillation produced a nonpositive f32 key",
            ));
        }
        Ok(scale)
    }

    fn positive_scale(&self, scale: Vec3D) -> bool {
        scale
            .into_iter()
            .zip(self.axis)
            .all(|(scale, axis)| axis == 0.0 || (scale as f32) > 0.0)
    }
}

struct Orbit {
    start: Vec3D,
    axis: Vec3D,
    radius: Vec3D,
    normal_tangent: Vec3D,
    angle_deg: f64,
    orientation: Option<Quat>,
}

impl Orbit {
    fn new(
        start: Vec3D,
        center: Vec3D,
        authored_axis: Vec3D,
        angle_deg: f64,
        orient_to_tangent: bool,
    ) -> Result<Self, ModelError> {
        if !is_finite(center) || !angle_deg.is_finite() {
            return Err(invalid_animation("orbit center and angle must be finite"));
        }
        let axis = unit_axis(authored_axis)?;
        let normal_tangent = orbit_tangent(authored_axis, sub(start, center));
        let radius = cross(normal_tangent, axis);
        let distance = length(radius);
        if !distance.is_finite() || distance <= 1e-9 {
            return Err(invalid_animation(
                "orbit perpendicular radius must be finite and greater than 1e-9",
            ));
        }
        let orientation = if orient_to_tangent {
            if angle_deg == 0.0 {
                return Err(invalid_animation(
                    "a zero-angle orbit has no signed tangent direction",
                ));
            }
            let axes = orthonormal_frame(axis, mul_scalar(normal_tangent, angle_deg.signum()))
                .ok_or_else(|| invalid_animation("cannot construct the orbit tangent frame"))?;
            Some(rotation_from_axes(axes)?)
        } else {
            None
        };
        Ok(Self {
            start,
            axis,
            radius,
            normal_tangent,
            angle_deg,
            orientation,
        })
    }

    fn position(&self, fraction: f64) -> Vec3D {
        let radians = ((self.angle_deg * fraction) % 360.0).to_radians();
        let cosine_offset = -2.0 * (0.5 * radians).sin().powi(2);
        add(
            self.start,
            add(
                mul_scalar(self.radius, cosine_offset),
                mul_scalar(self.normal_tangent, radians.sin()),
            ),
        )
    }
}

fn orbit_tangent(axis: Vec3D, offset: Vec3D) -> Vec3D {
    let extent = |vector: Vec3D| vector.map(f64::abs).into_iter().fold(0.0, f64::max);
    let scale = extent(offset);
    if scale == 0.0 || !is_finite(offset) {
        return [0.0; 3];
    }
    let axis_extent = extent(axis);
    let axis = axis.map(|value| value / axis_extent);
    let offset = offset.map(|value| value / scale);
    let tangent = cross(axis, offset);
    // Check the error of each cross-product component in scaled coordinates.
    // A long axial offset can otherwise produce a spurious transverse radius.
    let parallel = [(1, 2), (2, 0), (0, 1)]
        .into_iter()
        .zip(tangent)
        .all(|((i, j), value)| {
            let terms = (axis[i] * offset[j]).abs() + (axis[j] * offset[i]).abs();
            value.abs() <= 8.0 * f64::EPSILON * terms
        });
    if parallel {
        [0.0; 3]
    } else {
        let norm = length(axis);
        tangent.map(|value| (value / norm) * scale)
    }
}

fn unit_rotation(rotation: Quat) -> Result<Quat, ModelError> {
    rotation
        .normalize()
        .ok_or_else(|| invalid_animation("invalid base or tangent rotation"))
}

/// Uses the largest diagonal near half turns to avoid cancellation.
fn rotation_from_axes(
    [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]]: [Vec3D; 3],
) -> Result<Quat, ModelError> {
    let trace = xx + yy + zz;
    let parts = if trace >= 0.0 {
        [yz - zy, zx - xz, xy - yx, 1.0 + trace]
    } else if xx >= yy && xx >= zz {
        [1.0 + xx - yy - zz, xy + yx, xz + zx, yz - zy]
    } else if yy >= zz {
        [xy + yx, 1.0 - xx + yy - zz, yz + zy, zx - xz]
    } else {
        [xz + zx, yz + zy, 1.0 - xx - yy + zz, xy - yx]
    };
    unit_rotation(Quat::from_array(parts.map(|part| part as f32)))
}
