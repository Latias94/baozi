//! Ordered table exhaustion and virtual source-key offsets in the snapshot phase order.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AppearanceCursorPhase {
    Images,
    Samplers,
    Textures,
    Materials,
    Bindings,
}

#[must_use = "the appearance cursor must be consumed or deliberately discarded"]
pub(in crate::canonical_scene::store) struct NodeSceneAppearanceCursor<'scene> {
    tables: NodeSceneAppearanceTables<'scene>,
    phase: AppearanceCursorPhase,
    next_image: usize,
    next_sampler: usize,
    next_texture: usize,
    next_material: usize,
    next_binding: usize,
    source_key_bytes: usize,
    last_source_key_offset: usize,
}

impl<'scene> NodeSceneAppearanceCursor<'scene> {
    pub(super) fn new(tables: NodeSceneAppearanceTables<'scene>) -> Self {
        Self {
            tables,
            phase: AppearanceCursorPhase::Images,
            next_image: 0,
            next_sampler: 0,
            next_texture: 0,
            next_material: 0,
            next_binding: 0,
            source_key_bytes: 0,
            last_source_key_offset: 0,
        }
    }

    pub(in crate::canonical_scene::store) fn image_count(&self) -> usize {
        self.tables.rows.images.len()
    }

    pub(in crate::canonical_scene::store) fn sampler_count(&self) -> usize {
        self.tables.rows.samplers.len()
    }

    pub(in crate::canonical_scene::store) fn texture_count(&self) -> usize {
        self.tables.rows.textures.len()
    }

    pub(in crate::canonical_scene::store) fn material_count(&self) -> usize {
        self.tables.rows.materials.len()
    }

    pub(in crate::canonical_scene::store) fn binding_count(&self) -> usize {
        self.tables.rows.bindings.len()
    }

    pub(in crate::canonical_scene::store) fn next_image(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneAppearanceImage<'scene>>> {
        self.enter_phase(AppearanceCursorPhase::Images)?;
        if self.next_image == self.image_count() {
            return Ok(None);
        }
        let view = self.tables.image_at(self.next_image)?;
        self.next_image += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_sampler(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneAppearanceSampler>> {
        self.enter_phase(AppearanceCursorPhase::Samplers)?;
        if self.next_sampler == self.sampler_count() {
            return Ok(None);
        }
        let view = self.tables.sampler_at(self.next_sampler)?;
        self.next_sampler += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_texture(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneAppearanceTexture>> {
        self.enter_phase(AppearanceCursorPhase::Textures)?;
        if self.next_texture == self.texture_count() {
            return Ok(None);
        }
        let view = self.tables.texture_at(self.next_texture)?;
        self.next_texture += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_material(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneAppearanceMaterial<'scene>>> {
        self.enter_phase(AppearanceCursorPhase::Materials)?;
        if self.next_material == self.material_count() {
            return Ok(None);
        }
        let view = self.tables.material_at(self.next_material)?;
        self.next_material += 1;
        Ok(Some(view))
    }

    pub(in crate::canonical_scene::store) fn next_binding(
        &mut self,
    ) -> NodeSceneSemanticResult<Option<NodeSceneAppearanceBinding<'scene>>> {
        self.enter_phase(AppearanceCursorPhase::Bindings)?;
        if self.next_binding == self.binding_count() {
            return Ok(None);
        }
        let view = self.tables.binding_at(self.next_binding)?;
        let next_offset = self
            .source_key_bytes
            .checked_add(view.source_key().map_or(0, str::len))
            .ok_or_else(|| invariant("appearance snapshot source-key offset overflows"))?;
        self.last_source_key_offset = self.source_key_bytes;
        self.source_key_bytes = next_offset;
        self.next_binding += 1;
        Ok(Some(view))
    }

    /// Offset of the most recently yielded binding in the snapshot's virtual source-key pool.
    /// This belongs to ordered traversal: absent keys retain the preceding byte offset without
    /// adding redundant offsets or section lengths to the actual stored rows.
    pub(in crate::canonical_scene::store) const fn source_key_offset(&self) -> usize {
        self.last_source_key_offset
    }

    pub(in crate::canonical_scene::store) fn finish(self) -> NodeSceneSemanticResult<()> {
        if self.next_image != self.image_count()
            || self.next_sampler != self.sampler_count()
            || self.next_texture != self.texture_count()
            || self.next_material != self.material_count()
            || self.next_binding != self.binding_count()
        {
            return Err(invariant(
                "appearance cursor ended before all tables were exhausted",
            ));
        }
        Ok(())
    }

    fn enter_phase(&mut self, target: AppearanceCursorPhase) -> NodeSceneSemanticResult<()> {
        if target < self.phase {
            return Err(invariant(
                "appearance cursor cannot return to an earlier table phase",
            ));
        }
        if (target >= AppearanceCursorPhase::Samplers && self.next_image != self.image_count())
            || (target >= AppearanceCursorPhase::Textures
                && self.next_sampler != self.sampler_count())
            || (target >= AppearanceCursorPhase::Materials
                && self.next_texture != self.texture_count())
            || (target >= AppearanceCursorPhase::Bindings
                && self.next_material != self.material_count())
        {
            return Err(invariant(
                "appearance collection phases must be exhausted in order",
            ));
        }
        self.phase = target;
        Ok(())
    }
}
