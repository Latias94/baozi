use std::{
    collections::{HashMap, HashSet},
    mem::size_of,
};

use baozi_core::{AnimationClip, Scene};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportErrorKind, try_reserve_set};

use crate::{
    copy_text, invalid, push, reserve_map,
    scene::{MorphPlacement, NodePlacement},
    xml::Document,
};

use self::{
    clips::Library,
    curve::Samplers,
    output::Groups,
    targets::{Addresses, Binding, Placements, Target},
};

mod clips;
mod curve;
mod output;
mod targets;
mod trs;

pub(crate) fn animated_nodes(
    doc: &Document<'_>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<HashSet<usize>, ImportError> {
    let library = Library::read(doc.root(), budget, ctx)?;
    let mut addresses = Addresses::new(doc);
    let mut seen = HashSet::new();
    let mut nodes = HashSet::new();
    for span in library.selected(ctx)? {
        for channel in &library.channels[span] {
            ctx.check_cancelled()?;
            let Some(address) = channel.attr("target") else {
                continue;
            };
            if !insert(&mut seen, address, budget)? {
                continue;
            }
            match addresses.target(address, budget, ctx) {
                Ok(Target::Node { owner, .. }) => {
                    insert(&mut nodes, owner.index(), budget)?;
                }
                Ok(Target::Morph { .. }) => {}
                Err(error) if matches!(error.kind(), ImportErrorKind::InvalidData { .. }) => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(nodes)
}

pub(crate) fn read<'a>(
    doc: &'a Document<'a>,
    nodes: &[NodePlacement<'a>],
    morphs: &[MorphPlacement<'a>],
    scene: &mut Scene,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let library = Library::read(doc.root(), budget, ctx)?;
    if library.channels.is_empty() {
        return Ok(());
    }
    let placements = Placements::new(doc, nodes, morphs, budget, ctx)?;
    let mut addresses = Addresses::new(doc);
    let mut samplers = Samplers::new(doc);
    let mut bindings: HashMap<&str, Result<Vec<Binding>, ImportError>> = HashMap::new();
    for clip in library.clips {
        ctx.check_cancelled()?;
        let mut minimum = 0.0_f64;
        let mut maximum = f64::NEG_INFINITY;
        let mut groups = Groups::default();
        for span in clip.channels {
            for channel in &library.channels[span] {
                ctx.check_cancelled()?;
                let Some(address) = channel.attr("target") else {
                    ctx.recover(
                        "collada.animation_target",
                        "animation channel requires a target",
                        None,
                    )?;
                    continue;
                };
                if !bindings.contains_key(address) {
                    let result = addresses
                        .target(address, budget, ctx)
                        .and_then(|target| placements.bind(&target, ctx));
                    reserve_map(
                        &mut bindings,
                        budget,
                        "COLLADA resolved animation addresses",
                    )?;
                    bindings.insert(address, result);
                }
                let bindings = match &bindings[address] {
                    Ok(bindings) if bindings.is_empty() => continue,
                    Ok(bindings) => bindings,
                    Err(error) => {
                        recover(ctx, "collada.animation_target", address, error.clone())?;
                        continue;
                    }
                };
                let sampler = channel
                    .attr("source")
                    .ok_or_else(|| invalid("animation channel requires a source sampler"))
                    .and_then(|url| samplers.lookup(url, budget, ctx));
                let sampler = match sampler {
                    Ok(sampler) => sampler,
                    Err(error) => {
                        recover(ctx, "collada.animation_curve", address, error)?;
                        continue;
                    }
                };
                let curve = &samplers.curves[sampler];
                minimum = minimum.min(curve.times[0]);
                maximum = maximum.max(curve.times[curve.times.len() - 1]);
                for &binding in bindings {
                    ctx.check_cancelled()?;
                    if let Err(error) =
                        groups.add(scene, binding, sampler, curve.width, budget, ctx)
                    {
                        recover(ctx, "collada.animation_target", address, error)?;
                    }
                }
            }
        }
        let start = clip.start.unwrap_or(minimum);
        let end = clip.end.unwrap_or(maximum.max(start));
        let duration = clips::duration(start, end)?;
        let channels = groups.emit(scene, &samplers, start, end, budget, ctx)?;
        if !channels.is_empty() {
            let mut clip_out = AnimationClip::new(duration, channels);
            clip_out.name = clip.name.map(|name| copy_text(name, ctx)).transpose()?;
            push(&mut scene.animations, clip_out, ctx)?;
        }
    }
    Ok(())
}

fn recover(
    ctx: &mut ImportContext<'_>,
    code: &'static str,
    target: impl std::fmt::Display,
    error: ImportError,
) -> Result<(), ImportError> {
    if matches!(error.kind(), ImportErrorKind::InvalidData { .. }) {
        ctx.recover(
            code,
            format!("COLLADA animation target {target}: {error}"),
            None,
        )
    } else {
        Err(error)
    }
}

fn insert<T: Eq + std::hash::Hash>(
    set: &mut HashSet<T>,
    value: T,
    budget: &DecodeBudget,
) -> Result<bool, ImportError> {
    if set.contains(&value) {
        return Ok(false);
    }
    if set.len() == set.capacity() {
        let growth = set.capacity().max(4);
        budget.charge_arrays(&[(growth, 2 * (size_of::<T>() + 1))])?;
        try_reserve_set(set, growth, "COLLADA animation target set")?;
    }
    Ok(set.insert(value))
}
