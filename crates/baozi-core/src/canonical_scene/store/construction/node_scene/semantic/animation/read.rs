//! Constant-time row/range selection over the accepted immutable animation owner.

use super::*;

impl<'scene> NodeSceneAnimationTables<'scene> {
    pub(in crate::canonical_scene::store) fn clip_at(
        self,
        row: usize,
    ) -> NodeSceneSemanticResult<NodeSceneAnimationClip<'scene>> {
        let (storage, clip) = self
            .storage
            .and_then(|storage| storage.clips.get(row).map(|clip| (storage, clip)))
            .ok_or_else(|| invariant("animation clip is outside its actual table"))?;
        record_row_read();
        let channels = borrow_range(clip.channels, &storage.channels)?;
        let name = clip
            .name
            .map(|range| {
                range.get(&storage.names).ok_or_else(|| {
                    invariant("validated animation clip name range is unavailable or not UTF-8")
                })
            })
            .transpose()?;
        Ok(NodeSceneAnimationClip {
            name,
            source_index: clip.source_index as usize,
            duration: clip.duration,
            time_domain: clip.time_domain,
            channel_offset: clip.channels.start(),
            channel_count: channels.len(),
        })
    }

    pub(in crate::canonical_scene::store) fn channel_at(
        self,
        row: usize,
    ) -> NodeSceneSemanticResult<NodeSceneAnimationChannel<'scene>> {
        let (storage, channel) = self
            .storage
            .and_then(|storage| storage.channels.get(row).map(|channel| (storage, channel)))
            .ok_or_else(|| invariant("animation channel is outside its actual table"))?;
        record_row_read();
        let target = self.checked_target(channel.target)?;
        let curve_index = channel.curve as usize;
        let curve = storage
            .curves
            .get(curve_index)
            .ok_or_else(|| invariant("animation curve is outside its actual table"))?;
        let time_track_index = curve.time_track as usize;
        let time_track = *storage
            .time_tracks
            .get(time_track_index)
            .ok_or_else(|| invariant("animation time track is outside its actual table"))?;
        let times = borrow_range(time_track, &storage.times)?;
        let values = borrow_range(curve.values, &storage.values)?;
        let value_width = values
            .len()
            .checked_div(times.len())
            .ok_or_else(|| invariant("animation sample width has no key count"))?;
        let in_tangents = borrow_optional_range(curve.in_tangents, &storage.in_tangents)?;
        let out_tangents = borrow_optional_range(curve.out_tangents, &storage.out_tangents)?;
        Ok(NodeSceneAnimationChannel {
            source_index: channel.source_index as usize,
            target,
            curve_index,
            time_track_index,
            interpolation: curve.interpolation,
            pre_extrapolation: channel.pre_extrapolation,
            post_extrapolation: channel.post_extrapolation,
            value_width,
            times,
            values,
            in_tangents,
            out_tangents,
        })
    }

    fn checked_target(
        self,
        target: StoredAnimationTarget,
    ) -> NodeSceneSemanticResult<NodeSceneAnimationTarget> {
        match target {
            StoredAnimationTarget::NodeTranslation(node) => Ok(
                NodeSceneAnimationTarget::NodeTranslation(self.canonical_node(node)?),
            ),
            StoredAnimationTarget::NodeRotation(node) => Ok(
                NodeSceneAnimationTarget::NodeRotation(self.canonical_node(node)?),
            ),
            StoredAnimationTarget::NodeScale(node) => Ok(NodeSceneAnimationTarget::NodeScale(
                self.canonical_node(node)?,
            )),
            StoredAnimationTarget::MeshInstanceMorphWeights(instance) => {
                let index = instance.0 as usize;
                if index >= self.mesh_instance_count {
                    return Err(invariant(
                        "validated animation morph target is outside mesh-instance space",
                    ));
                }
                Ok(NodeSceneAnimationTarget::MeshInstanceMorphWeights(index))
            }
        }
    }

    fn canonical_node(self, node: StoredNodeIndex) -> NodeSceneSemanticResult<usize> {
        let index = node.0 as usize;
        if index == 0 || index > self.source_node_count {
            return Err(invariant(
                "validated animation target is outside canonical node space",
            ));
        }
        Ok(index)
    }
}
