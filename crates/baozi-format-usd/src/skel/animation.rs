use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, AuthoredTransform,
    NodeId,
};
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError};
use glam::{DAffine3, DMat4};

use crate::{
    invalid,
    layer::{Prim, Value, field},
    stage::{Index, Timeline},
    xform::{checkpoint, orientation, scalar, tuple, vec3},
};

use super::{
    JointOrder, check_joint_count, has_value, optional_array, relationship, required_array,
    scratch, token,
};

pub(super) struct Animation<'a, 'data> {
    columns: Vec<Option<usize>>,
    translation: Track<'a, 'data>,
    rotation: Track<'a, 'data>,
    scale: Track<'a, 'data>,
    complete_default: bool,
    first: Option<f64>,
    _column_bytes: ByteReservation,
}

impl<'a, 'data> Animation<'a, 'data> {
    pub(super) fn read(
        index: &Index<'a, 'data>,
        skeleton_row: usize,
        order: JointOrder<'_, '_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        let Some(row) = relationship(
            index,
            skeleton_row,
            "skel:animationSource",
            "SkelAnimation",
            ctx,
        )?
        else {
            return Ok(None);
        };
        let prim = index.nth(row);
        if inactive(index, row) {
            ctx.recover(
                "usd.skel_animation",
                format!("animation source {} is inactive", index.path(row)),
                None,
            )?;
            return Ok(None);
        }
        let joint_properties = ["translations", "rotations", "scales"];
        let mut has_joint_properties = false;
        for (i, property) in prim.properties.iter().enumerate() {
            checkpoint(i, ctx)?;
            if !property.value.as_ref().is_some_and(has_value) {
                continue;
            }
            let direct = property.name.as_ref();
            if let Some(name) = direct.strip_suffix(".timeSamples")
                && !joint_properties.contains(&name)
                && !matches!(name, "extent" | "extentsHint" | "blendShapeWeights")
            {
                ctx.recover(
                    "usd.skel_animation",
                    format!("unsupported animated {name} on {}", index.path(row)),
                    None,
                )?;
            }
            if let Some(name) = direct.strip_suffix(".connect")
                && joint_properties.contains(&name)
            {
                ctx.recover(
                    "usd.skel_animation",
                    format!("unsupported connection for {name} on {}", index.path(row)),
                    None,
                )?;
                return Ok(None);
            }
            let name = direct.strip_suffix(".timeSamples").unwrap_or(direct);
            has_joint_properties |= joint_properties.contains(&name);
        }
        if !has_joint_properties {
            return Ok(None);
        }
        let joints = required_array(prim, "joints")?;
        let (mut columns, column_bytes) =
            scratch(order.len(), "OpenUSD animation joint mapping", ctx)?;
        columns.resize(order.len(), None);
        let mut mapped = false;
        for (column, joint) in joints.iter().enumerate() {
            checkpoint(column, ctx)?;
            if let Some(joint) = order.find(token(joint)?) {
                if columns[joint].replace(column).is_some() {
                    return Err(invalid(format_args!(
                        "duplicate animation joint on {}",
                        index.path(row)
                    )));
                }
                mapped = true;
            }
        }
        if !mapped {
            return Ok(None);
        }
        let translation = Track::read(
            prim,
            "translations",
            "translations.timeSamples",
            joints.len(),
            ctx,
        )?;
        let rotation = Track::read(
            prim,
            "rotations",
            "rotations.timeSamples",
            joints.len(),
            ctx,
        )?;
        let scale = Track::read(prim, "scales", "scales.timeSamples", joints.len(), ctx)?;
        let tracks = [&translation, &rotation, &scale];
        if tracks
            .iter()
            .any(|track| track.default.is_none() && track.samples.is_empty())
        {
            ctx.recover(
                "usd.skel_animation",
                format!("joint animation {} requires translations, rotations, and scales to supply a pose", index.path(row)),
                None,
            )?;
            return Ok(None);
        }
        let complete_default = tracks.iter().all(|track| track.default.is_some());
        let first = tracks
            .iter()
            .filter_map(|track| track.samples.first().map(|frame| frame.time))
            .min_by(f64::total_cmp);
        Ok(Some(Self {
            columns,
            translation,
            rotation,
            scale,
            complete_default,
            first,
            _column_bytes: column_bytes,
        }))
    }

