//! Appearance measurement bound to the original input and resource rows.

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
use crate::canonical_scene::store::typed_storage::build::{
    BuildResult, TypedStorageBuildControl, TypedStorageBuildError, sort_rows,
};
use crate::extension::ExtensionMediaType;

use super::build::AppearanceStoragePlan;
use super::{
    AppearanceAuthoringFailure, AppearanceAuthoringLimit, AppearanceAuthoringSemanticError,
};

/// Borrows the measured input through the checked row and payload writes.
#[derive(Debug)]
pub(in crate::canonical_scene::store) struct AppearanceConstruction<'input> {
    pub(super) input: AppearanceAuthoringBatch<'input>,
    image_sources: ResourceImageSources<'input>,
    resource_images: ResourceImages,
    pub(super) shape: AppearanceStoragePlan,
    semantic_cells: u64,
}

const INLINE_RESOURCE_IMAGES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ImageResourceRange {
    resource: ResourceIdentityLocalId,
    start: usize,
    end: usize,
}

#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct ResourceImageSources<'input> {
    images: &'input [ImageAuthoring<'input>],
    resources: &'input [ObservedResourceAuthoring<'input>],
}

impl ResourceImageSources<'_> {
    // Every row was resolved before collecting indices. Only fixed-size fields participate in
    // comparisons, even for large images.
    fn key(&self, image: u32) -> ImageResourceRange {
        let ImagePayloadAuthoring::SessionResource {
            resource, range, ..
        } = self.images[image as usize].payload()
        else {
            unreachable!("the image range index contains only session resources");
        };
        let (start, end) = range.unwrap_or_else(|| {
            let bytes = self.resources[resource.index() as usize]
                .snapshot_bytes()
                .expect("resolved resource image snapshot");
            (0, bytes.len())
        });
        ImageResourceRange {
            resource,
            start,
            end,
        }
    }

    pub(in crate::canonical_scene::store) fn sort_indices<C: TypedStorageBuildControl>(
        &self,
        rows: &mut Vec<u32>,
        control: &mut C,
    ) -> BuildResult<(), C::Error> {
        for (index, image) in self.images.iter().enumerate() {
            control
                .run_unit(|| {
                    if image.resource().is_some() {
                        rows.push(index as u32);
                    }
                })
                .map_err(TypedStorageBuildError::Control)?;
        }
        sort_rows(rows, |&row| (self.key(row), row), control)
    }
}

enum ResourceImages {
    Inline {
        entries: [(ImageResourceRange, u32); INLINE_RESOURCE_IMAGES],
        len: usize,
    },
    Sorted(RetainedStorage<Vec<u32>>),
}

impl fmt::Debug for ResourceImages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inline { entries, len } => formatter
                .debug_tuple("Inline")
                .field(&&entries[..*len])
                .finish(),
            Self::Sorted(rows) => formatter
                .debug_tuple("Sorted")
                .field(rows.as_ref())
                .finish(),
        }
    }
}

impl ResourceImages {
    fn first(&self, key: ImageResourceRange, sources: ResourceImageSources<'_>) -> Option<u32> {
        match self {
            Self::Inline { entries, len } => entries[..*len]
                .iter()
                .find_map(|&(range, image)| (range == key).then_some(image)),
            Self::Sorted(rows) => {
                let rows = rows.as_ref();
                let first = rows.partition_point(|&row| sources.key(row) < key);
                rows.get(first)
                    .copied()
                    .filter(|&row| sources.key(row) == key)
            }
        }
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
        Self::measure_with_scratch(input, resources, limits, control, |_, _, _| {
            panic!("large image range indexing requires operation-backed appearance measurement")
        })
    }

