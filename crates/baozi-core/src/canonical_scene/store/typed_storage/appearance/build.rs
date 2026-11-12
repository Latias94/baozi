//! Capacity-qualified actual writes from one source-bound appearance construction.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::appearance::{
    validate_material_semantics, validate_texture_binding_semantics, validate_texture_source_key,
};
use crate::canonical_scene::store::production::Presence;
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, allocate, append, append_name,
    backing_totals, capacity, finish, push,
};
use crate::entity::validate_entity_name_str;
use crate::extension::validate_media_type;
use crate::image::MAX_ENCODED_IMAGE_BYTES;

use super::construction::AppearanceConstruction;
use super::*;

#[cfg(test)]
mod tests;

const IMAGES: usize = 0;
const SAMPLERS: usize = 1;
const TEXTURES: usize = 2;
const BINDINGS: usize = 3;
const MATERIALS: usize = 4;
const IMAGE_BYTES: usize = 0;
const TEXT: usize = 1;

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

/// Only initialized row/pool counts persist. Capacity envelopes, work, and typed
/// footprint are rebuilt on demand rather than carried as redundant Scene facts.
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

    pub(in crate::canonical_scene::store) fn row_counts(self) -> [u64; 5] {
        self.rows.map(u64::from)
    }

    pub(in crate::canonical_scene::store) fn payload_counts(self) -> [u64; 2] {
        self.payloads.map(|count| count as u64)
    }

    pub(in crate::canonical_scene::store) const fn name_bytes(self) -> usize {
        self.payloads[1]
    }

    /// One action per row, including constant-time payload/text range construction.
    /// This phase copies no bytes and performs no string work.
    pub(in crate::canonical_scene::store) fn rows_work(self) -> Result<u64, StorePlanError> {
        self.row_counts().into_iter().try_fold(0_u64, |sum, count| {
            sum.checked_add(count).ok_or(StorePlanError::SizeOverflow)
        })
    }

    /// One descriptor action per image, binding, and material, one action per image
    /// byte, and one string action per text byte, including absent/empty descriptors.
    pub(in crate::canonical_scene::store) fn payload_work(self) -> Result<u64, StorePlanError> {
        self.payload_counts()
            .into_iter()
            .chain([self.descriptor_work()])
            .try_fold(0_u64, |sum, count| {
                sum.checked_add(count).ok_or(StorePlanError::SizeOverflow)
            })
    }

    pub(super) fn descriptor_work(self) -> u64 {
        let rows = self.row_counts();
        rows[IMAGES] + rows[BINDINGS] + rows[MATERIALS]
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn work(self) -> Result<u64, StorePlanError> {
        self.rows_work()?
            .checked_add(self.payload_work()?)
            .ok_or(StorePlanError::SizeOverflow)
    }

    pub(in crate::canonical_scene::store) fn canonical_bytes(self) -> Result<u64, StorePlanError> {
        Self::canonical_bytes_for_shape(self.row_counts(), self.payload_counts())
    }

    /// Actual target-ABI inline root and both owner headers, plus initialized rows
    /// and pools. Retained-owner infrastructure and spare capacity are excluded.
    pub(in crate::canonical_scene::store) fn canonical_bytes_for_shape(
        rows: [u64; 5],
        payloads: [u64; 2],
    ) -> Result<u64, StorePlanError> {
        let parts = [
            (rows[0], std::mem::size_of::<StoredImage>()),
            (rows[1], std::mem::size_of::<StoredSampler>()),
            (rows[2], std::mem::size_of::<StoredTexture>()),
            (rows[3], std::mem::size_of::<StoredBinding>()),
            (rows[4], std::mem::size_of::<StoredMaterial>()),
            (payloads[0], std::mem::size_of::<u8>()),
            (payloads[1], std::mem::size_of::<u8>()),
        ];
        let header = [
            std::mem::size_of::<AppearanceStorage>(),
            std::mem::size_of::<AppearanceRows>(),
            std::mem::size_of::<AppearancePayloads>(),
        ]
        .into_iter()
        .try_fold(0_u64, |sum, size| {
            sum.checked_add(u64::try_from(size).map_err(|_| StorePlanError::SizeOverflow)?)
                .ok_or(StorePlanError::SizeOverflow)
        })?;
        parts.into_iter().try_fold(header, |sum, (count, width)| {
            let width = u64::try_from(width).map_err(|_| StorePlanError::SizeOverflow)?;
            count
                .checked_mul(width)
                .and_then(|bytes| sum.checked_add(bytes))
                .ok_or(StorePlanError::SizeOverflow)
        })
    }
}