    pub(super) fn pose(
        &self,
        joint: usize,
        rest: Option<DAffine3>,
        path: &str,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<Pose<'_, 'a, 'data>>, ImportError> {
        let Some(column) = self.columns[joint] else {
            return Ok(None);
        };
        let transform = if self.complete_default {
            AuthoredTransform::Trs {
                translation: vec3(tuple(self.translation.default_at(column))?)?,
                rotation: quaternion(self.rotation.default_at(column))?.into(),
                scale: vec3(tuple(self.scale.default_at(column))?)?,
            }
        } else {
            let Some(rest) = rest else { return Ok(None) };
            let Some(transform) = rest_trs(rest) else {
                ctx.recover(
                    "usd.skel_animation",
                    format!(
                        "animated joint {path} has a rest matrix that cannot be represented as TRS"
                    ),
                    None,
                )?;
                return Ok(None);
            };
            transform
        };
        Ok(Some(Pose {
            transform,
            animation: self,
            column,
        }))
    }
}

#[derive(Clone, Copy)]
struct Frame<'a, 'data> {
    time: f64,
    values: &'a [Value<'data>],
}

struct Track<'a, 'data> {
    default: Option<&'a [Value<'data>]>,
    samples: Vec<Frame<'a, 'data>>,
    _sample_bytes: ByteReservation,
}

impl<'a, 'data> Track<'a, 'data> {
    fn read(
        prim: &'a Prim<'data>,
        name: &str,
        samples_name: &str,
        joint_count: usize,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let default = optional_array(prim, name)?;
        if let Some(default) = default {
            check_joint_count(default, joint_count, name)?;
        }
        let authored = match prim.value(samples_name) {
            None | Some(Value::None) => &[][..],
            Some(Value::Dictionary(samples)) => samples.as_slice(),
            _ => {
                return Err(invalid(format_args!(
                    "{samples_name} must be a time-sample dictionary"
                )));
            }
        };
        let (mut samples, sample_bytes) =
            scratch(authored.len(), "OpenUSD joint sample index", ctx)?;
        for (i, (time, value)) in authored.iter().enumerate() {
            checkpoint(i, ctx)?;
            let time = scalar(time)?;
            let Value::Array(values) = value else {
                return Err(invalid(format_args!(
                    "{samples_name} values must be arrays"
                )));
            };
            check_joint_count(values, joint_count, samples_name)?;
            samples.push(Frame { time, values });
        }
        if !samples.is_empty() {
            samples.sort_unstable_by(|left, right| left.time.total_cmp(&right.time));
            ctx.check_cancelled()?;
            if samples.windows(2).any(|pair| pair[0].time >= pair[1].time) {
                return Err(invalid(format_args!(
                    "{samples_name} contains duplicate time codes"
                )));
            }
        }
        Ok(Self {
            default,
            samples,
            _sample_bytes: sample_bytes,
        })
    }

    fn default_at(&self, column: usize) -> &Value<'data> {
        &self.default.expect("authored default transforms")[column]
    }

    fn values<const N: usize>(
        &self,
        column: usize,
        constant_time: Option<f64>,
        read: impl Fn(&Value<'data>) -> Result<[f32; N], ImportError>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Option<Samples<N>>, ImportError> {
        let sample_count = if self.samples.is_empty() {
            usize::from(constant_time.is_some())
        } else {
            self.samples.len()
        };
        if sample_count == 0 {
            return Ok(None);
        }
        let mut times = budget.array(sample_count, "OpenUSD joint timestamps")?;
        let mut values = budget.array(sample_count, "OpenUSD joint samples")?;
        if self.samples.is_empty() {
            // A missing default on any component makes USD use rest at default time.
            // At numeric times the other components may still resolve to constants.
            times.push(constant_time.expect("constant-only animation track was requested"));
            values.push(read(self.default_at(column))?);
        } else {
            for (i, frame) in self.samples.iter().enumerate() {
                checkpoint(i, ctx)?;
                times.push(frame.time);
                values.push(read(&frame.values[column])?);
            }
        }
        Ok(Some(Samples { times, values }))
    }
}

