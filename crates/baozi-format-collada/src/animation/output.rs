use std::collections::HashMap;

use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, AuthoredTransform,
    MeshInstanceId, NodeId, Scene,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    invalid, push, reserve_map,
    transform::{Kind, Transform},
};

use super::{
    curve::{Knot, Samplers, Shape},
    recover,
    targets::Binding,
    trs,
};

#[derive(Default)]
pub(super) struct Groups {
    groups: Vec<Group>,
    by_destination: HashMap<Destination, usize>,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum Destination {
    Node(NodeId),
    Morph(MeshInstanceId),
}

struct Group {
    destination: Destination,
    transform: Option<Transform>,
    lanes: Vec<Option<Lane>>,
    samplers: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Lane {
    sampler: usize,
    column: usize,
}

impl Groups {
    pub(super) fn add(
        &mut self,
        scene: &Scene,
        binding: Binding,
        sampler: usize,
        curve_width: usize,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let (destination, transform, selector, width) = match binding {
            Binding::Node(node, transform, selector) => (
                Destination::Node(node),
                Some(transform),
                selector,
                transform.kind.count(),
            ),
            Binding::Morph(instance, selector) => (
                Destination::Morph(instance),
                None,
                selector,
                morph_defaults(scene, instance)?.len(),
            ),
        };
        let (first, count) =
            selector.lanes(transform.map(|value| value.kind), width, curve_width)?;
        if !self.by_destination.contains_key(&destination) {
            let mut lanes = budget.array(width, "COLLADA animation destination lanes")?;
            lanes.resize(width, None);
            let index = self.groups.len();
            push(
                &mut self.groups,
                Group {
                    destination,
                    transform,
                    lanes,
                    samplers: Vec::new(),
                },
                ctx,
            )?;
            reserve_map(
                &mut self.by_destination,
                budget,
                "COLLADA animation destinations",
            )?;
            self.by_destination.insert(destination, index);
        }
        let group = &mut self.groups[self.by_destination[&destination]];
        let lanes = &mut group.lanes[first..first + count];
        if lanes.iter().any(Option::is_some) {
            return Err(invalid(
                "multiple channels animate the same property component in a clip",
            ));
        }
        push(&mut group.samplers, sampler, ctx)?;
        for (column, slot) in lanes.iter_mut().enumerate() {
            if column.is_multiple_of(1024) {
                ctx.check_cancelled()?;
            }
            *slot = Some(Lane { sampler, column });
        }
        Ok(())
    }

    pub(super) fn emit(
        self,
        scene: &mut Scene,
        samplers: &Samplers<'_>,
        start: f64,
        end: f64,
        budget: &DecodeBudget,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<AnimationChannel>, ImportError> {
        let mut channels = Vec::new();
        let mut shapes = HashMap::new();
        for group in self.groups {
            ctx.check_cancelled()?;
            let project = Projection {
                samplers,
                budget,
                ctx,
                range: [start, end],
            };
            let result = group
                .shape(&project, &mut shapes)
                .and_then(|shape| group.output(scene, &project, shape, &mut channels));
            if let Err(error) = result {
                let target = match group.destination {
                    Destination::Node(id) => format!("node {id}"),
                    Destination::Morph(id) => format!("mesh instance {id}"),
                };
                recover(ctx, "collada.animation_projection", target, error)?;
            }
        }
        Ok(channels)
    }
}

pub(super) struct Projection<'a, 'd, 'io> {
    pub(super) samplers: &'a Samplers<'d>,
    pub(super) budget: &'a DecodeBudget,
    pub(super) ctx: &'a ImportContext<'io>,
    pub(super) range: [f64; 2],
}

impl Projection<'_, '_, '_> {
    pub(super) fn times(&self, absolute: &[f64]) -> Result<Vec<f64>, ImportError> {
        let mut times = self
            .budget
            .array(absolute.len(), "COLLADA clip-local timestamps")?;
        for &time in absolute {
            self.ctx.check_cancelled()?;
            let at = time - self.range[0];
            if times.last().is_some_and(|&previous| at <= previous) {
                return Err(invalid(
                    "animation key times collapse after rebasing the clip",
                ));
            }
            times.push(at);
        }
        Ok(times)
    }
}

impl Group {
    fn shape(
        &self,
        project: &Projection<'_, '_, '_>,
        shapes: &mut HashMap<usize, Result<Shape, ImportError>>,
    ) -> Result<Shape, ImportError> {
        let [start, end] = project.range;
        let mut shape = Shape::Constant;
        for &id in &self.samplers {
            project.ctx.check_cancelled()?;
            if !shapes.contains_key(&id) {
                let result = project.samplers.curves[id].shape(start, end, project.ctx);
                reserve_map(shapes, project.budget, "COLLADA clip sampler shapes")?;
                shapes.insert(id, result);
            }
            shape = shape.merge(shapes[&id].clone()?)?;
        }
        Ok(shape)
    }