impl AppearanceConstruction<'_> {
    /// Requires admission of the actual five row capacities. Local semantic checks
    /// and row insertion occur together inside each original row action.
    pub(in crate::canonical_scene::store) fn build_rows<C: TypedStorageBuildControl>(
        &self,
        mut control: C,
    ) -> AppearanceBuildResult<(AppearanceRows, u64, u64), C::Error> {
        let capacities = self
            .shape
            .rows_capacities()
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let payloads = self.shape.payloads;
        let mut storage = AppearanceRows {
            images: allocate(capacities[IMAGES])?,
            samplers: allocate(capacities[SAMPLERS])?,
            textures: allocate(capacities[TEXTURES])?,
            bindings: allocate(capacities[BINDINGS])?,
            materials: allocate(capacities[MATERIALS])?,
        };
        let mut image_cursor = 0;
        let mut text_cursor = 0;
        for image_index in 0..self.input.images().len() {
            write_row(
                &mut storage.images,
                capacities[IMAGES],
                &mut control,
                || {
                    let (bytes, media) = self.resolve_image(image_index)?;
                    if bytes.is_empty() {
                        return Err(AppearanceAuthoringSemanticError::EmptyEncodedPayload {
                            image: image_index,
                        }
                        .into());
                    }
                    validate_encoded_payload_limit(image_index, bytes.len())?;
                    let payload =
                        take_range(&mut image_cursor, bytes.len(), payloads[IMAGE_BYTES])?;
                    let media = match media {
                        Presence::Absent => Presence::Absent,
                        Presence::Present(media) => {
                            let media = media.as_str();
                            validate_media_type(media)
                                .map_err(|_| TypedStorageBuildError::Invariant)?;
                            Presence::Present(media)
                        }
                    };
                    let media_type = take_text_range(&mut text_cursor, media, payloads[TEXT])?;
                    Ok(StoredImage {
                        payload,
                        media_type,
                    })
                },
            )?;
        }
        for sampler in self.input.samplers() {
            push(
                &mut storage.samplers,
                capacities[SAMPLERS],
                StoredSampler {
                    state: sampler.state(),
                    implicit_default: sampler.is_implicit_default(),
                },
                &mut control,
            )?;
        }
        for texture in self.input.textures() {
            push(
                &mut storage.textures,
                capacities[TEXTURES],
                StoredTexture {
                    image: StoredImageIndex(texture.image().index()),
                    sampler: StoredSamplerIndex(texture.sampler().index()),
                },
                &mut control,
            )?;
        }
        for (binding_index, binding) in self.input.bindings().iter().enumerate() {
            write_row(
                &mut storage.bindings,
                capacities[BINDINGS],
                &mut control,
                || {
                    let semantics = binding.semantics();
                    semantics
                        .transform()
                        .validate()
                        .map_err(|_| TypedStorageBuildError::Invariant)?;
                    semantics
                        .strength()
                        .validate()
                        .map_err(|_| TypedStorageBuildError::Invariant)?;
                    if !semantics.channel_mapping().is_valid() {
                        return Err(TypedStorageBuildError::Invariant.into());
                    }
                    validate_texture_binding_semantics(semantics).map_err(|source| {
                        AppearanceAuthoringSemanticError::InvalidBindingSemantics {
                            binding: binding_index,
                            source,
                        }
                    })?;
                    let key = match semantics.source_key() {
                        None => Presence::Absent,
                        Some(key) => {
                            let key = key.as_str();
                            validate_texture_source_key(key)
                                .map_err(|_| TypedStorageBuildError::Invariant)?;
                            Presence::Present(key)
                        }
                    };
                    let source_key = take_text_range(&mut text_cursor, key, payloads[TEXT])?;
                    Ok(StoredBinding {
                        texture: StoredTextureIndex(binding.texture().index()),
                        role: semantics.role(),
                        uv_set: semantics.uv_set(),
                        channels: semantics.channel_mapping(),
                        color: semantics.color_interpretation(),
                        transform: semantics.transform(),
                        strength: semantics.strength(),
                        blend: semantics.blend(),
                        source_key,
                    })
                },
            )?;
        }
        for (material_index, material) in self.input.materials().iter().enumerate() {
            write_row(
                &mut storage.materials,
                capacities[MATERIALS],
                &mut control,
                || {
                    let semantics = material.semantics();
                    // Every present group is checked, including inactive shading fallbacks.
                    // Retain the original closed values after validation, preserving their bits.
                    semantics
                        .alpha_mode()
                        .validate()
                        .map_err(|_| TypedStorageBuildError::Invariant)?;
                    semantics
                        .factors()
                        .validate()
                        .map_err(|_| TypedStorageBuildError::Invariant)?;
                    validate_material_semantics(semantics).map_err(|source| {
                        AppearanceAuthoringSemanticError::InvalidMaterialSemantics {
                            material: material_index,
                            source,
                        }
                    })?;
                    if let Presence::Present(name) = material.name() {
                        // The shared lexical validator checks the byte maximum before scanning.
                        validate_entity_name_str(name).map_err(|source| {
                            AppearanceAuthoringSemanticError::InvalidMaterialName {
                                material: material_index,
                                source,
                            }
                        })?;
                    }
                    let name = take_text_range(&mut text_cursor, material.name(), payloads[TEXT])?;
                    let bindings = material.bindings();
                    Ok(StoredMaterial {
                        // Relation closure alone dereferences and proves binding ownership.
                        bindings: TableRange::new(
                            usize::try_from(bindings.offset())
                                .map_err(|_| TypedStorageBuildError::Invariant)?,
                            usize::try_from(bindings.count())
                                .map_err(|_| TypedStorageBuildError::Invariant)?,
                        ),
                        shading: semantics.shading_model(),
                        alpha: semantics.alpha_mode(),
                        double_sided: semantics.double_sided(),
                        factors: semantics.factors(),
                        name,
                    })
                },
            )?;
        }
        let (bytes, allocations) = backing_totals([
            finish(&storage.images, capacities[IMAGES])?,
            finish(&storage.samplers, capacities[SAMPLERS])?,
            finish(&storage.textures, capacities[TEXTURES])?,
            finish(&storage.bindings, capacities[BINDINGS])?,
            finish(&storage.materials, capacities[MATERIALS])?,
        ])?;
        if [image_cursor, text_cursor] != payloads {
            return Err(TypedStorageBuildError::Invariant.into());
        }
        Ok((storage, bytes, allocations))
    }

    /// Copies exact original image/text bytes into their independently admitted
    /// owner. Each image resolves only against this construction's original table.
    pub(in crate::canonical_scene::store) fn build_payloads<C: TypedStorageBuildControl>(
        &self,
        mut control: C,
    ) -> AppearanceBuildResult<(AppearancePayloads, u64, u64), C::Error> {
        let capacities = self
            .shape
            .payload_capacities()
            .map_err(|_| TypedStorageBuildError::Invariant)?;
        let mut storage = AppearancePayloads {
            image_bytes: allocate(capacities[IMAGE_BYTES])?,
            text: allocate(capacities[TEXT])?,
        };
        for image_index in 0..self.input.images().len() {
            let (payload, media) = control
                .run_unit(|| self.resolve_image(image_index))
                .map_err(TypedStorageBuildError::Control)??;
            append(
                &mut storage.image_bytes,
                capacities[IMAGE_BYTES],
                payload,
                &mut control,
            )?;
            let media = match media {
                Presence::Absent => Presence::Absent,
                Presence::Present(media) => Presence::Present(media.as_str()),
            };
            append_name(&mut storage.text, capacities[TEXT], media, &mut control)?;
        }
        for binding in self.input.bindings() {
            let key = control
                .run_unit(|| {
                    binding
                        .semantics()
                        .source_key()
                        .map_or(Presence::Absent, |key| Presence::Present(key.as_str()))
                })
                .map_err(TypedStorageBuildError::Control)?;
            append_name(&mut storage.text, capacities[TEXT], key, &mut control)?;
        }
        for material in self.input.materials() {
            let name = control
                .run_unit(|| material.name())
                .map_err(TypedStorageBuildError::Control)?;
            append_name(&mut storage.text, capacities[TEXT], name, &mut control)?;
        }
        let (bytes, allocations) = backing_totals([
            finish(&storage.image_bytes, capacities[IMAGE_BYTES])?,
            finish(&storage.text, capacities[TEXT])?,
        ])?;
        Ok((storage, bytes, allocations))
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

fn write_row<T, C: TypedStorageBuildControl>(
    rows: &mut Vec<T>,
    capacity: CapacityPlan,
    control: &mut C,
    row: impl FnOnce() -> AppearanceBuildResult<T, C::Error>,
) -> AppearanceBuildResult<(), C::Error> {
    if rows.len() >= capacity.desired_capacity() || rows.len() == rows.capacity() {
        return Err(TypedStorageBuildError::Invariant.into());
    }
    control
        .run_unit(|| {
            rows.push(row()?);
            Ok(())
        })
        .map_err(TypedStorageBuildError::Control)?
}

fn take_range<T, E>(
    cursor: &mut usize,
    length: usize,
    limit: usize,
) -> BuildResult<TableRange<T>, E> {
    let start = *cursor;
    let end = start
        .checked_add(length)
        .ok_or(TypedStorageBuildError::Invariant)?;
    if end > limit {
        return Err(TypedStorageBuildError::Invariant);
    }
    *cursor = end;
    Ok(TableRange::new(start, length))
}

fn take_text_range<E>(
    cursor: &mut usize,
    name: Presence<&str>,
    limit: usize,
) -> BuildResult<Option<TextRange>, E> {
    match name {
        Presence::Absent => Ok(None),
        Presence::Present(name) => Ok(Some(TextRange(take_range(cursor, name.len(), limit)?))),
    }
}
