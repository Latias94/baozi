use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, MeshId,
    MeshInstanceId, Scene,
};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    invalid,
    scene::{Model, Models},
    tree::push,
};

use super::{
    TimeRange,
    connections::{Binding, Component, Effect, Layer, Target},
    rotation::Rotation,
    signal::{Shape, Signal, narrow, union},
};

type Bindings<'a, 'tree, 'src> = [Binding<'a, 'tree, 'src>];

pub(super) fn mesh_instances(
    scene: &Scene,
    morphs: &[crate::deform::MorphBinding],
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
) -> Result<Vec<(MeshId, MeshInstanceId)>, ImportError> {
    if morphs.is_empty() {
        return Ok(Vec::new());
    }
    let mut instances = budget.array(scene.mesh_instances.len(), "FBX animation mesh instances")?;
    for (id, instance) in scene.mesh_instances_iter() {
        context.check_cancelled()?;
        if !scene[instance.mesh].morph_targets.is_empty() {
            instances.push((instance.mesh, id));
        }
    }
    instances.sort_unstable();
    context.check_cancelled()?;
    Ok(instances)
}

pub(super) struct Projection<'a, 'io> {
    range: TimeRange,
    layers: &'a [Layer],
    budget: &'a DecodeBudget,
    context: &'a mut ImportContext<'io>,
    pub(super) channels: Vec<AnimationChannel>,
}

struct Timeline {
    ticks: Vec<i64>,
    times: Vec<f64>,
}

impl<'a, 'io> Projection<'a, 'io> {
    pub(super) fn new(
        layers: &'a [Layer],
        range: TimeRange,
        budget: &'a DecodeBudget,
        context: &'a mut ImportContext<'io>,
        channels: Vec<AnimationChannel>,
    ) -> Self {
        Self {
            range,
            layers,
            budget,
            context,
            channels,
        }
    }

    pub(super) fn nodes(
        &mut self,
        scene: &mut Scene,
        models: &mut Models,
        mut bindings: &Bindings<'_, '_, '_>,
    ) -> Result<(), ImportError> {
        while let Some(first) = bindings.first() {
            self.context.check_cancelled()?;
            let Target::Node(source, component) = first.target else {
                return Err(invalid("expected a model animation binding"));
            };
            let len = bindings.partition_point(|binding| binding.target == first.target);
            let model = models
                .get_mut(source)
                .ok_or_else(|| invalid("missing animated model projection"))?;
            self.node(scene, model, component, &bindings[..len])?;
            bindings = &bindings[len..];
        }
        Ok(())
    }

    pub(super) fn morphs(
        &mut self,
        scene: &Scene,
        instances: &[(MeshId, MeshInstanceId)],
        mut bindings: &Bindings<'_, '_, '_>,
    ) -> Result<(), ImportError> {
        while let Some(first) = bindings.first() {
            self.context.check_cancelled()?;
            let Target::Morph(mesh, _) = first.target else {
                return Err(invalid("expected a morph animation binding"));
            };
            let len = bindings.partition_point(
                |binding| matches!(binding.target, Target::Morph(target, _) if target == mesh),
            );
            let first = instances.partition_point(|(id, _)| *id < mesh);
            let count = instances[first..].partition_point(|(id, _)| *id == mesh);
            for &(_, id) in &instances[first..first + count] {
                self.context.check_cancelled()?;
                self.morph(scene, id, &bindings[..len])?;
            }
            bindings = &bindings[len..];
        }
        Ok(())
    }