    fn output(
        &self,
        scene: &mut Scene,
        project: &Projection<'_, '_, '_>,
        shape: Shape,
        channels: &mut Vec<AnimationChannel>,
    ) -> Result<(), ImportError> {
        let times = self.timeline(project)?;
        let mode = match shape {
            Shape::Constant | Shape::Step => AnimationInterpolation::Step,
            Shape::Linear => AnimationInterpolation::Linear,
            Shape::Cubic => AnimationInterpolation::CubicSpline,
        };
        let channel = match self.destination {
            Destination::Morph(instance) => {
                let defaults = morph_defaults(scene, instance)?;
                let mut values = project.budget.array(
                    product(product(times.len(), stride(mode))?, defaults.len())?,
                    "COLLADA morph animation samples",
                )?;
                for &time in &times {
                    project.ctx.check_cancelled()?;
                    for index in 0..stride(mode) {
                        for (lane, &value) in defaults.iter().enumerate() {
                            if lane.is_multiple_of(1024) {
                                project.ctx.check_cancelled()?;
                            }
                            let knot = self.sample(lane, project, time, f64::from(value));
                            values.push(narrow(row(mode, knot, index, project.range, time))?);
                        }
                    }
                }
                AnimationChannel::new(
                    AnimationTarget::MeshInstanceMorphWeights(instance),
                    mode,
                    project.times(&times)?,
                    AnimationValues::MorphWeights {
                        target_count: defaults.len(),
                        values,
                    },
                )
            }
            Destination::Node(node) => {
                let authored = self
                    .transform
                    .expect("node animation has an authored transform");
                match authored.kind {
                    Kind::Translate | Kind::Scale => {
                        let (target, scale) = if authored.kind == Kind::Translate {
                            (
                                AnimationTarget::NodeTranslation(node),
                                authored.translation_scale,
                            )
                        } else {
                            (AnimationTarget::NodeScale(node), 1.0)
                        };
                        let mut values = project.budget.array(
                            product(times.len(), stride(mode))?,
                            "COLLADA vector animation samples",
                        )?;
                        for &time in &times {
                            project.ctx.check_cancelled()?;
                            let knots: [Knot; 3] = std::array::from_fn(|lane| {
                                self.sample(lane, project, time, authored.values[lane])
                            });
                            for index in 0..stride(mode) {
                                let [x, y, z] = knots.map(|knot| {
                                    narrow(row(mode, knot, index, project.range, time) * scale)
                                });
                                values.push([x?, y?, z?]);
                            }
                        }
                        AnimationChannel::new(
                            target,
                            mode,
                            project.times(&times)?,
                            AnimationValues::Vec3(values),
                        )
                    }
                    Kind::Rotate => {
                        trs::rotation(node, authored, shape, &times, project, |lane, time| {
                            self.sample(lane, project, time, authored.values[lane])
                        })?
                    }
                    Kind::Matrix => {
                        let [animated_translation_only, whole_sampler] = [
                            self.lanes
                                .iter()
                                .enumerate()
                                .all(|(lane, curve)| curve.is_none() || matches!(lane, 3 | 7 | 11)),
                            self.samplers.len() == 1 && self.lanes.iter().all(Option::is_some),
                        ];
                        let result = trs::matrix(
                            node,
                            authored,
                            shape,
                            &times,
                            project,
                            trs::MatrixSampler {
                                translation_only: animated_translation_only,
                                whole: whole_sampler
                                    .then(|| &project.samplers.curves[self.samplers[0]].times[..]),
                                at: |lane: usize, time| {
                                    self.sample(lane, project, time, authored.values[lane])
                                },
                            },
                        )?;
                        for channel in result.channels.into_iter().flatten() {
                            push(channels, channel, project.ctx)?;
                        }
                        scene[node].transform = result.rest;
                        return Ok(());
                    }
                    _ => return Err(invalid("unsupported animated transform kind")),
                }
            }
        };
        if let Destination::Node(node) = self.destination
            && !matches!(scene[node].transform, AuthoredTransform::Trs { .. })
        {
            return Err(invalid("animated node has no projected TRS transform"));
        }
        push(channels, channel, project.ctx)
    }

