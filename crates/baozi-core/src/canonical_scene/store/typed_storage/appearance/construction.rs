//! Appearance measurement bound to the original input and resource rows.

use std::cell::Cell;
use std::fmt;

use baozi_operation::__retained_store_integration::authority::RetainedStorage;
use baozi_operation::StorePlanError;

use crate::SceneValidationLimits;
use crate::canonical_scene::store::production::input::appearance::{
    AppearanceAuthoringBatch, ImageAuthoring, ImagePayloadAuthoring,
};
use crate::canonical_scene::store::production::input::source::{
    ObservedResourceAuthoring, ResourceIdentityLocalId,
};
use crate::canonical_scene::store::production::{CanonicalAuthoringControl, Presence};
use crate::extension::ExtensionMediaType;

use super::build::AppearanceStoragePlan;
use super::{
    AppearanceAuthoringFailure, AppearanceAuthoringLimit, AppearanceAuthoringSemanticError,
};

/// Borrows the measured input through the checked row and payload writes.
/// The first image row per resource is construction scratch.
#[derive(Debug)]
pub(in crate::canonical_scene::store) struct AppearanceConstruction<'input> {
    pub(super) input: AppearanceAuthoringBatch<'input>,
    resources: &'input [ObservedResourceAuthoring<'input>],
    resource_images: ResourceImages,
    pub(super) shape: AppearanceStoragePlan,
    semantic_cells: u64,
}

const INLINE_RESOURCE_IMAGES: usize = 4;
// An image index is strictly below the u32 row count.
pub(in crate::canonical_scene::store) const UNSEEN_RESOURCE_IMAGE: u32 = u32::MAX;
pub(in crate::canonical_scene::store) type DenseResourceImages = RetainedStorage<Vec<Cell<u32>>>;

enum ResourceImages {
    Inline {
        entries: [(u32, u32); INLINE_RESOURCE_IMAGES],
        len: usize,
    },
    Dense(DenseResourceImages),
}

impl fmt::Debug for ResourceImages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inline { entries, len } => formatter
                .debug_tuple("Inline")
                .field(&&entries[..*len])
                .finish(),
            Self::Dense(rows) => formatter
                .debug_struct("Dense")
                .field("resource_count", &rows.as_ref().len())
                .finish(),
        }
    }
}

impl ResourceImages {
    const fn new() -> Self {
        Self::Inline {
            entries: [(0, 0); INLINE_RESOURCE_IMAGES],
            len: 0,
        }
    }

    fn first(&self, resource: u32) -> Option<u32> {
        match self {
            Self::Inline { entries, len } => entries[..*len]
                .iter()
                .find_map(|&(id, image)| (id == resource).then_some(image)),
            Self::Dense(rows) => {
                let image = rows.as_ref().get(resource as usize)?.get();
                (image != UNSEEN_RESOURCE_IMAGE).then_some(image)
            }
        }
    }

    fn record<E>(
        &mut self,
        resource: u32,
        image: u32,
        allocate: impl FnOnce() -> Result<DenseResourceImages, E>,
    ) -> Result<bool, E> {
        if self.first(resource).is_some() {
            return Ok(false);
        }
        match self {
            Self::Inline { entries, len } => {
                if let Some(entry) = entries.get_mut(*len) {
                    *entry = (resource, image);
                    *len += 1;
                } else {
                    let rows = allocate()?;
                    for &(id, first) in entries.iter() {
                        rows.as_ref()[id as usize].set(first);
                    }
                    rows.as_ref()[resource as usize].set(image);
                    *self = Self::Dense(rows);
                }
            }
            Self::Dense(rows) => rows.as_ref()[resource as usize].set(image),
        }
        Ok(true)
    }
}

