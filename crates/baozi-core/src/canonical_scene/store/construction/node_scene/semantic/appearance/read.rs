//! Checked range reads from accepted immutable appearance owners.

use super::*;

impl<'scene> NodeSceneAppearanceTables<'scene> {
    pub(in crate::canonical_scene::store) fn image_at(
        self,
        row: usize,
    ) -> NodeSceneSemanticResult<NodeSceneAppearanceImage<'scene>> {
        let image = self
            .rows
            .images
            .get(row)
            .ok_or_else(|| invariant("image row is outside its actual table"))?;
        record_row_read();
        let encoded_payload = borrow_range(image.payload, &self.payloads.image_bytes)?;
        let media_type = image
            .media_type
            .map(|range| borrow_text(range, &self.payloads.text))
            .transpose()?;
        Ok(NodeSceneAppearanceImage {
            source_index: row,
            encoded_payload,
            media_type,
        })
    }

    pub(in crate::canonical_scene::store) fn sampler_at(
        self,
        row: usize,
    ) -> NodeSceneSemanticResult<NodeSceneAppearanceSampler> {
        let sampler = self
            .rows
            .samplers
            .get(row)
            .ok_or_else(|| invariant("sampler row is outside its actual table"))?;
        record_row_read();
        Ok(NodeSceneAppearanceSampler {
            source_index: row,
            state: sampler.state,
            implicit_default: sampler.implicit_default,
        })
    }

    pub(in crate::canonical_scene::store) fn texture_at(
        self,
        row: usize,
    ) -> NodeSceneSemanticResult<NodeSceneAppearanceTexture> {
        let texture = self
            .rows
            .textures
            .get(row)
            .ok_or_else(|| invariant("texture row is outside its actual table"))?;
        record_row_read();
        let image = texture.image.0 as usize;
        let sampler = texture.sampler.0 as usize;
        if image >= self.rows.images.len() || sampler >= self.rows.samplers.len() {
            return Err(invariant(
                "validated texture target is outside image or sampler space",
            ));
        }
        Ok(NodeSceneAppearanceTexture {
            source_index: row,
            image,
            sampler,
        })
    }

    pub(in crate::canonical_scene::store) fn material_at(
        self,
        row: usize,
    ) -> NodeSceneSemanticResult<NodeSceneAppearanceMaterial<'scene>> {
        let stored = self
            .rows
            .materials
            .get(row)
            .ok_or_else(|| invariant("material row is outside its actual table"))?;
        record_row_read();
        borrow_range(stored.bindings, &self.rows.bindings)?;
        let name = stored
            .name
            .map(|range| borrow_text(range, &self.payloads.text))
            .transpose()?;
        Ok(NodeSceneAppearanceMaterial {
            source_index: row,
            stored,
            name,
            factor_offset: transcript_offset(row, MATERIAL_FACTOR_SCALARS)?,
        })
    }

    pub(in crate::canonical_scene::store) fn binding_at(
        self,
        row: usize,
    ) -> NodeSceneSemanticResult<NodeSceneAppearanceBinding<'scene>> {
        let stored = self
            .rows
            .bindings
            .get(row)
            .ok_or_else(|| invariant("binding row is outside its actual table"))?;
        record_row_read();
        if stored.texture.0 as usize >= self.rows.textures.len() {
            return Err(invariant(
                "validated binding target is outside texture space",
            ));
        }
        let source_key = stored
            .source_key
            .map(|range| borrow_text(range, &self.payloads.text))
            .transpose()?;
        Ok(NodeSceneAppearanceBinding {
            source_index: row,
            stored,
            source_key,
            semantic_offset: transcript_offset(row, BINDING_SEMANTIC_SCALARS)?,
        })
    }
}