    pub(in crate::canonical_scene::store) fn measure_with_scratch<C, E>(
        input: AppearanceAuthoringBatch<'input>,
        resources: &'input [ObservedResourceAuthoring<'input>],
        limits: SceneValidationLimits,
        control: &mut C,
        build_index: impl FnOnce(
            &mut C,
            ResourceImageSources<'input>,
            usize,
        ) -> Result<RetainedStorage<Vec<u32>>, E>,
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
        let image_sources = ResourceImageSources {
            images: input.images(),
            resources,
        };
        let mut entries = [(
            ImageResourceRange {
                resource: ResourceIdentityLocalId::new(0),
                start: 0,
                end: 0,
            },
            0,
        ); INLINE_RESOURCE_IMAGES];
        let mut inline_count = 0;
        let mut resource_image_count = 0;
        let mut needs_index = false;
        // Transform and strength occupy six inline numeric cells per binding.
        let mut semantic_cells = mul(rows[3], 6)?;
        require_cells(semantic_cells)?;
        for (image_index, &image) in input.images().iter().enumerate() {
            let (image_bytes, text_bytes, key) = control
                .run_copy_unit(|| {
                    let ResolvedImage { bytes, media, key } =
                        resolve_image_payload(image_index, image, resources)?;
                    Ok((
                        length(bytes.len())?,
                        match media {
                            Presence::Absent => 0,
                            Presence::Present(media) => length(media.as_str().len())?,
                        },
                        key,
                    ))
                })
                .map_err(AppearanceAuthoringFailure::Control)?
                .map_err(AppearanceAuthoringFailure::Semantic)?;
            payloads[1] = add(payloads[1], text_bytes)?;
            semantic_cells = add(semantic_cells, add(image_bytes, text_bytes)?)?;
            require_cells(semantic_cells)?;
            if let Some(key) = key {
                resource_image_count += 1;
                if !needs_index
                    && !entries[..inline_count]
                        .iter()
                        .any(|&(range, _)| range == key)
                {
                    if let Some(entry) = entries.get_mut(inline_count) {
                        *entry = (key, image_index as u32);
                        inline_count += 1;
                    } else {
                        needs_index = true;
                    }
                }
            } else {
                payloads[0] = add(payloads[0], image_bytes)?;
            }
        }
        let resource_images = if needs_index {
            let sorted = build_index(control, image_sources, resource_image_count)?;
            let mut previous = None;
            for &row in sorted.as_ref() {
                let key = control
                    .run_copy_unit(|| image_sources.key(row))
                    .map_err(AppearanceAuthoringFailure::Control)?;
                if previous != Some(key) {
                    payloads[0] = add(payloads[0], length(key.end - key.start)?)?;
                    previous = Some(key);
                }
            }
            ResourceImages::Sorted(sorted)
        } else {
            for (key, _) in &entries[..inline_count] {
                payloads[0] = add(payloads[0], length(key.end - key.start)?)?;
            }
            ResourceImages::Inline {
                entries,
                len: inline_count,
            }
        };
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
            image_sources,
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
    ) -> Result<ResolvedImage<'input>, AppearanceAuthoringSemanticError> {
        resolve_image_payload(image, authored, self.image_sources.resources)
    }

    pub(super) fn first_resource_image(&self, key: ImageResourceRange) -> Option<usize> {
        self.resource_images
            .first(key, self.image_sources)
            .map(|row| row as usize)
    }

    pub(super) fn image_write_cost(&self, authored: ImageAuthoring<'_>) -> u16 {
        match &self.resource_images {
            ResourceImages::Sorted(rows) if authored.resource().is_some() => {
                (usize::BITS - rows.as_ref().len().leading_zeros()) as u16 + 2
            }
            _ => 1,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ResolvedImage<'input> {
    pub(super) bytes: &'input [u8],
    pub(super) media: Presence<&'input ExtensionMediaType>,
    pub(super) key: Option<ImageResourceRange>,
}

fn resolve_image_payload<'input>(
    image: usize,
    authored: ImageAuthoring<'input>,
    resources: &'input [ObservedResourceAuthoring<'input>],
) -> Result<ResolvedImage<'input>, AppearanceAuthoringSemanticError> {
    match authored.payload() {
        ImagePayloadAuthoring::Encoded { bytes, media_type } => Ok(ResolvedImage {
            bytes,
            media: media_type,
            key: None,
        }),
        ImagePayloadAuthoring::SessionResource {
            resource,
            range,
            media_type,
        } => {
            let index = usize::try_from(resource.index()).map_err(|_| overflow())?;
            let row = resources.get(index).ok_or(
                AppearanceAuthoringSemanticError::ImageResourceOutOfRange {
                    image,
                    resource: resource.index(),
                    resource_count: resources.len(),
                },
            )?;
            let snapshot = row.snapshot_bytes().ok_or(
                AppearanceAuthoringSemanticError::ImageResourceSnapshotAbsent {
                    image,
                    resource: resource.index(),
                },
            )?;
            let (start, end) = range.unwrap_or((0, snapshot.len()));
            let bytes = snapshot.get(start..end).ok_or(
                AppearanceAuthoringSemanticError::ImageResourceRangeOutOfBounds {
                    image,
                    resource: resource.index(),
                    start,
                    end,
                    snapshot_bytes: snapshot.len(),
                },
            )?;
            Ok(ResolvedImage {
                bytes,
                media: media_type,
                key: Some(ImageResourceRange {
                    resource,
                    start,
                    end,
                }),
            })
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
