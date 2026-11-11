//! Ordered clip/channel traversal over the actual row tables.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnimationCursorPhase {
    Clips,
    Channels,
}

#[must_use = "the animation cursor must be consumed or deliberately discarded"]
pub(in crate::canonical_scene::store) struct NodeSceneAnimationCursor<'scene> {
    tables: NodeSceneAnimationTables<'scene>,
    phase: AnimationCursorPhase,
    next_clip: usize,
    next_channel: usize,
}

impl<'scene> NodeSceneAnimationCursor<'scene> {
    pub(super) fn new(tables: NodeSceneAnimationTables<'scene>) -> Self {
        Self {
            tables,
            phase: AnimationCursorPhase::Clips,
            next_clip: 0,
            next_channel: 0,
        }
    }

    pub(in crate::canonical_scene::store) fn clip_count(&self) -> usize {
        self.tables.storage.clips.len()
    }

    pub(in crate::canonical_scene::store) fn channel_count(&self) -> usize {
        self.tables.storage.channels.len()
    }

    pub(in crate::canonical_scene::store) fn next_clip(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneAnimationClip<'scene>>> {
        if self.phase != AnimationCursorPhase::Clips {
            return Err(invariant(
                "animation cursor cannot return to the clip phase",
            ));
        }
        if self.next_clip == self.clip_count() {
            return Ok(None);
        }
        let view = self.tables.clip_at(self.next_clip)?;
        self.next_clip += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_channel(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneAnimationChannel<'scene>>> {
        if self.next_clip != self.clip_count() {
            return Err(invariant(
                "animation clips must be exhausted before channels",
            ));
        }
        self.phase = AnimationCursorPhase::Channels;
        if self.next_channel == self.channel_count() {
            return Ok(None);
        }
        let view = self.tables.channel_at(self.next_channel)?;
        self.next_channel += 1;
        Ok(Some(view))
    }

    /// Every collection phase must have yielded all rows and their borrowed payload slices.
    pub(in crate::canonical_scene::store) fn finish(self) -> NodeSceneSemanticResult<()> {
        let storage = self.tables.storage;
        if self.next_clip != storage.clips.len() || self.next_channel != storage.channels.len() {
            return Err(invariant(
                "animation cursor ended before all tables were exhausted",
            ));
        }
        Ok(())
    }
}
