use baozi_core::{AnimationChannel, AnimationClip, Scene};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{copy_string, deform::MorphBinding, scene::Models, tree::push};

mod connections;
mod curve;
mod output;
mod rotation;
mod signal;

pub(crate) use connections::{Component, Source};

use connections::{Binding, BoundStack, Layer, MorphSource};
use output::Projection;

pub(crate) struct PreparedStack<'a, 'tree, 'src> {
    id: i64,
    name: Option<&'tree str>,
    range: TimeRange,
    channels: Vec<AnimationChannel>,
    layers: Option<Vec<Layer>>,
    morphs: Vec<Binding<'a, 'tree, 'src, MorphSource>>,
    pending_layer_warning: bool,
}

impl<'a, 'tree, 'src> Source<'a, 'tree, 'src> {
    pub(crate) fn prepare<'b>(
        &'b self,
        models: &mut Models,
        scene: &mut Scene,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Vec<PreparedStack<'b, 'tree, 'src>>, ImportError> {
        let mut stacks = Vec::new();
        for stack in self.stacks() {
            context.check_cancelled()?;
            let BoundStack {
                layers,
                nodes,
                morphs,
                range,
                layer_switches,
            } = self.bind(stack, models, context)?;
            let mut channels = Vec::new();
            if layer_switches {
                if !nodes.is_empty() {
                    recover_layer_switches(stack.id, context)?;
                }
            } else {
                // Only emitted transform channels affect pivot and inheritance projection.
                let mut projection = Projection::new(&layers, range, budget, context, channels);
                projection.nodes(scene, models, &nodes)?;
                channels = projection.channels;
            }
            if !channels.is_empty() || !morphs.is_empty() {
                push(
                    &mut stacks,
                    PreparedStack {
                        id: stack.id,
                        name: stack.name(),
                        range,
                        channels,
                        layers: (!layer_switches && !morphs.is_empty()).then_some(layers),
                        morphs,
                        pending_layer_warning: layer_switches && nodes.is_empty(),
                    },
                    context,
                )?;
            }
        }
        Ok(stacks)
    }
}

pub(crate) fn finish(
    stacks: Vec<PreparedStack<'_, '_, '_>>,
    morphs: &[MorphBinding],
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let (by_source, instances) = if stacks.iter().any(|stack| !stack.morphs.is_empty()) {
        let mut by_source = budget.array(morphs.len(), "FBX animation morph bindings")?;
        by_source.extend(morphs);
        by_source.sort_unstable_by_key(|binding| binding.source);
        context.check_cancelled()?;
        (
            by_source,
            output::mesh_instances(scene, morphs, budget, context)?,
        )
    } else {
        (Vec::new(), Vec::new())
    };
    for stack in stacks {
        context.check_cancelled()?;
        let mut channels = stack.channels;
        let bindings = connections::bind_morphs(stack.morphs, &by_source, context)?;
        if !bindings.is_empty() {
            if let Some(layers) = stack.layers {
                let mut projection =
                    Projection::new(&layers, stack.range, budget, context, channels);
                projection.morphs(scene, &instances, &bindings)?;
                channels = projection.channels;
            } else if stack.pending_layer_warning {
                recover_layer_switches(stack.id, context)?;
            }
        }
        if channels.is_empty() {
            continue;
        }
        let range = stack.range;
        let mut clip = AnimationClip::new(range.seconds(range.start, range.end), channels);
        clip.name = stack
            .name
            .map(|name| copy_string(name, context))
            .transpose()?;
        push(&mut scene.animations, clip, context)?;
    }
    Ok(())
}

fn recover_layer_switches(id: i64, context: &mut ImportContext<'_>) -> Result<(), ImportError> {
    context.recover(
        "fbx.animation_layer",
        format!("FBX animation stack {id} uses muted or solo layers; omitted its channels"),
        None,
    )
}

#[derive(Clone, Copy)]
struct TimeRange {
    start: i64,
    end: i64,
    ticks_per_second: f64,
}

impl TimeRange {
    fn seconds(self, start: i64, end: i64) -> f64 {
        seconds_between(start, end, self.ticks_per_second)
    }
}

fn seconds_between(start: i64, end: i64, ticks_per_second: f64) -> f64 {
    // Subtract ticks before converting so clips far from zero retain their relative precision.
    (i128::from(end) - i128::from(start)) as f64 / ticks_per_second
}
