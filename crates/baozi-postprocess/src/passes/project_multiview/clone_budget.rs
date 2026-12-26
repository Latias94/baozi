use super::budget::{Work, add, bytes};
use crate::{PostProcessError, passes::clone_bytes};
use baozi_core::{Material, MetadataMap};

pub(super) fn material(source: &Material, work: &Work<'_, '_>) -> Result<(), PostProcessError> {
    let mut total = source.name.as_ref().map_or(0, String::len);
    if let baozi_core::ShadingModel::Custom(name) = &source.shading_model {
        total = add(total, name.len())?;
    }
    // Account for the cloned old slots and space for replacement slots during reserve.
    let old_slots = source.bindings.len();
    let peak_slots = add(old_slots, add(old_slots, 3)?)?;
    total = add(total, bytes::<baozi_core::TextureBinding>(peak_slots)?)?;
    total = add(total, metadata(&source.metadata, work)?)?;
    work.charge(total)?.retain();
    Ok(())
}

pub(super) fn metadata(map: &MetadataMap, work: &Work<'_, '_>) -> Result<usize, PostProcessError> {
    clone_bytes::metadata(map, &|| work.step())
}
