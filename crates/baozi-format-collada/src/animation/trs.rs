use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, AuthoredTransform,
    Mat4, NodeId, Quat, Vec3,
};
use baozi_import::ImportError;

use crate::{invalid, transform::Transform};

use super::{
    curve::{Knot, Shape, lerp},
    output::{Projection, narrow, product, row, stride},
};

const MAX_ROTATION_SUBDIVISIONS: usize = 4096;
const MAX_ANGLE_ERROR_DEGREES: f64 = 0.002;

pub(super) fn rotation(
    node: NodeId,
    mut authored: Transform,
    shape: Shape,
    times: &[f64],
    project: &Projection<'_, '_, '_>,
    sample: impl Fn(usize, f64) -> Knot,
) -> Result<AnimationChannel, ImportError> {
    let step = matches!(shape, Shape::Step | Shape::Constant);
    let mut subdivisions = project
        .budget
        .array(times.len() - 1, "COLLADA rotation subdivisions")?;
    let mut count = 1usize;
    if !step {
        let axis: [f64; 3] = std::array::from_fn(|lane| sample(lane, times[0]).value);
        for (key, &time) in times.iter().enumerate() {
            project.ctx.check_cancelled()?;
            for (lane, &axis) in axis.iter().enumerate() {
                let knot = sample(lane, time);
                if knot.value != axis
                    || (shape == Shape::Cubic
                        && (key > 0 && knot.incoming != 0.0
                            || key + 1 < times.len() && knot.outgoing != 0.0))
                {
                    return Err(invalid(
                        "continuous rotation animation requires a fixed axis",
                    ));
                }
            }
        }
        for interval in times.windows(2) {
            project.ctx.check_cancelled()?;
            let [start, end] = [interval[0], interval[1]];
            let a = sample(3, start);
            let b = sample(3, end);
            let divisions = rotation_divisions(shape, a, b, end - start)?;
            count = count
                .checked_add(divisions)
                .ok_or_else(|| invalid("rotation key count overflow"))?;
            subdivisions.push(divisions);
        }
    }
    let mut samples = project.budget.array(
        if step { times.len() } else { count },
        "COLLADA rotation sample times",
    )?;
    samples.push(times[0]);
    for (key, interval) in times.windows(2).enumerate() {
        let [start, end] = [interval[0], interval[1]];
        let divisions = if step { 1 } else { subdivisions[key] };
        for at in 1..divisions {
            project.ctx.check_cancelled()?;
            let time = start + (end - start) * (at as f64 / divisions as f64);
            if time <= samples[samples.len() - 1] || time >= end {
                return Err(invalid(
                    "rotation subdivisions collapse in floating-point time",
                ));
            }
            samples.push(time);
        }
        samples.push(end);
    }
    let mut values = project
        .budget
        .array(samples.len(), "COLLADA rotation samples")?;
    for &time in &samples {
        project.ctx.check_cancelled()?;
        for (lane, value) in authored.values[..4].iter_mut().enumerate() {
            *value = sample(lane, time).value;
        }
        let AuthoredTransform::Trs { rotation, .. } = authored.authored()? else {
            return Err(invalid("rotation sample is not a TRS transform"));
        };
        append_quat(&mut values, rotation);
    }
    Ok(AnimationChannel::new(
        AnimationTarget::NodeRotation(node),
        if step {
            AnimationInterpolation::Step
        } else {
            AnimationInterpolation::Slerp
        },
        project.times(&samples)?,
        AnimationValues::Quat(values),
    ))
}

fn rotation_divisions(shape: Shape, a: Knot, b: Knot, dt: f64) -> Result<usize, ImportError> {
    let delta = b.value - a.value;
    let subdivisions = if shape == Shape::Cubic {
        // Differences of the scalar Bézier controls bound the speed and acceleration
        // across the interval. A chord deviates from the curve by at most |a''| / 8.
        let first = a.outgoing * dt / 3.0;
        let last = b.incoming * dt / 3.0;
        let middle = delta - first - last;
        let speed = 3.0 * first.abs().max(middle.abs()).max(last.abs());
        let acceleration = 6.0 * (middle - first).abs().max((last - middle).abs());
        (speed / 90.0).max((acceleration / (8.0 * MAX_ANGLE_ERROR_DEGREES)).sqrt())
    } else {
        delta.abs() / 90.0
    };
    if !subdivisions.is_finite() || subdivisions > MAX_ROTATION_SUBDIVISIONS as f64 {
        return Err(invalid(
            "rotation interval needs too many quaternion samples",
        ));
    }
    Ok((subdivisions.ceil() as usize).max(1).next_power_of_two())
}

