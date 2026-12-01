use baozi_core::{AnimationChannel, AnimationClip, Scene};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{copy_string, deform::MorphBinding, scene::Models, tree::push};

mod connections;
mod curve;
mod layers;
mod output;
mod rotation;
mod signal;

pub(crate) use connections::{Component, Source};

use connections::{Binding, BoundStack, MorphSource};
use layers::Layer;
use output::Projection;

pub(crate) struct PreparedStack<'a, 'tree, 'src> {
    name: Option<&'tree str>,
    range: TimeRange,
    pub(crate) channels: Vec<AnimationChannel>,
    layers: Option<Vec<Layer>>,
    morphs: Vec<Binding<'a, 'tree, 'src, MorphSource>>,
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
            } = self.bind(stack, models, budget, context)?;
            // Only emitted transform channels affect pivot and inheritance projection.
            let mut projection = Projection::new(&layers, range, budget, context, Vec::new());
            projection.nodes(scene, models, &nodes)?;
            let channels = projection.channels;
            if !channels.is_empty() || !morphs.is_empty() {
                push(
                    &mut stacks,
                    PreparedStack {
                        name: stack.name(),
                        range,
                        channels,
                        layers: (!morphs.is_empty()).then_some(layers),
                        morphs,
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
        if !bindings.is_empty()
            && let Some(layers) = stack.layers
        {
            let mut projection = Projection::new(&layers, stack.range, budget, context, channels);
            projection.morphs(scene, &instances, &bindings)?;
            channels = projection.channels;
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