    fn node(
        &mut self,
        scene: &mut Scene,
        model: &mut Model,
        component: Component,
        bindings: &Bindings<'_, '_, '_>,
    ) -> Result<(), ImportError> {
        let (index, authored) = match component {
            Component::Translation => (0, model.transform.translation),
            Component::Rotation => (1, model.transform.rotation_degrees),
            Component::Scale => (2, model.transform.scale),
        };
        let properties = [["d|X", "X"], ["d|Y", "Y"], ["d|Z", "Z"]];
        let defaults = authored.to_array().map(f64::from);
        let Some(bindings) = self.active_bindings(bindings)? else {
            return Ok(());
        };
        let mut signals = defaults.map(Signal::Constant);
        for (lane, signal) in signals.iter_mut().enumerate() {
            let Some(next) = self.lane(bindings, lane, &properties[lane], defaults[lane])? else {
                return Ok(());
            };
            *signal = next;
        }
        if signals
            .iter()
            .zip(defaults)
            .all(|(signal, value)| signal.unchanged(value))
        {
            return Ok(());
        }
        let interpolation = match self.shape(&signals)? {
            Ok(mode) => mode,
            Err(reason) => return self.loss(bindings[0].target, reason),
        };
        let Some(Timeline { ticks, times }) = self.timeline(&signals, bindings[0].target)? else {
            return Ok(());
        };
        model.animate(component, scene, self.context)?;
        let node = model.targets[index];
        if component == Component::Rotation {
            let rotation = Rotation {
                node,
                order: model.transform.order,
                signals: &signals,
                ticks: &ticks,
                times: &times,
                range: self.range,
            };
            if let Some(channel) = rotation.channel(interpolation, self.budget, self.context)? {
                return push(&mut self.channels, channel, self.context);
            }
        }
        let target = match component {
            Component::Translation => AnimationTarget::NodeTranslation(node),
            Component::Rotation => AnimationTarget::NodeEulerRotation {
                node,
                order: model.transform.order,
            },
            Component::Scale => AnimationTarget::NodeScale(node),
        };
        let offset = if component == Component::Translation {
            model.translation_offset
        } else {
            [0.0; 3]
        };
        let stride = stride(interpolation);
        let mut rows = self.budget.array(
            product(ticks.len(), stride)?,
            "FBX animation vector samples",
        )?;
        for tick in ticks {
            self.context.check_cancelled()?;
            let [x, y, z] = signals
                .each_ref()
                .map(|signal| signal.at(tick, self.range).rows(interpolation).0);
            for (row, x) in x.into_iter().take(stride).enumerate() {
                let [dx, dy, dz] = if stride == 1 || row == 1 {
                    offset
                } else {
                    [0.0; 3]
                };
                let [x, y, z] = [x + dx, y[row] + dy, z[row] + dz].map(|value| {
                    narrow(if component == Component::Rotation {
                        value.to_radians()
                    } else {
                        value
                    })
                });
                rows.push([x?, y?, z?]);
            }
        }
        let channel =
            AnimationChannel::new(target, interpolation, times, AnimationValues::Vec3(rows));
        push(&mut self.channels, channel, self.context)
    }

    fn morph(
        &mut self,
        scene: &Scene,
        instance_id: MeshInstanceId,
        bindings: &Bindings<'_, '_, '_>,
    ) -> Result<(), ImportError> {
        let instance = &scene[instance_id];
        let mesh = &scene[instance.mesh];
        let weights = instance
            .morph_weights
            .as_deref()
            .unwrap_or(&mesh.default_morph_weights);
        let mut signals = self
            .budget
            .array(weights.len(), "FBX morph animation lanes")?;
        for &weight in weights {
            self.context.check_cancelled()?;
            signals.push(Signal::Constant(f64::from(weight) * 100.0));
        }
        let mut animated = self.budget.array(
            bindings.len().min(weights.len()),
            "FBX animated morph lanes",
        )?;
        for entries in bindings.chunk_by(|a, b| a.target == b.target) {
            self.context.check_cancelled()?;
            let Target::Morph(_, target_index) = entries[0].target else {
                continue;
            };
            let index = target_index as usize;
            let default = weights
                .get(index)
                .copied()
                .map(|value| f64::from(value) * 100.0)
                .ok_or_else(|| invalid("morph animation target index is outside the mesh"))?;
            let Some(active) = self.active_bindings(entries)? else {
                continue;
            };
            let Some(signal) = self.lane(
                active,
                0,
                &["d|DeformPercent", "DeformPercent", "d|X", "X", "d"],
                default,
            )?
            else {
                continue;
            };
            if signal.unchanged(default) {
                continue;
            }
            let mode = match self.shape([&signal])? {
                Ok(mode) => mode,
                Err(reason) => {
                    self.loss(entries[0].target, reason)?;
                    continue;
                }
            };
            signals[index] = signal;
            animated.push((index, mode));
        }
        if animated.is_empty() {
            return Ok(());
        }
        match self.shape(&signals)? {
            Ok(interpolation) => {
                let target_count = weights.len();
                let Some(Timeline { ticks, times }) =
                    self.timeline(&signals, bindings[0].target)?
                else {
                    return Ok(());
                };
                let stride = stride(interpolation);
                let mut values = self.budget.array(
                    product(product(ticks.len(), stride)?, target_count)?,
                    "FBX grouped morph animation samples",
                )?;
                for tick in ticks {
                    let start = values.len();
                    values.resize(start + stride * target_count, 0.0);
                    for (lane, signal) in signals.iter().enumerate() {
                        self.context.check_cancelled()?;
                        let (rows, _) = signal.at(tick, self.range).rows(interpolation);
                        for row in 0..stride {
                            values[start + row * target_count + lane] = narrow(rows[row] * 0.01)?;
                        }
                    }
                }
                let target = AnimationTarget::MeshInstanceMorphWeights(instance_id);
                let channel = AnimationChannel::new(
                    target,
                    interpolation,
                    times,
                    AnimationValues::MorphWeights {
                        target_count,
                        values,
                    },
                );
                push(&mut self.channels, channel, self.context)
            }
            Err(_) => {
                // Each weight can still be exact when the mesh has both smooth and stepped lanes.
                for (index, interpolation) in animated {
                    let signal = &signals[index];
                    let target_index = index as u32;
                    let Some(Timeline { ticks, times }) =
                        self.timeline([signal], Target::Morph(instance.mesh, target_index))?
                    else {
                        continue;
                    };
                    let mut values = self.budget.array(
                        product(ticks.len(), stride(interpolation))?,
                        "FBX sparse morph animation samples",
                    )?;
                    for tick in ticks {
                        self.context.check_cancelled()?;
                        let (rows, count) = signal.at(tick, self.range).rows(interpolation);
                        for &row in &rows[..count] {
                            values.push(narrow(row * 0.01)?);
                        }
                    }
                    let target = AnimationTarget::SparseMorphWeight {
                        instance: instance_id,
                        target_index,
                    };
                    let channel = AnimationChannel::new(
                        target,
                        interpolation,
                        times,
                        AnimationValues::Scalar(values),
                    );
                    push(&mut self.channels, channel, self.context)?;
                }
                Ok(())
            }
        }
    }