    fn timeline(&self, project: &Projection<'_, '_, '_>) -> Result<Vec<f64>, ImportError> {
        let [start, end] = project.range;
        let within = |id: usize| -> &[f64] {
            let times = &project.samplers.curves[id].times;
            let first = times.partition_point(|&time| time <= start);
            let count = times[first..].partition_point(|&time| time < end);
            &times[first..first + count]
        };
        let mut count = 1usize + usize::from(end > start);
        for &sampler in &self.samplers {
            project.ctx.check_cancelled()?;
            count = count
                .checked_add(within(sampler).len())
                .ok_or_else(|| invalid("animation timeline length overflow"))?;
        }
        let mut times = project.budget.array(count, "COLLADA animation timeline")?;
        times.push(start);
        if end > start {
            times.push(end);
            for &sampler in &self.samplers {
                for block in within(sampler).chunks(1024) {
                    project.ctx.check_cancelled()?;
                    times.extend_from_slice(block);
                }
            }
            times.sort_unstable_by(f64::total_cmp);
            times.dedup_by(|a, b| *a == *b);
            project.ctx.check_cancelled()?;
        }
        Ok(times)
    }

    fn sample(
        &self,
        lane: usize,
        project: &Projection<'_, '_, '_>,
        time: f64,
        default: f64,
    ) -> Knot {
        match self.lanes[lane] {
            Some(Lane { sampler, column }) => {
                project.samplers.curves[sampler].sample(&project.samplers.sources, time, column)
            }
            None => Knot {
                value: default,
                ..Knot::default()
            },
        }
    }
}

fn morph_defaults(scene: &Scene, id: MeshInstanceId) -> Result<&[f32], ImportError> {
    let instance = scene
        .mesh_instance(id)
        .ok_or_else(|| invalid("animation has no projected morph instance"))?;
    let mesh = &scene[instance.mesh];
    let weights = instance
        .morph_weights
        .as_deref()
        .unwrap_or(&mesh.default_morph_weights);
    if weights.is_empty() || weights.len() != mesh.morph_targets.len() {
        return Err(invalid(
            "animation morph instance does not provide weights for its morph targets",
        ));
    }
    Ok(weights)
}

pub(super) fn row(
    mode: AnimationInterpolation,
    knot: Knot,
    index: usize,
    range: [f64; 2],
    time: f64,
) -> f64 {
    match (mode, index) {
        (AnimationInterpolation::CubicSpline, 0) => {
            if time == range[0] {
                0.0
            } else {
                knot.incoming
            }
        }
        (AnimationInterpolation::CubicSpline, 2) => {
            if time == range[1] {
                0.0
            } else {
                knot.outgoing
            }
        }
        _ => knot.value,
    }
}

pub(super) fn stride(mode: AnimationInterpolation) -> usize {
    if mode == AnimationInterpolation::CubicSpline {
        3
    } else {
        1
    }
}

pub(super) fn product(a: usize, b: usize) -> Result<usize, ImportError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("animation sample count overflow"))
}

pub(super) fn narrow(value: f64) -> Result<f32, ImportError> {
    let value = value as f32;
    value
        .is_finite()
        .then_some(value)
        .ok_or_else(|| invalid("animation sample or tangent exceeds the finite f32 range"))
}