impl<'input> AppearanceConstruction<'input> {
    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn measure<C: CanonicalAuthoringControl>(
        input: AppearanceAuthoringBatch<'input>,
        resources: &'input [ObservedResourceAuthoring<'input>],
        limits: SceneValidationLimits,
        control: &mut C,
    ) -> Result<Self, AppearanceAuthoringFailure<C::Error>> {
        Self::measure_with_scratch(input, resources, limits, control, |_, _| {
            panic!("dense image resource indexing requires operation-backed appearance measurement")
        })
    }

    pub(in crate::canonical_scene::store) fn measure_with_scratch<C, E>(
        input: AppearanceAuthoringBatch<'input>,
        resources: &'input [ObservedResourceAuthoring<'input>],
        limits: SceneValidationLimits,
        control: &mut C,
        mut allocate_rows: impl FnMut(&mut C, usize) -> Result<DenseResourceImages, E>,
    ) -> Result<Self, E>
    where
        C: CanonicalAuthoringControl,
        E: From<AppearanceAuthoringFailure<C::Error>> + From<AppearanceAuthoringSemanticError>,
    {
        control
            .poll()
            .map_err(AppearanceAuthoringFailure::Control)?;
        let rows = [
            collection_count(input.images().len(), "images")?,
            collection_count(input.samplers().len(), "samplers")?,
            collection_count(input.textures().len(), "textures")?,
            collection_count(input.bindings().len(), "material bindings")?,
            collection_count(input.materials().len(), "materials")?,
        ];
        let entities = rows.into_iter().try_fold(0, add)?;
        let relations = mul(add(rows[2], rows[3])?, 2)?;
        require_limit(
            AppearanceAuthoringLimit::Entities,
            entities,
            limits.max_entities(),
        )?;
        require_limit(
            AppearanceAuthoringLimit::Edges,
            relations,
            limits.max_edges(),
        )?;
        let require_cells = |actual| {
            require_limit(
                AppearanceAuthoringLimit::SemanticCells,
                actual,
                limits.max_payload_cells(),
            )
        };
        let mut payloads = [0; 2];
        let mut resource_images = ResourceImages::new();
        // Transform and strength occupy six inline numeric cells per binding.
        let mut semantic_cells = mul(rows[3], 6)?;
        require_cells(semantic_cells)?;
        for (image_index, &image) in input.images().iter().enumerate() {
            let (image_bytes, text_bytes) = control
                .run_copy_unit(|| {
                    let (bytes, media) = resolve_image_payload(image_index, image, resources)?;
                    Ok((
                        length(bytes.len())?,
                        match media {
                            Presence::Absent => 0,
                            Presence::Present(media) => length(media.as_str().len())?,
                        },
                    ))
                })
                .map_err(AppearanceAuthoringFailure::Control)?
                .map_err(AppearanceAuthoringFailure::Semantic)?;
            payloads[1] = add(payloads[1], text_bytes)?;
            semantic_cells = add(semantic_cells, add(image_bytes, text_bytes)?)?;
            require_cells(semantic_cells)?;
            // Each admitted image does one bounded lookup before the next row.
            // The allocator meters initialization if the inline entries spill.
            let first_payload = match image.resource() {
                Some(resource) => {
                    resource_images.record(resource.index(), image_index as u32, || {
                        allocate_rows(control, resources.len())
                    })?
                }
                None => true,
            };
            if first_payload {
                payloads[0] = add(payloads[0], image_bytes)?;
            }
        }
        for binding in input.bindings() {
            let text_bytes = control
                .run_copy_unit(|| {
                    binding
                        .semantics()
                        .source_key()
                        .map_or(Ok(0), |key| length(key.as_str().len()))
                })
                .map_err(AppearanceAuthoringFailure::Control)?
                .map_err(AppearanceAuthoringFailure::Semantic)?;
            payloads[1] = add(payloads[1], text_bytes)?;
            semantic_cells = add(semantic_cells, text_bytes)?;
            require_cells(semantic_cells)?;
        }
        for material in input.materials() {
            let (text_bytes, numeric_cells) = control
                .run_copy_unit(|| {
                    let semantics = material.semantics();
                    Ok((
                        match material.name() {
                            Presence::Absent => 0,
                            Presence::Present(name) => length(name.len())?,
                        },
                        add(
                            semantics.factors().semantic_cell_count(),
                            u64::from(semantics.alpha_mode().mask_cutoff().is_some()),
                        )?,
                    ))
                })
                .map_err(AppearanceAuthoringFailure::Control)?
                .map_err(AppearanceAuthoringFailure::Semantic)?;
            payloads[1] = add(payloads[1], text_bytes)?;
            semantic_cells = add(semantic_cells, add(text_bytes, numeric_cells)?)?;
            require_cells(semantic_cells)?;
        }
        let shape = AppearanceStoragePlan::for_shape(rows, payloads).map_err(plan_error)?;
        control
            .poll()
            .map_err(AppearanceAuthoringFailure::Control)?;
        Ok(Self {
            input,
            resources,
            resource_images,
            shape,
            semantic_cells,
        })
    }

    pub(in crate::canonical_scene::store) fn entity_count(&self) -> u64 {
        // Five u32 row domains fit in u64.
        self.shape.row_counts().into_iter().sum()
    }

    pub(in crate::canonical_scene::store) fn edge_count(&self) -> u64 {
        let rows = self.shape.row_counts();
        2 * (rows[2] + rows[3])
    }

    pub(in crate::canonical_scene::store) const fn semantic_cell_count(&self) -> u64 {
        self.semantic_cells
    }

    /// Capacity facts are observable, but only this bound construction can write.
    pub(in crate::canonical_scene::store) const fn storage_plan(&self) -> AppearanceStoragePlan {
        self.shape
    }

    pub(super) fn resolve_image(
        &self,
        image: usize,
        authored: ImageAuthoring<'input>,
    ) -> Result<
        (&'input [u8], Presence<&'input ExtensionMediaType>),
        AppearanceAuthoringSemanticError,
    > {
        resolve_image_payload(image, authored, self.resources)
    }

    pub(super) fn first_resource_image(&self, resource: ResourceIdentityLocalId) -> Option<usize> {
        self.resource_images
            .first(resource.index())
            .map(|row| row as usize)
    }
}

