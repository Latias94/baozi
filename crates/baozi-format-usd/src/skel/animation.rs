use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues,
    AuthoredTransform64, LogicalMesh, MeshInstanceId, NodeId,
};
use baozi_import::{ByteReservation, DecodeBudget, ImportContext, ImportError};
use glam::{DAffine3, DMat4};

use crate::{
    invalid,
    layer::{Array, Prim, Row, Value},
    stage::{Index, Timeline},
    xform::{checkpoint, orientation, scalar, tuple, vec3},
};

use super::{
    JointOrder, has_value, inactive, optional_array, relationship, required_array, scratch, token,
};

pub(super) fn source(
    index: &Index<'_, '_>,
    host: usize,
    ctx: &mut ImportContext<'_>,
) -> Result<Option<usize>, ImportError> {
    let row = relationship(index, host, "skel:animationSource", "SkelAnimation", ctx)?;
    if let Some(row) = row
        && inactive(index, row)
    {
        ctx.recover(
            "usd.skel_animation",
            format!("animation source {} is inactive", index.path(row)),
            None,
        )?;
        return Ok(None);
    }
    Ok(row)
}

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
        row: usize,
        order: JointOrder<'_, '_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        let prim = index.nth(row);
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
        let count = (joints.len(), "joints");
        let translation =
            Track::read(prim, "translations", "translations.timeSamples", count, ctx)?;
        let rotation = Track::read(prim, "rotations", "rotations.timeSamples", count, ctx)?;
        let scale = Track::read(prim, "scales", "scales.timeSamples", count, ctx)?;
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
        let transform = if let Some(rest) = rest.filter(|_| !self.complete_default) {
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
        } else {
            let initial = |track: &Track<'a, 'data>| {
                if !self.complete_default
                    && let Some(frame) = track.samples.first()
                {
                    frame.values.at(column)
                } else {
                    track.default_at(column)
                }
            };
            AuthoredTransform64::Trs {
                translation: tuple(initial(&self.translation))?,
                rotation: orientation(initial(&self.rotation), false)?.to_array(),
                scale: tuple(initial(&self.scale))?,
            }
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
    values: Array<'a, 'data>,
}

struct Track<'a, 'data> {
    default: Option<Array<'a, 'data>>,
    samples: Vec<Frame<'a, 'data>>,
    _sample_bytes: ByteReservation,
}

impl<'a, 'data> Track<'a, 'data> {
    fn read(
        prim: &'a Prim<'data>,
        name: &str,
        samples_name: &str,
        (width, order): (usize, &str),
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let check_count = |values: Array<'_, '_>, name: &str| {
            if values.len() == width {
                Ok(())
            } else {
                Err(invalid(format_args!("{name} count does not match {order}")))
            }
        };
        let default = optional_array(prim, name)?;
        if let Some(default) = default {
            check_count(default, name)?;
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
            scratch(authored.len(), "OpenUSD animation sample index", ctx)?;
        for (i, (time, value)) in authored.iter().enumerate() {
            checkpoint(i, ctx)?;
            let time = scalar(time)?;
            let Some(values) = value.array() else {
                return Err(invalid(format_args!(
                    "{samples_name} values must be arrays"
                )));
            };
            check_count(values, samples_name)?;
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

    fn default_at(&self, column: usize) -> Row<'a, 'data> {
        self.default
            .expect("authored default transforms")
            .at(column)
    }

    fn values<const N: usize>(
        &self,
        column: usize,
        constant_time: Option<f64>,
        read: impl Fn(Row<'a, 'data>) -> Result<[f32; N], ImportError>,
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
                values.push(read(frame.values.at(column))?);
            }
        }
        Ok(Some(Samples { times, values }))
    }
}

pub(super) struct Weights<'a> {
    columns: Vec<(&'a str, usize)>,
    default: Option<Vec<f32>>,
    times: Vec<f64>,
    samples: Vec<f32>,
}

impl<'a> Weights<'a> {
    pub(super) fn read(
        index: &Index<'a, '_>,
        row: usize,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<Self>, ImportError> {
        let prim = index.nth(row);
        for name in [
            "blendShapes.timeSamples",
            "blendShapes.connect",
            "blendShapeWeights.connect",
        ] {
            if prim.value(name).is_some_and(has_value) {
                ctx.recover(
                    "usd.skel_blend_shape_weights",
                    format!("unsupported {name} on {}", index.path(row)),
                    None,
                )?;
            }
        }
        let names = optional_array(prim, "blendShapes")?.unwrap_or_default();
        let track = Track::read(
            prim,
            "blendShapeWeights",
            "blendShapeWeights.timeSamples",
            (names.len(), "blendShapes"),
            ctx,
        )?;
        if names.is_empty() || (track.default.is_none() && track.samples.is_empty()) {
            return Ok(None);
        }
        let mut columns = budget.array(names.len(), "OpenUSD morph animation columns")?;
        for (column, name) in names.iter().enumerate() {
            checkpoint(column, ctx)?;
            columns.push((token(name)?, column));
        }
        columns.sort_unstable();
        ctx.check_cancelled()?;
        if columns.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(invalid(format_args!(
                "duplicate animation blendShapes token on {}",
                index.path(row)
            )));
        }
        let decode = |values: Array<'_, '_>, weights: &mut Vec<f32>| {
            for (column, value) in values.iter().enumerate() {
                checkpoint(column, ctx)?;
                let weight = scalar(value)? as f32;
                if !weight.is_finite() {
                    return Err(invalid(
                        "blendShapeWeights value exceeds the finite f32 range",
                    ));
                }
                weights.push(weight);
            }
            Ok::<_, ImportError>(())
        };
        let default = track
            .default
            .map(|values| {
                let mut weights = budget.array(names.len(), "OpenUSD authored morph defaults")?;
                decode(values, &mut weights)?;
                Ok::<_, ImportError>(weights)
            })
            .transpose()?;
        let sample_count = track
            .samples
            .len()
            .checked_mul(names.len())
            .ok_or_else(|| invalid("blend shape sample size overflows"))?;
        let mut times = budget.array(track.samples.len(), "OpenUSD authored morph time codes")?;
        let mut samples = budget.array(sample_count, "OpenUSD authored morph weight samples")?;
        for frame in track.samples {
            ctx.check_cancelled()?;
            times.push(frame.time);
            decode(frame.values, &mut samples)?;
        }
        Ok(Some(Self {
            columns,
            default,
            times,
            samples,
        }))
    }

