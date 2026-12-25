use std::{borrow::Cow, collections::HashMap};

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationExtrapolation, AnimationInterpolation,
    AnimationTarget, AnimationValues, AuthoredTransform, AuthoredTransform64, MeshInstanceId,
    NodeId, Quat, Scene,
};

use baozi_export::{ExportContext, ExportError};
use glam::DMat4;

use super::{
    layer::{Field, Layer, Prim, Value},
    project::{matrix, xform_order},
};

const TRS_XFORM_OPS: [&str; 3] = ["xformOp:translate", "xformOp:orient", "xformOp:scale"];

#[derive(Default)]
pub(super) struct Motion<'a> {
    nodes: HashMap<NodeId, NodeMotion<'a>>,
    morphs: HashMap<MeshInstanceId, Vec<Curve<'a>>>,
}

#[derive(Default)]
pub(super) struct NodeMotion<'a> {
    curves: [Option<Cow<'a, AnimationChannel>>; 3],
}

#[derive(Clone, Copy)]
struct Curve<'a>(&'a AnimationChannel);

pub(super) struct Trs {
    pub(super) translation: [f32; 3],
    pub(super) rotation: [f32; 4],
    pub(super) scale: [f32; 3],
}

impl Motion<'_> {
    pub(super) fn new<'a>(
        scene: &'a Scene,
        layer: &mut Layer,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Motion<'a>, ExportError> {
        let mut result = Motion::default();
        let Some(clip) = select_clip(scene, ctx)? else {
            return Ok(result);
        };
        if !clip.metadata.is_empty() || clip.channels.is_empty() {
            ctx.warn_loss(
                "usd.animation_metadata",
                "clip metadata and empty clips are not retained",
            )?;
        }
        if !clip.markers.is_empty() {
            ctx.warn_loss(
                "usd.animation_markers",
                "OpenUSD export omits animation clip markers",
            )?;
        }
        for channel in &clip.channels {
            ctx.check_cancelled()?;
            let node_channel =
                if matches!(channel.target, AnimationTarget::NodeEulerRotation { .. }) {
                    let Some(rotation) = baozi_export::util::lower_euler_rotation(
                        channel,
                        ctx,
                        "usd.animation_euler",
                    )?
                    else {
                        ctx.warn_loss(
                            "usd.animation_target",
                            "OpenUSD omits unsupported Euler rotation curves",
                        )?;
                        continue;
                    };
                    Cow::Owned(rotation)
                } else {
                    Cow::Borrowed(channel)
                };
            let target = match node_channel.target {
                AnimationTarget::NodeTranslation(id) => (id, 0),
                AnimationTarget::NodeRotation(id) => (id, 1),
                AnimationTarget::NodeScale(id) => (id, 2),
                AnimationTarget::MeshInstanceMorphWeights(id)
                | AnimationTarget::SparseMorphWeight { instance: id, .. } => {
                    diagnose_curve(channel, ctx)?;
                    result.morphs.entry(id).or_default().push(Curve(channel));
                    continue;
                }
                _ => {
                    ctx.warn_loss(
                        "usd.animation_target",
                        "OpenUSD export does not map this animation target to a schema property",
                    )?;
                    continue;
                }
            };
            diagnose_curve(&node_channel, ctx)?;
            result.nodes.entry(target.0).or_default().curves[target.1] = Some(node_channel);
        }
        if !result.nodes.is_empty() || !result.morphs.is_empty() {
            layer.metadata.extend([
                Field::new("timeCodesPerSecond", Value::Double(1.0)),
                Field::new("startTimeCode", Value::Double(0.0)),
                Field::new("endTimeCode", Value::Double(clip.duration)),
            ]);
            if let Some(name) = &clip.name {
                layer
                    .metadata
                    .push(Field::new("documentation", Value::String(name.clone())));
            }
        }
        Ok(result)
    }

    pub(super) fn node(
        &self,
        id: NodeId,
        transform: AuthoredTransform64,
        prim: &mut Prim,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let Some(tracks) = self.node_tracks(id) else {
            matrix(prim, DMat4::from_cols_array_2d(&transform.to_matrix_f64()));
            return Ok(());
        };
        tracks.write(transform, prim, TRS_XFORM_OPS, ctx)?;
        xform_order(prim, TRS_XFORM_OPS);
        Ok(())
    }

    pub(super) fn lifted_node(
        &self,
        scene: &Scene,
        id: NodeId,
        scope: LiftedTransform,
        prim: &mut Prim,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let mut ancestors = Vec::new();
        let (relative_to, joint_local, mut order) = match scope {
            LiftedTransform::Reset { joint_local } => {
                (None, joint_local, vec!["!resetXformStack!".into()])
            }
            LiftedTransform::Articulation { relative_to } => (relative_to, true, Vec::new()),
        };
        for id in std::iter::successors(Some(id), |&id| scene[id].parent)
            .take_while(|&id| Some(id) != relative_to)
        {
            ctx.check_cancelled()?;
            ancestors.push(id);
        }

        // Separate animated ops preserve each track's times and interpolation after lifting.
        let mut static_transform = DMat4::IDENTITY;
        for ancestor in ancestors.into_iter().rev() {
            ctx.check_cancelled()?;
            let transform = scene[ancestor].local_transform_f64();
            if joint_local && ancestor == id {
                // Keep the link's local ops distinct so a reader rebuilding the
                // constraint tree can reuse their curves without rebaking motion.
                append_static_transform(prim, &mut order, static_transform);
                if let Some(tracks) = self.node_tracks(id) {
                    let names = TRS_XFORM_OPS.map(|op| format!("{op}:baoziJointLocal"));
                    tracks.write(transform, prim, names.each_ref().map(String::as_str), ctx)?;
                    order.extend(names);
                } else {
                    let name = "xformOp:transform:baoziJointLocal";
                    prim.attribute(
                        name,
                        "matrix4d",
                        Value::Matrix(
                            DMat4::from_cols_array_2d(&transform.to_matrix_f64()).to_cols_array(),
                        ),
                    );
                    order.push(name.into());
                }
                static_transform = DMat4::IDENTITY;
            } else if let Some(tracks) = self.node_tracks(ancestor) {
                append_static_transform(prim, &mut order, static_transform);
                static_transform = DMat4::IDENTITY;
                let ops = TRS_XFORM_OPS.map(|op| format!("{op}:Node{}", ancestor.index()));
                tracks.write(transform, prim, ops.each_ref().map(String::as_str), ctx)?;
                order.extend(ops);
            } else {
                static_transform *= DMat4::from_cols_array_2d(&transform.to_matrix_f64());
            }
        }
        append_static_transform(prim, &mut order, static_transform);
        prim.uniform("xformOpOrder", "token[]", Value::Tokens(order));
        Ok(())
    }

    pub(super) fn node_tracks(&self, id: NodeId) -> Option<&NodeMotion<'_>> {
        self.nodes.get(&id)
    }

    pub(super) fn morph_timestamps(
        &self,
        instance: MeshInstanceId,
    ) -> impl Iterator<Item = &[f64]> {
        self.morphs
            .get(&instance)
            .into_iter()
            .flatten()
            .map(|curve| curve.0.timestamps.as_slice())
    }

    pub(super) fn sample_morphs(
        &self,
        instance: MeshInstanceId,
        time: f64,
        values: &mut [f32],
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let Some(curves) = self.morphs.get(&instance) else {
            return Ok(());
        };
        for (index, &curve) in curves.iter().enumerate() {
            check_row(index, ctx)?;
            match (&curve.0.target, &curve.0.values) {
                (
                    AnimationTarget::SparseMorphWeight { target_index, .. },
                    AnimationValues::Scalar(keys),
                ) => {
                    values[*target_index as usize] = curve.linear(time, |index| keys[index]);
                }
                (
                    _,
                    AnimationValues::MorphWeights {
                        target_count,
                        values: keys,
                    },
                ) => {
                    let (from, to, factor) = curve.bracket(time);
                    for (lane, value) in values.iter_mut().enumerate() {
                        check_row(lane, ctx)?;
                        *value = interpolate(
                            keys[from * target_count + lane],
                            keys[to * target_count + lane],
                            factor,
                        );
                    }
                }
                _ => {
                    return Err(ExportError::invalid_data(
                        "invalid OpenUSD morph animation values",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn select_clip<'a>(
    scene: &'a Scene,
    ctx: &mut ExportContext<'_>,
) -> Result<Option<&'a AnimationClip>, ExportError> {
    let Some(name) = ctx.animation_clip() else {
        if scene.animations.len() > 1 {
            ctx.warn_loss(
                "usd.animation_clips",
                "an OpenUSD layer carries one timeline; exporting only the first clip",
            )?;
        }
        return Ok(scene.animations.first());
    };
    let mut selected = None;
    for clip in &scene.animations {
        ctx.check_cancelled()?;
        if clip.name.as_deref() == Some(name) && selected.replace(clip).is_some() {
            return Err(ExportError::invalid_data(format!(
                "OpenUSD animation clip name {name:?} is ambiguous"
            )));
        }
    }
    let clip = selected.ok_or_else(|| {
        ExportError::invalid_data(format!("OpenUSD animation clip {name:?} was not found"))
    })?;
    if scene.animations.len() > 1 {
        ctx.warn_loss(
            "usd.multiple_animations",
            format!(
                "an OpenUSD layer carries one timeline, so this export includes only clip {name:?}"
            ),
        )?;
    }
    Ok(Some(clip))
}

pub(super) enum LiftedTransform {
    Reset { joint_local: bool },
    Articulation { relative_to: Option<NodeId> },
}

fn append_static_transform(prim: &mut Prim, order: &mut Vec<String>, transform: DMat4) {
    if transform != DMat4::IDENTITY {
        let name = if order.len() == 1 {
            "xformOp:transform".into()
        } else {
            format!("xformOp:transform:part{}", order.len())
        };
        prim.attribute(&name, "matrix4d", Value::Matrix(transform.to_cols_array()));
        order.push(name);
    }
}

fn diagnose_curve(
    channel: &AnimationChannel,
    ctx: &mut ExportContext<'_>,
) -> Result<(), ExportError> {
    if channel.timestamps.len() > 1
        && !matches!(
            channel.interpolation,
            AnimationInterpolation::Linear | AnimationInterpolation::Slerp
        )
    {
        ctx.warn_loss("usd.animation_interpolation", "the OpenUSD timeline uses linear or spherical interpolation, preserving key values only")?;
    }
    if channel.extrapolation != AnimationExtrapolation::Clamp {
        ctx.warn_loss(
            "usd.animation_extrapolation",
            "the OpenUSD timeline clamps interpolated attributes to their first and last keys",
        )?;
    }
    Ok(())
}

impl Trs {
    pub(super) fn from_transform(transform: AuthoredTransform) -> Result<Self, ExportError> {
        let AuthoredTransform::Trs {
            translation,
            rotation,
            scale,
        } = transform
        else {
            return Err(ExportError::invalid_data(
                "OpenUSD animation targets require an authored TRS",
            ));
        };
        Ok(Self {
            translation: translation.to_array(),
            rotation: quaternion(rotation),
            scale: scale.to_array(),
        })
    }
}

impl NodeMotion<'_> {
    fn write(
        &self,
        transform: AuthoredTransform64,
        prim: &mut Prim,
        order: [&str; 3],
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let AuthoredTransform64::Trs {
            translation,
            rotation,
            scale,
        } = transform
        else {
            return Err(ExportError::invalid_data(
                "OpenUSD animation targets require an authored TRS",
            ));
        };
        let [x, y, z, w] = rotation;
        let peak = rotation.into_iter().map(f64::abs).fold(0.0, f64::max);
        let rotation = glam::DQuat::from_xyzw(x / peak, y / peak, z / peak, w / peak).normalize();
        let [x, y, z, w] = rotation.to_array();
        let types = ["double3", "quatd", "double3"];
        for (slot, (name, type_name)) in order.into_iter().zip(types).enumerate() {
            let default = match slot {
                0 => Value::Vec3d(translation),
                1 => Value::Quatd([w, x, y, z]),
                _ => Value::Vec3d(scale),
            };
            let mut samples = Vec::new();
            if let Some(curve) = self.curve(slot) {
                reserve(&mut samples, curve.0.timestamps.len())?;
                for &time in &curve.0.timestamps {
                    ctx.check_cancelled()?;
                    let value = if slot == 1 {
                        Value::Quatd(curve.rotation(time).map(f64::from))
                    } else {
                        Value::Vec3d(curve.vector(time).map(f64::from))
                    };
                    samples.push((time, value));
                }
            }
            prim.sampled(name, type_name, default, samples);
        }
        Ok(())
    }

    fn curve(&self, lane: usize) -> Option<Curve<'_>> {
        self.curves[lane].as_deref().map(Curve)
    }

    pub(super) fn timestamps(&self, lane: usize) -> Option<&[f64]> {
        self.curves[lane]
            .as_deref()
            .map(|curve| curve.timestamps.as_slice())
    }

    pub(super) fn vector(&self, lane: usize, time: Option<f64>, rest: [f32; 3]) -> [f32; 3] {
        self.curve(lane)
            .zip(time)
            .map_or(rest, |(curve, time)| curve.vector(time))
    }

    pub(super) fn rotation(&self, time: Option<f64>, rest: [f32; 4]) -> [f32; 4] {
        self.curve(1)
            .zip(time)
            .map_or(rest, |(curve, time)| curve.rotation(time))
    }
}

impl Curve<'_> {
    fn bracket(self, time: f64) -> (usize, usize, f64) {
        let times = &self.0.timestamps;
        let upper = times.partition_point(|&key| key <= time);
        let first = upper.saturating_sub(1);
        let last = upper.min(times.len() - 1);
        let factor = if first == last {
            0.0
        } else {
            (time - times[first]) / (times[last] - times[first])
        };
        let stride = if matches!(
            self.0.interpolation,
            AnimationInterpolation::CubicSpline | AnimationInterpolation::Bezier
        ) {
            3
        } else {
            1
        };
        (
            first * stride + stride / 2,
            last * stride + stride / 2,
            factor,
        )
    }

    fn linear(self, time: f64, read: impl Fn(usize) -> f32) -> f32 {
        let (from, to, factor) = self.bracket(time);
        interpolate(read(from), read(to), factor)
    }

    fn vector(self, time: f64) -> [f32; 3] {
        let AnimationValues::Vec3(values) = &self.0.values else {
            unreachable!("validated vector channel")
        };
        let (from, to, factor) = self.bracket(time);
        std::array::from_fn(|lane| interpolate(values[from][lane], values[to][lane], factor))
    }

    fn rotation(self, time: f64) -> [f32; 4] {
        let AnimationValues::Quat(values) = &self.0.values else {
            unreachable!("validated quaternion channel")
        };
        let (from, to, factor) = self.bracket(time);
        quaternion(
            Quat::from_array(values[from]).slerp(Quat::from_array(values[to]), factor as f32),
        )
    }
}

fn interpolate(from: f32, to: f32, factor: f64) -> f32 {
    (f64::from(from) + (f64::from(to) - f64::from(from)) * factor) as f32
}

fn quaternion(rotation: Quat) -> [f32; 4] {
    let [x, y, z, real] = rotation.normalize_or_identity().to_array();
    [real, x, y, z]
}

pub(super) fn timestamps<'a>(
    sources: impl Iterator<Item = &'a [f64]>,
    ctx: &ExportContext<'_>,
) -> Result<Vec<f64>, ExportError> {
    let mut keys = Vec::new();
    for source in sources {
        ctx.check_cancelled()?;
        keys.try_reserve(source.len())
            .map_err(|_| animation_size())?;
        keys.extend_from_slice(source);
    }
    keys.sort_unstable_by(f64::total_cmp);
    keys.dedup();
    ctx.check_cancelled()?;
    Ok(keys)
}

pub(super) fn reserve<T>(buffer: &mut Vec<T>, extra: usize) -> Result<(), ExportError> {
    buffer
        .try_reserve_exact(extra)
        .map_err(|_| animation_size())
}

fn animation_size() -> ExportError {
    ExportError::invalid_data("OpenUSD animation exceeds the available output capacity")
}

pub(super) fn check_row(row: usize, ctx: &ExportContext<'_>) -> Result<(), ExportError> {
    if row.is_multiple_of(16384) {
        ctx.check_cancelled()?;
    }
    Ok(())
}