fn resolve_image_payload<'input>(
    image: usize,
    authored: ImageAuthoring<'input>,
    resources: &'input [ObservedResourceAuthoring<'input>],
) -> Result<(&'input [u8], Presence<&'input ExtensionMediaType>), AppearanceAuthoringSemanticError>
{
    match authored.payload() {
        ImagePayloadAuthoring::Encoded { bytes, media_type } => Ok((bytes, media_type)),
        ImagePayloadAuthoring::SessionResource {
            resource,
            media_type,
        } => {
            let resource = resource.index();
            let index = usize::try_from(resource).map_err(|_| overflow())?;
            let row = resources.get(index).ok_or(
                AppearanceAuthoringSemanticError::ImageResourceOutOfRange {
                    image,
                    resource,
                    resource_count: resources.len(),
                },
            )?;
            let bytes = row.snapshot_bytes().ok_or(
                AppearanceAuthoringSemanticError::ImageResourceSnapshotAbsent { image, resource },
            )?;
            Ok((bytes, media_type))
        }
    }
}

fn require_limit(
    limit: AppearanceAuthoringLimit,
    actual: u64,
    maximum: u64,
) -> Result<(), AppearanceAuthoringSemanticError> {
    if actual <= maximum {
        Ok(())
    } else {
        Err(AppearanceAuthoringSemanticError::LimitExceeded {
            limit,
            actual,
            maximum,
        })
    }
}

fn collection_count(
    count: usize,
    collection: &'static str,
) -> Result<u64, AppearanceAuthoringSemanticError> {
    u32::try_from(count)
        .map(u64::from)
        .map_err(|_| AppearanceAuthoringSemanticError::CountDomainTooLarge { collection })
}

fn length(value: usize) -> Result<u64, AppearanceAuthoringSemanticError> {
    u64::try_from(value).map_err(|_| overflow())
}

fn add(left: u64, right: u64) -> Result<u64, AppearanceAuthoringSemanticError> {
    left.checked_add(right).ok_or_else(overflow)
}

fn mul(left: u64, right: u64) -> Result<u64, AppearanceAuthoringSemanticError> {
    left.checked_mul(right).ok_or_else(overflow)
}

fn overflow() -> AppearanceAuthoringSemanticError {
    AppearanceAuthoringSemanticError::AccountingOverflow {
        dimension: "appearance descriptor measurement",
    }
}

fn plan_error(_: StorePlanError) -> AppearanceAuthoringSemanticError {
    overflow()
}
