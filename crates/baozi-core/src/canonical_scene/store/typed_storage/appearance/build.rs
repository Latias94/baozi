//! Capacity-qualified actual writes from one source-bound appearance construction.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::appearance::MaterialTextureBindingSemanticsValidator;
use crate::canonical_scene::store::production::Presence;
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError, allocate, append_bytes, append_name,
    backing_bytes, capacity, finish, push,
};
use crate::image::MAX_ENCODED_IMAGE_BYTES;

use super::construction::{AppearanceConstruction, ResolvedImage};
use super::*;

#[cfg(test)]
mod tests;

const IMAGES: usize = 0;
const SAMPLERS: usize = 1;
const TEXTURES: usize = 2;
const BINDINGS: usize = 3;
const MATERIALS: usize = 4;

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum AppearanceStorageBuildError<E> {
    Storage(TypedStorageBuildError<E>),
    Semantic(AppearanceAuthoringSemanticError),
}

impl<E> From<TypedStorageBuildError<E>> for AppearanceStorageBuildError<E> {
    fn from(error: TypedStorageBuildError<E>) -> Self {
        Self::Storage(error)
    }
}

impl<E> From<AppearanceAuthoringSemanticError> for AppearanceStorageBuildError<E> {
    fn from(error: AppearanceAuthoringSemanticError) -> Self {
        Self::Semantic(error)
    }
}

pub(in crate::canonical_scene::store) type AppearanceBuildResult<T, E> =
    Result<T, AppearanceStorageBuildError<E>>;

/// Only initialized row/pool counts persist; capacity envelopes are rebuilt on demand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct AppearanceStoragePlan {
    rows: [u32; 5],
    payloads: [usize; 2],
}

impl AppearanceStoragePlan {
    /// Rows: images, samplers, textures, bindings, materials. Pools: image bytes,
    /// then combined UTF-8 text. Counts describe initialized elements only.
    pub(in crate::canonical_scene::store) fn for_shape(
        rows: [u64; 5],
        payloads: [u64; 2],
    ) -> Result<Self, StorePlanError> {
        let mut checked_rows = [0; 5];
        for (output, count) in checked_rows.iter_mut().zip(rows) {
            *output = u32::try_from(count).map_err(|_| StorePlanError::SizeOverflow)?;
        }
        let mut checked_payloads = [0; 2];
        for (output, count) in checked_payloads.iter_mut().zip(payloads) {
            *output = usize::try_from(count).map_err(|_| StorePlanError::SizeOverflow)?;
        }
        let plan = Self {
            rows: checked_rows,
            payloads: checked_payloads,
        };
        plan.rows_capacities()?;
        plan.payload_capacities()?;
        Ok(plan)
    }

    pub(in crate::canonical_scene::store) fn for_storage(
        rows: &AppearanceRows,
        payloads: &AppearancePayloads,
    ) -> Result<Self, StorePlanError> {
        Self::for_shape(
            [
                rows.images.len() as u64,
                rows.samplers.len() as u64,
                rows.textures.len() as u64,
                rows.bindings.len() as u64,
                rows.materials.len() as u64,
            ],
            [
                payloads.image_bytes.len() as u64,
                payloads.text.len() as u64,
            ],
        )
    }

    pub(in crate::canonical_scene::store) fn rows_capacities(
        self,
    ) -> Result<[CapacityPlan; 5], StorePlanError> {
        let rows = self.row_counts();
        Ok([
            capacity::<StoredImage>(rows[0])?,
            capacity::<StoredSampler>(rows[1])?,
            capacity::<StoredTexture>(rows[2])?,
            capacity::<StoredBinding>(rows[3])?,
            capacity::<StoredMaterial>(rows[4])?,
        ])
    }

    pub(in crate::canonical_scene::store) fn payload_capacities(
        self,
    ) -> Result<[CapacityPlan; 2], StorePlanError> {
        let payloads = self.payload_counts();
        Ok([capacity::<u8>(payloads[0])?, capacity::<u8>(payloads[1])?])
    }

    pub(in crate::canonical_scene::store) fn capacities(
        self,
    ) -> Result<[CapacityPlan; 7], StorePlanError> {
        let [images, samplers, textures, bindings, materials] = self.rows_capacities()?;
        let [image_bytes, text] = self.payload_capacities()?;
        Ok([
            images,
            samplers,
            textures,
            bindings,
            materials,
            image_bytes,
            text,
        ])
    }

    pub(in crate::canonical_scene::store) fn row_counts(self) -> [u64; 5] {
        self.rows.map(u64::from)
    }

    pub(in crate::canonical_scene::store) fn payload_counts(self) -> [u64; 2] {
        self.payloads.map(|count| count as u64)
    }