fn append_quat(values: &mut Vec<[f32; 4]>, quaternion: Quat) {
    let row = quaternion.to_array();
    values.push(
        if values
            .last()
            .is_some_and(|&previous| Quat::from(previous).dot(quaternion) < 0.0)
        {
            row.map(|value| -value)
        } else {
            row
        },
    );
}

pub(super) struct MatrixSampler<'a, F> {
    pub(super) translation_only: bool,
    pub(super) whole: Option<&'a [f64]>,
    pub(super) at: F,
}

pub(super) struct MatrixOutput {
    pub(super) rest: AuthoredTransform,
    pub(super) channels: [Option<AnimationChannel>; 3],
}

pub(super) fn matrix(
    node: NodeId,
    authored: Transform,
    shape: Shape,
    times: &[f64],
    project: &Projection<'_, '_, '_>,
    sampler: MatrixSampler<'_, impl Fn(usize, f64) -> Knot>,
) -> Result<MatrixOutput, ImportError> {
    let rest = Pose::of(authored)?.into();
    let mode = match shape {
        Shape::Constant | Shape::Step => AnimationInterpolation::Step,
        Shape::Linear => AnimationInterpolation::Linear,
        Shape::Cubic if sampler.translation_only => AnimationInterpolation::CubicSpline,
        Shape::Cubic => {
            return Err(invalid(
                "BEZIER matrix animation supports only translation components",
            ));
        }
    };
    let mut translations = project.budget.array(
        product(times.len(), stride(mode))?,
        "COLLADA matrix translation samples",
    )?;
    let mut rotations = project.budget.array(
        if sampler.translation_only {
            0
        } else {
            times.len()
        },
        "COLLADA matrix rotation samples",
    )?;
    let mut scales = project.budget.array(
        if sampler.translation_only {
            0
        } else {
            times.len()
        },
        "COLLADA matrix scale samples",
    )?;
    let pose = |time: f64| {
        let values = std::array::from_fn(|lane| (sampler.at)(lane, time).value);
        Pose::of(Transform { values, ..authored })
    };
    for &time in times {
        project.ctx.check_cancelled()?;
        if sampler.translation_only {
            let axes = [3, 7, 11].map(|lane| (sampler.at)(lane, time));
            for index in 0..stride(mode) {
                let [x, y, z] = axes.map(|knot| {
                    narrow(row(mode, knot, index, project.range, time) * authored.translation_scale)
                });
                translations.push([x?, y?, z?]);
            }
        } else {
            let sample = match sampler.whole.filter(|_| shape == Shape::Linear) {
                Some(keys) => {
                    let after = keys.partition_point(|&key| key < time);
                    if after > 0 && after < keys.len() && keys[after] != time {
                        // A clip boundary inside an authored matrix interval must use
                        // the same TRS interpolation as the rest of that interval.
                        let [a, b] = [keys[after - 1], keys[after]];
                        pose(a)?.blend(pose(b)?, (time - a) / (b - a))
                    } else {
                        pose(time)?
                    }
                }
                None => pose(time)?,
            };
            translations.push(sample.translation.to_array());
            append_quat(&mut rotations, sample.rotation);
            scales.push(sample.scale.to_array());
        }
    }
    let translation = AnimationChannel::new(
        AnimationTarget::NodeTranslation(node),
        mode,
        project.times(times)?,
        AnimationValues::Vec3(translations),
    );
    let channels = if sampler.translation_only {
        [Some(translation), None, None]
    } else {
        let rotation = if mode == AnimationInterpolation::Linear {
            AnimationInterpolation::Slerp
        } else {
            mode
        };
        [
            Some(translation),
            Some(AnimationChannel::new(
                AnimationTarget::NodeRotation(node),
                rotation,
                project.times(times)?,
                AnimationValues::Quat(rotations),
            )),
            Some(AnimationChannel::new(
                AnimationTarget::NodeScale(node),
                mode,
                project.times(times)?,
                AnimationValues::Vec3(scales),
            )),
        ]
    };
    Ok(MatrixOutput { rest, channels })
}

