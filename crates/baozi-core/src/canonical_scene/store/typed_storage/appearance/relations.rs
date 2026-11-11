//! Destination targets and complete material-local binding ownership over actual rows.

use crate::appearance::MaterialTextureBindingSemanticsValidator;
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;

use super::AppearanceRows;
use super::error::AppearanceRelationError;

/// Textures, material ranges, their owned bindings, and one final tail-coverage action.
pub(in crate::canonical_scene::store) fn appearance_relation_work(
    rows: &AppearanceRows,
) -> Option<u64> {
    u64::try_from(rows.textures.len())
        .ok()?
        .checked_add(u64::try_from(rows.materials.len()).ok()?)?
        .checked_add(u64::try_from(rows.bindings.len()).ok()?)?
        .checked_add(1)
}

impl AppearanceRows {
    pub(in crate::canonical_scene::store) fn validate_relations<
        C: TypedStorageValidationControl,
    >(
        &self,
        control: &mut C,
    ) -> Result<Result<bool, AppearanceRelationError>, C::Error> {
        let (Ok(image_count), Ok(sampler_count), Ok(texture_count), Ok(binding_count)) = (
            u32::try_from(self.images.len()),
            u32::try_from(self.samplers.len()),
            u32::try_from(self.textures.len()),
            u32::try_from(self.bindings.len()),
        ) else {
            return Ok(Ok(false));
        };

        for (texture, row) in self.textures.iter().enumerate() {
            match control.run_unit(|| {
                if row.image.0 >= image_count {
                    return Err(AppearanceRelationError::TextureImageOutOfRange {
                        texture,
                        image: row.image.0,
                        image_count,
                    });
                }
                if row.sampler.0 >= sampler_count {
                    return Err(AppearanceRelationError::TextureSamplerOutOfRange {
                        texture,
                        sampler: row.sampler.0,
                        sampler_count,
                    });
                }
                Ok(())
            })? {
                Some(Ok(())) => {}
                Some(Err(error)) => return Ok(Err(error)),
                None => return Ok(Ok(false)),
            }
        }

        let mut expected_binding_offset = 0_usize;
        for (material, row) in self.materials.iter().enumerate() {
            let checked = control.run_unit(|| {
                let start = u32::try_from(row.bindings.start()).ok()?;
                if row.bindings.start() != expected_binding_offset {
                    return Some(Err(AppearanceRelationError::MaterialBindingRangeOrder {
                        material,
                        expected: u32::try_from(expected_binding_offset).ok()?,
                        actual: start,
                    }));
                }
                let end = u32::try_from(row.bindings.len())
                    .ok()
                    .and_then(|count| start.checked_add(count))
                    .filter(|&end| end <= binding_count);
                Some(match end.and_then(|_| row.bindings.get(&self.bindings)) {
                    Some(checked) => Ok(checked),
                    None => Err(AppearanceRelationError::MaterialBindingRangeOutOfBounds {
                        material,
                        binding_count: self.bindings.len(),
                    }),
                })
            })?;
            let bindings = match checked {
                Some(Some(Ok(checked))) => checked,
                Some(Some(Err(error))) => return Ok(Err(error)),
                Some(None) | None => return Ok(Ok(false)),
            };
            let mut authority = MaterialTextureBindingSemanticsValidator::new(bindings.len());
            for (local, binding) in bindings.iter().enumerate() {
                match control.run_unit(|| {
                    if binding.texture.0 >= texture_count {
                        return Err(AppearanceRelationError::BindingTextureOutOfRange {
                            binding: row.bindings.start() + local,
                            texture: binding.texture.0,
                            texture_count,
                        });
                    }
                    authority
                        .validate_next(binding.semantics(None))
                        .map_err(|source| {
                            AppearanceRelationError::InvalidMaterialBindingSemantics {
                                material,
                                source,
                            }
                        })
                })? {
                    Some(Ok(())) => {}
                    Some(Err(error)) => return Ok(Err(error)),
                    None => return Ok(Ok(false)),
                }
            }
            expected_binding_offset = row.bindings.start() + bindings.len();
        }

        match control.run_unit(|| {
            if expected_binding_offset == self.bindings.len() {
                Ok(true)
            } else {
                Err(AppearanceRelationError::UnownedBindings {
                    unowned: self.bindings.len() - expected_binding_offset,
                })
            }
        })? {
            Some(result) => Ok(result),
            None => Ok(Ok(false)),
        }
    }
}

#[cfg(test)]
mod tests;
