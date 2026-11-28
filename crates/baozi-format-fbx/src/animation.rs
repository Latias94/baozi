use baozi_core::{AnimationClip, Scene};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{copy_string, deform::MorphBinding, document::Document, scene::Models, tree::push};

mod connections;
mod curve;
mod output;
mod rotation;
mod signal;

pub(crate) fn read(
    doc: &Document<'_, '_>,
    models: &Models,
    morphs: &[MorphBinding],
    scene: &mut Scene,
    budget: &DecodeBudget,
    context: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let mut stacks = doc.objects("AnimationStack").peekable();
    if stacks.peek().is_none() {
        return Ok(());
    }
    let data = connections::Data::read(doc, morphs, budget, context)?;
    let instances = output::mesh_instances(scene, morphs, budget, context)?;
    for stack in stacks {
        context.check_cancelled()?;
        let bound = data.bind(stack, models, context)?;
        let channels = output::channels(scene, models, &instances, &bound, budget, context)?;
        if channels.is_empty() {
            continue;
        }
        let range = bound.range;
        let mut clip = AnimationClip::new(range.seconds(range.start, range.end), channels);
        clip.name = stack
            .name()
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