struct Pose {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
}

impl Pose {
    fn of(transform: Transform) -> Result<Self, ImportError> {
        let matrix = transform.authored()?.to_matrix();
        let (rotation, scale) = decompose(matrix)?;
        let [x, y, z, _] = matrix.columns[3];
        Ok(Self {
            translation: Vec3::new(x, y, z),
            rotation,
            scale,
        })
    }

    fn blend(self, other: Self, u: f64) -> Self {
        let blend = |a: Vec3, b: Vec3| {
            let [a, b] = [a.to_array(), b.to_array()];
            Vec3::from_array(std::array::from_fn(|i| {
                lerp(f64::from(a[i]), f64::from(b[i]), u) as f32
            }))
        };
        Self {
            translation: blend(self.translation, other.translation),
            rotation: self.rotation.slerp(other.rotation, u as f32),
            scale: blend(self.scale, other.scale),
        }
    }
}

impl From<Pose> for AuthoredTransform {
    fn from(pose: Pose) -> Self {
        Self::Trs {
            translation: pose.translation,
            rotation: pose.rotation,
            scale: pose.scale,
        }
    }
}

fn decompose(matrix: Mat4) -> Result<(Quat, Vec3), ImportError> {
    let [x, y, z, _] = matrix.columns;
    let columns = [x, y, z].map(|[x, y, z, _]| [x, y, z].map(f64::from));
    let mut scale = columns.map(length);
    let mut axes: [[f64; 3]; 3] = std::array::from_fn(|i| {
        if scale[i] == 0.0 {
            [0.0; 3]
        } else {
            columns[i].map(|value| value / scale[i])
        }
    });
    let [x, y, z] = axes;
    if [dot(x, y), dot(x, z), dot(y, z)]
        .into_iter()
        .any(|value| value.abs() > 64.0 * f64::from(f32::EPSILON))
    {
        return Err(invalid(
            "animated COLLADA matrix contains shear and has no TRS representation",
        ));
    }
    let zeros = scale.map(|value| value == 0.0);
    match zeros.into_iter().filter(|&zero| zero).count() {
        3 => return Ok((Quat::IDENTITY, Vec3::ZERO)),
        2 => {
            let present = zeros
                .iter()
                .position(|&zero| !zero)
                .expect("one nonzero scale");
            let reference = (0..3)
                .min_by(|&a, &b| axes[present][a].abs().total_cmp(&axes[present][b].abs()))
                .expect("three reference axes");
            let mut direction = [0.0; 3];
            direction[reference] = 1.0;
            let other = (present + 1) % 3;
            axes[other] = unit(cross(axes[present], direction));
            axes[(present + 2) % 3] = cross(axes[present], axes[other]);
        }
        1 => {
            let absent = zeros.iter().position(|&zero| zero).expect("one zero scale");
            let [a, b] = [(absent + 1) % 3, (absent + 2) % 3];
            axes[absent] = unit(cross(axes[a], axes[b]));
            axes[b] = cross(axes[absent], axes[a]);
        }
        _ => {
            axes[2] = unit(cross(x, y));
            axes[1] = cross(axes[2], x);
            scale[2] = scale[2].copysign(dot(z, axes[2]));
        }
    }
    let [x, y, z] = scale.map(narrow);
    Ok((quaternion(axes)?, Vec3::new(x?, y?, z?)))
}

fn quaternion(
    [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]]: [[f64; 3]; 3],
) -> Result<Quat, ImportError> {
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
    Quat::from_array(parts.map(|value| value as f32))
        .normalize()
        .ok_or_else(|| invalid("invalid animated matrix rotation"))
}

fn dot([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> f64 {
    a * x + b * y + c * z
}

fn cross([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    let length = length(a);
    a.map(|value| value / length)
}