    pub(in crate::canonical_scene::store) const fn name_bytes(self) -> usize {
        self.payloads[1]
    }
}

impl AppearanceConstruction<'_> {
    /// Writes each checked row and its bytes into the same admitted pending owner.
    pub(in crate::canonical_scene::store) fn build<C: TypedStorageBuildControl>(
        &self,
        capacities: &[CapacityPlan; 7],
        mut control: C,
    ) -> AppearanceBuildResult<(AppearanceStorage, u64), C::Error> {
        let [.., image_capacity, text_capacity] = *capacities;
        let mut rows = AppearanceRows {
            images: allocate(capacities[IMAGES])?,
            samplers: allocate(capacities[SAMPLERS])?,
            textures: allocate(capacities[TEXTURES])?,
            bindings: allocate(capacities[BINDINGS])?,
            materials: allocate(capacities[MATERIALS])?,
        };
        let mut payloads = AppearancePayloads {
            image_bytes: allocate(image_capacity)?,
            text: allocate(text_capacity)?,
        };
        for (image, &authored) in self.input.images().iter().enumerate() {
            let (bytes, media) = write_row(
                &mut rows.images,
                capacities[IMAGES],
                self.image_write_cost(authored),
                &mut control,
                |written| {
                    let ResolvedImage { bytes, media, key } =
                        self.resolve_image(image, authored)?;
                    if bytes.is_empty() {
                        return Err(AppearanceAuthoringSemanticError::EmptyEncodedPayload {
                            image,
                        }
                        .into());
                    }
                    validate_encoded_payload_limit(image, bytes.len())?;
                    let first = match key {
                        Some(key) => self
                            .first_resource_image(key)
                            .ok_or(TypedStorageBuildError::Invariant)?,
                        None => image,
                    };
                    let (payload, bytes) = if first == image {
                        (
                            TableRange::new(payloads.image_bytes.len(), bytes.len()),
                            Some(bytes),
                        )
                    } else {
                        let first = written
                            .get(first)
                            .ok_or(TypedStorageBuildError::Invariant)?;
                        (first.payload, None)
                    };
                    let media = match media {
                        Presence::Absent => Presence::Absent,
                        Presence::Present(media) => Presence::Present(media.as_str()),
                    };
                    let media_type = text_range(payloads.text.len(), media);
                    Ok((
                        StoredImage {
                            payload,
                            media_type,
                        },
                        (bytes, media),
                    ))
                },
            )?;
            if let Some(bytes) = bytes {
                append_bytes(
                    &mut payloads.image_bytes,
                    image_capacity,
                    bytes,
                    &mut control,
                )?;
            }
            append_name(&mut payloads.text, text_capacity, media, &mut control)?;
        }
        for sampler in self.input.samplers() {
            push(
                &mut rows.samplers,
                capacities[SAMPLERS],
                StoredSampler {
                    state: sampler.state(),
                    implicit_default: sampler.is_implicit_default(),
                },
                &mut control,
            )?;
        }
        let image_count =
            u32::try_from(rows.images.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
        let sampler_count =
            u32::try_from(rows.samplers.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
        for (texture, authored) in self.input.textures().iter().enumerate() {
            write_row(
                &mut rows.textures,
                capacities[TEXTURES],
                1,
                &mut control,
                |_| {
                    let image = authored.image().index();
                    let sampler = authored.sampler().index();
                    if image >= image_count {
                        return Err(AppearanceAuthoringSemanticError::TextureImageOutOfRange {
                            texture,
                            image,
                            image_count,
                        }
                        .into());
                    }
                    if sampler >= sampler_count {
                        return Err(AppearanceAuthoringSemanticError::TextureSamplerOutOfRange {
                            texture,
                            sampler,
                            sampler_count,
                        }
                        .into());
                    }
                    Ok((
                        StoredTexture {
                            image: StoredImageIndex(image),
                            sampler: StoredSamplerIndex(sampler),
                        },
                        (),
                    ))
                },
            )?;
        }
        let texture_count =
            u32::try_from(rows.textures.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
        let authored_bindings = self.input.bindings();
        for (material, authored) in self.input.materials().iter().enumerate() {
            let first_binding = rows.bindings.len();
            let (name, bindings) = write_row(
                &mut rows.materials,
                capacities[MATERIALS],
                1,
                &mut control,
                |_| {
                    let name = authored.name();
                    let range = authored.bindings();
                    let expected = u32::try_from(first_binding)
                        .map_err(|_| TypedStorageBuildError::Invariant)?;
                    if range.offset() != expected {
                        return Err(
                            AppearanceAuthoringSemanticError::MaterialBindingRangeOrder {
                                material,
                                expected,
                                actual: range.offset(),
                            }
                            .into(),
                        );
                    }
                    let bindings = range
                        .offset()
                        .checked_add(range.count())
                        .and_then(|end| usize::try_from(end).ok())
                        .and_then(|end| authored_bindings.get(first_binding..end))
                        .ok_or(
                            AppearanceAuthoringSemanticError::MaterialBindingRangeOutOfBounds {
                                material,
                                binding_count: authored_bindings.len(),
                            },
                        )?;
                    let semantics = authored.semantics();
                    let row = StoredMaterial {
                        bindings: TableRange::new(first_binding, bindings.len()),
                        shading: semantics.shading_model(),
                        alpha: semantics.alpha_mode(),
                        double_sided: semantics.double_sided(),
                        factors: semantics.factors(),
                        name: text_range(payloads.text.len(), name),
                    };
                    Ok((row, (name, bindings)))
                },
            )?;
            append_name(&mut payloads.text, text_capacity, name, &mut control)?;
            let mut authority = MaterialTextureBindingSemanticsValidator::new(bindings.len());
            for authored in bindings {
                let binding = rows.bindings.len();
                let key = write_row(
                    &mut rows.bindings,
                    capacities[BINDINGS],
                    1,
                    &mut control,
                    |_| {
                        let texture = authored.texture().index();
                        if texture >= texture_count {
                            return Err(
                                AppearanceAuthoringSemanticError::BindingTextureOutOfRange {
                                    binding,
                                    texture,
                                    texture_count,
                                }
                                .into(),
                            );
                        }
                        let semantics = authored.semantics();
                        authority.validate_next(semantics).map_err(|source| {
                            AppearanceAuthoringSemanticError::InvalidMaterialBindingSemantics {
                                material,
                                source,
                            }
                        })?;
                        let key = semantics
                            .source_key()
                            .map_or(Presence::Absent, |key| Presence::Present(key.as_str()));
                        let row = StoredBinding {
                            texture: StoredTextureIndex(texture),
                            role: semantics.role(),
                            uv_set: semantics.uv_set(),
                            channels: semantics.channel_mapping(),
                            color: semantics.color_interpretation(),
                            transform: semantics.transform(),
                            strength: semantics.strength(),
                            blend: semantics.blend(),
                            source_key: text_range(payloads.text.len(), key),
                        };
                        Ok((row, key))
                    },
                )?;
                append_name(&mut payloads.text, text_capacity, key, &mut control)?;
            }
        }
        let unowned = authored_bindings.len() - rows.bindings.len();
        if unowned != 0 {
            return Err(AppearanceAuthoringSemanticError::UnownedBindings { unowned }.into());
        }
        let bytes = backing_bytes([
            finish(&rows.images, capacities[IMAGES])?,
            finish(&rows.samplers, capacities[SAMPLERS])?,
            finish(&rows.textures, capacities[TEXTURES])?,
            finish(&rows.bindings, capacities[BINDINGS])?,
            finish(&rows.materials, capacities[MATERIALS])?,
            finish(&payloads.image_bytes, image_capacity)?,
            finish(&payloads.text, text_capacity)?,
        ])?;
        Ok((AppearanceStorage { rows, payloads }, bytes))
    }
}

/// The inclusive canonical limit used by the actual image-row write.
/// Callers distinguish an empty payload before invoking this length check.
pub(in crate::canonical_scene::store) fn validate_encoded_payload_limit(
    image: usize,
    actual: usize,
) -> Result<(), AppearanceAuthoringSemanticError> {
    if actual <= MAX_ENCODED_IMAGE_BYTES {
        Ok(())
    } else {
        Err(AppearanceAuthoringSemanticError::EncodedPayloadTooLarge {
            image,
            actual,
            maximum: MAX_ENCODED_IMAGE_BYTES,
        })
    }
}

// New bytes returned by a row are copied at the pool tail before the next row.
// Copy chunks have their own work admission and cancellation.
fn write_row<T, R, C: TypedStorageBuildControl>(
    rows: &mut Vec<T>,
    capacity: CapacityPlan,
    cost: u16,
    control: &mut C,
    row: impl FnOnce(&[T]) -> AppearanceBuildResult<(T, R), C::Error>,
) -> AppearanceBuildResult<R, C::Error> {
    if rows.len() >= capacity.desired_capacity() || rows.len() == rows.capacity() {
        return Err(TypedStorageBuildError::Invariant.into());
    }
    control
        .run_bounded_unit(cost, || {
            let (row, source) = row(rows)?;
            rows.push(row);
            Ok(source)
        })
        .map_err(TypedStorageBuildError::Control)?
}

fn text_range(start: usize, text: Presence<&str>) -> Option<TextRange> {
    match text {
        Presence::Absent => None,
        Presence::Present(text) => Some(TextRange(TableRange::new(start, text.len()))),
    }
}
