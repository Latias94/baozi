use baozi_core::{AnimationClip, AnimationTarget, GltfAnimationPointer, MeshInstance, Scene};
use baozi_export::{ExportContext, ExportError};

use crate::ResourceIndices;

pub(crate) fn omit_collision_only_tracks(
    scene: &mut Scene,
    resources: &ResourceIndices,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    if !resources.has_collision_only_instances {
        return Ok(());
    }
    let clips = std::mem::take(&mut scene.animations);
    let mut retained = Vec::with_capacity(clips.len());
    for mut clip in clips {
        ctx.check_cancelled()?;
        if let Some(projection) =
            ClipProjection::select(&scene.mesh_instances, &clip, resources, ctx)?
        {
            if projection.omits_all(&clip) {
                continue;
            }
            let mut index = 0;
            clip.channels.retain(|_| {
                let keep = !projection.omits(index);
                index += 1;
                keep
            });
            clip.duration = projection.duration;
        }
        retained.push(clip);
    }
    scene.animations = retained;
    Ok(())
}

pub(super) struct ClipProjection {
    omitted: Vec<usize>,
    pub(super) duration: f64,
}

impl ClipProjection {
    pub(super) fn select(
        instances: &[MeshInstance],
        clip: &AnimationClip,
        resources: &ResourceIndices,
        ctx: &ExportContext<'_>,
    ) -> Result<Option<Self>, ExportError> {
        let mut omitted = Vec::new();
        let mut omitted_reaches_end = false;
        let mut last_retained_key = 0.0f64;
        for (index, channel) in clip.channels.iter().enumerate() {
            ctx.check_cancelled()?;
            let end = *channel.timestamps.last().expect("valid animation channel");
            let omit = match &channel.target {
                AnimationTarget::Pointer(path) => GltfAnimationPointer::parse(path)
                    .is_some_and(|pointer| resources.omits_material_pointer(pointer)),
                AnimationTarget::MeshInstanceMorphWeights(instance)
                | AnimationTarget::SparseMorphWeight { instance, .. } => {
                    !instances[instance.index()].collision_role.is_visual()
                }
                _ => false,
            };
            if omit {
                omitted.push(index);
                omitted_reaches_end |= end == clip.duration;
            } else {
                last_retained_key = last_retained_key.max(end);
            }
        }
        let max_marker_end = clip
            .markers
            .iter()
            .map(|marker| marker.time + marker.duration.unwrap_or(0.0))
            .fold(0.0_f64, f64::max);
        // If omitted tracks defined the clip end, the retained tracks and markers define it now.
        let duration = if omitted_reaches_end {
            last_retained_key.max(max_marker_end)
        } else {
            clip.duration
        };
        Ok((!omitted.is_empty()).then_some(Self { omitted, duration }))
    }

    pub(super) fn omits_all(&self, clip: &AnimationClip) -> bool {
        self.omitted.len() == clip.channels.len()
    }

    pub(super) fn omits(&self, index: usize) -> bool {
        self.omitted.binary_search(&index).is_ok()
    }
}