struct Samples<const N: usize> {
    times: Vec<f64>,
    values: Vec<[f32; N]>,
}

pub(super) struct Pose<'track, 'a, 'data> {
    pub(super) transform: AuthoredTransform,
    animation: &'track Animation<'a, 'data>,
    column: usize,
}

impl Pose<'_, '_, '_> {
    pub(super) fn add_channels(
        &self,
        node: NodeId,
        timeline: &mut Timeline,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let animation = self.animation;
        let constant_time = if animation.complete_default {
            None
        } else {
            animation.first
        };
        let vec_interpolation = if timeline.held {
            AnimationInterpolation::Step
        } else {
            AnimationInterpolation::Linear
        };
        let quat_interpolation = if timeline.held {
            AnimationInterpolation::Step
        } else {
            AnimationInterpolation::Slerp
        };
        for (track, target) in [
            (
                &animation.translation,
                AnimationTarget::NodeTranslation(node),
            ),
            (&animation.scale, AnimationTarget::NodeScale(node)),
        ] {
            if let Some(samples) = track.values(self.column, constant_time, vector, budget, ctx)? {
                let channel = AnimationChannel::new(
                    target,
                    vec_interpolation,
                    samples.times,
                    AnimationValues::Vec3(samples.values),
                );
                timeline.add_channel(channel, budget)?;
            }
        }
        if let Some(samples) =
            animation
                .rotation
                .values(self.column, constant_time, quaternion, budget, ctx)?
        {
            let channel = AnimationChannel::new(
                AnimationTarget::NodeRotation(node),
                quat_interpolation,
                samples.times,
                AnimationValues::Quat(samples.values),
            );
            timeline.add_channel(channel, budget)?;
        }
        Ok(())
    }
}

fn rest_trs(rest: DAffine3) -> Option<AuthoredTransform> {
    let matrix = DMat4::from(rest);
    let det = matrix.determinant();
    if det == 0.0
        || !det.is_finite()
        || [matrix.x_axis, matrix.y_axis, matrix.z_axis]
            .iter()
            .any(|axis| axis.length_squared() < f64::MIN_POSITIVE)
    {
        return None;
    }
    let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
    if !scale.is_finite()
        || !rotation.is_finite()
        || !translation.is_finite()
        || rotation.length_squared() == 0.0
    {
        return None;
    }
    let rotation = rotation.normalize();
    let rebuilt = DMat4::from_scale_rotation_translation(scale, rotation, translation);
    for (column, rebuilt) in matrix
        .to_cols_array_2d()
        .into_iter()
        .zip(rebuilt.to_cols_array_2d())
    {
        let magnitude = column
            .into_iter()
            .map(f64::abs)
            .fold(f64::MIN_POSITIVE, f64::max);
        if column
            .into_iter()
            .zip(rebuilt)
            .any(|(a, b)| (a - b).abs() > 1e-6 * magnitude)
        {
            return None;
        }
    }
    Some(AuthoredTransform::Trs {
        translation: vec3(translation.to_array()).ok()?,
        rotation: rotation.to_array().map(|value| value as f32).into(),
        scale: vec3(scale.to_array()).ok()?,
    })
}

fn vector(value: &Value<'_>) -> Result<[f32; 3], ImportError> {
    Ok(vec3(tuple(value)?)?.to_array())
}

fn quaternion(value: &Value<'_>) -> Result<[f32; 4], ImportError> {
    Ok(orientation(value, false)?
        .to_array()
        .map(|value| value as f32))
}

fn inactive(index: &Index<'_, '_>, row: usize) -> bool {
    std::iter::successors(Some(row), |&row| index.parent(row)).any(|row| {
        let prim = index.nth(row);
        prim.specifier == crate::layer::Specifier::Class
            || matches!(field(&prim.fields, "active"), Some(Value::Bool(false)))
    })
}