    pub(super) fn apply<'name>(
        &self,
        mesh: &mut LogicalMesh,
        tokens: impl ExactSizeIterator<Item = &'name str>,
        instance: MeshInstanceId,
        timeline: &mut Timeline,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let width = tokens.len();
        let (mut mapped, _charge) = scratch(width, "OpenUSD morph animation remap", ctx)?;
        for (column, name) in tokens.enumerate() {
            checkpoint(column, ctx)?;
            let source = self
                .columns
                .binary_search_by(|&(token, _)| token.cmp(name))
                .ok()
                .map(|index| self.columns[index].1);
            mapped.push(source);
            if let Some((defaults, source)) = self.default.as_ref().zip(source) {
                mesh.default_morph_weights[column] = defaults[source];
            }
        }
        if self.times.is_empty() || !mapped.iter().any(Option::is_some) {
            return Ok(());
        }
        let sample_count = width
            .checked_mul(self.times.len())
            .ok_or_else(|| invalid("projected morph weight sample size overflows"))?;
        let mut values = budget.array(sample_count, "OpenUSD projected morph weights")?;
        let mut times = budget.array(self.times.len(), "OpenUSD projected morph time codes")?;
        for (&time, sample) in self
            .times
            .iter()
            .zip(self.samples.chunks_exact(self.columns.len()))
        {
            ctx.check_cancelled()?;
            times.push(time);
            for (column, source) in mapped.iter().enumerate() {
                checkpoint(column, ctx)?;
                values.push(source.map_or(0.0, |source| sample[source]));
            }
        }
        let channel = AnimationChannel::new(
            AnimationTarget::MeshInstanceMorphWeights(instance),
            AnimationInterpolation::Linear,
            times,
            AnimationValues::MorphWeights {
                target_count: width,
                values,
            },
        );
        timeline.add_channel(channel, budget)
    }
}

struct Samples<const N: usize> {
    times: Vec<f64>,
    values: Vec<[f32; N]>,
}

pub(super) struct Pose<'track, 'a, 'data> {
    pub(super) transform: AuthoredTransform64,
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
                    AnimationInterpolation::Linear,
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
                AnimationInterpolation::Slerp,
                samples.times,
                AnimationValues::Quat(samples.values),
            );
            timeline.add_channel(channel, budget)?;
        }
        Ok(())
    }
}

fn rest_trs(rest: DAffine3) -> Option<AuthoredTransform64> {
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
    let transform = AuthoredTransform64::Trs {
        translation: translation.to_array(),
        rotation: rotation.to_array(),
        scale: scale.to_array(),
    };
    transform.to_f32().is_valid().then_some(transform)
}

fn vector(value: Row<'_, '_>) -> Result<[f32; 3], ImportError> {
    Ok(vec3(tuple(value)?)?.to_array())
}

fn quaternion(value: Row<'_, '_>) -> Result<[f32; 4], ImportError> {
    Ok(orientation(value, false)?
        .to_array()
        .map(|value| value as f32))
}