    fn active_bindings<'b, 'curve, 'tree, 'src>(
        &mut self,
        bindings: &'b Bindings<'curve, 'tree, 'src>,
    ) -> Result<Option<&'b Bindings<'curve, 'tree, 'src>>, ImportError> {
        let replacement = bindings
            .iter()
            .rfind(|entry| matches!(self.effect(entry), Effect::Replace))
            .map_or(0, |last| {
                bindings.partition_point(|entry| entry.layer < last.layer)
            });
        let bindings = &bindings[replacement..];
        if bindings
            .windows(2)
            .any(|pair| pair[0].layer == pair[1].layer)
        {
            self.loss(
                bindings[0].target,
                "more than one curve node in the same layer",
            )?;
            return Ok(None);
        }
        Ok(Some(bindings))
    }

    fn effect(&self, binding: &Binding<'_, '_, '_>) -> Effect {
        self.layers[binding.layer].effect(binding.layer, binding.target)
    }

    fn lane(
        &mut self,
        bindings: &Bindings<'_, '_, '_>,
        lane: usize,
        property_names: &[&str],
        authored: f64,
    ) -> Result<Option<Signal>, ImportError> {
        let mut signal = Signal::Constant(authored);
        for binding in bindings {
            self.context.check_cancelled()?;
            let effect = self.effect(binding);
            let default = match effect {
                Effect::Skip => continue,
                Effect::Unsupported(reason) => {
                    self.loss(binding.target, reason)?;
                    return Ok(None);
                }
                Effect::Affine([1.0, _]) => 0.0,
                _ => authored,
            };
            let curve = binding.curves[lane];
            if let Some(curve) = curve
                && let Some(reason) = curve.unsupported(self.range, self.context)?
            {
                self.loss(binding.target, reason)?;
                return Ok(None);
            }
            let default = binding.props.number_any(property_names)?.unwrap_or(default);
            let layer = Signal::read(curve, default, self.range, self.budget, self.context)?;
            signal = if let Effect::Affine(weights) = effect {
                signal.blend(layer, weights, self.range, self.budget, self.context)?
            } else {
                layer
            };
        }
        Ok(Some(signal))
    }

    fn shape<'s>(
        &mut self,
        signals: impl IntoIterator<Item = &'s Signal>,
    ) -> Result<Result<AnimationInterpolation, &'static str>, ImportError> {
        let mut shape = Shape::default();
        for signal in signals {
            shape.include(signal, self.context)?;
        }
        Ok(shape.interpolation())
    }

    fn timeline<'s>(
        &mut self,
        signals: impl IntoIterator<Item = &'s Signal> + Clone,
        target: Target,
    ) -> Result<Option<Timeline>, ImportError> {
        let ticks = union(signals, self.range, self.budget, self.context)?;
        let mut times = self.budget.array(ticks.len(), "FBX animation timestamps")?;
        for &tick in &ticks {
            self.context.check_cancelled()?;
            let time = self.range.seconds(self.range.start, tick);
            if times.last().is_some_and(|last| *last >= time) {
                self.loss(target, "relative timestamps collide at f64 precision")?;
                return Ok(None);
            }
            times.push(time);
        }
        Ok(Some(Timeline { ticks, times }))
    }

    fn loss(&mut self, target: Target, reason: &str) -> Result<(), ImportError> {
        self.context.recover(
            "fbx.animation_channel",
            format!("FBX animation {target:?}: {reason}; omitted channel"),
            None,
        )
    }
}

fn stride(interpolation: AnimationInterpolation) -> usize {
    if interpolation == AnimationInterpolation::CubicSpline {
        3
    } else {
        1
    }
}

fn product(a: usize, b: usize) -> Result<usize, ImportError> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("animation sample count overflow"))
}
