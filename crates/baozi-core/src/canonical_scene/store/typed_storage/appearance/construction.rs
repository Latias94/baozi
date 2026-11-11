//! Constant-size appearance measurement bound to the original input and snapshots.

use baozi_operation::StorePlanError;

use crate::canonical_scene::store::production::input::ResourceSnapshotAuthoringTable;
use crate::canonical_scene::store::production::input::appearance::{
    AppearanceAuthoringBatch, ImageAuthoring, ImagePayloadAuthoring,
};
use crate::canonical_scene::store::production::{CanonicalAuthoringControl, Presence};
use crate::extension::ExtensionMediaType;
use crate::{SCENE_VALIDATION_POLL_INTERVAL, SceneValidationLimits, SceneValidationWork};

use super::build::AppearanceStoragePlan;
use super::{
    AppearanceAuthoringFailure, AppearanceAuthoringLimit, AppearanceAuthoringSemanticError,
};

/// Borrows remain live through both actual owner writes. No resolved-slice cache,
/// source permutation, reservation, or independently pairable build plan is retained.
#[derive(Debug)]
pub(in crate::canonical_scene::store) struct AppearanceConstruction<'input> {
    pub(super) input: AppearanceAuthoringBatch<'input>,
    resource_snapshots: ResourceSnapshotAuthoringTable<'input>,
    pub(super) shape: AppearanceStoragePlan,
    semantic_cells: u64,
}

impl<'input> AppearanceConstruction<'input> {
    pub(in crate::canonical_scene::store) fn measure<C: CanonicalAuthoringControl>(
        input: AppearanceAuthoringBatch<'input>,
        resource_snapshots: ResourceSnapshotAuthoringTable<'input>,
        limits: SceneValidationLimits,
        control: &mut C,
    ) -> Result<Self, AppearanceAuthoringFailure<C::Error>> {
        control
            .poll()
            .map_err(AppearanceAuthoringFailure::Control)?;
        validate_resource_snapshot_table(resource_snapshots)?;
        let rows = [
            collection_count(input.images().len(), "images")?,
            collection_count(input.samplers().len(), "samplers")?,
            collection_count(input.textures().len(), "textures")?,
            collection_count(input.bindings().len(), "material bindings")?,
            collection_count(input.materials().len(), "materials")?,
        ];
        let mut payloads = [0; 2];
        // Transform and strength occupy six inline numeric cells per binding.
        let mut semantic_cells = mul(rows[3], 6)?;
        check_shape(rows, payloads, semantic_cells, limits)?;
        let mut meter = DescriptorMeter {
            control,
            maximum: limits.max_work(),
            work: 0,
        };
        for (image_index, &image) in input.images().iter().enumerate() {
            let (image_bytes, text_bytes) = meter.unit(|| {
                let (bytes, media) = resolve_image_payload(image_index, image, resource_snapshots)?;
                Ok((
                    length(bytes.len())?,
                    match media {
                        Presence::Absent => 0,
                        Presence::Present(media) => length(media.as_str().len())?,
                    },
                ))
            })?;
            payloads[0] = add(payloads[0], image_bytes)?;
            payloads[1] = add(payloads[1], text_bytes)?;
            semantic_cells = add(semantic_cells, add(image_bytes, text_bytes)?)?;
            check_shape(rows, payloads, semantic_cells, limits)?;
        }
        for binding in input.bindings() {
            let text_bytes = meter.unit(|| {
                binding
                    .semantics()
                    .source_key()
                    .map_or(Ok(0), |key| length(key.as_str().len()))
            })?;
            payloads[1] = add(payloads[1], text_bytes)?;
            semantic_cells = add(semantic_cells, text_bytes)?;
            check_shape(rows, payloads, semantic_cells, limits)?;
        }
        for material in input.materials() {
            let (text_bytes, numeric_cells) = meter.unit(|| {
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
            })?;
            payloads[1] = add(payloads[1], text_bytes)?;
            semantic_cells = add(semantic_cells, add(text_bytes, numeric_cells)?)?;
            check_shape(rows, payloads, semantic_cells, limits)?;
        }
        let shape = check_shape(rows, payloads, semantic_cells, limits)?;
        meter
            .control
            .poll()
            .map_err(AppearanceAuthoringFailure::Control)?;
        Ok(Self {
            input,
            resource_snapshots,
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

    pub(in crate::canonical_scene::store) fn reference_count(&self) -> u64 {
        self.edge_count()
    }

    pub(in crate::canonical_scene::store) const fn semantic_cell_count(&self) -> u64 {
        self.semantic_cells
    }

    pub(in crate::canonical_scene::store) fn canonical_bytes(&self) -> u64 {
        self.shape
            .canonical_bytes()
            .expect("appearance measurement checks initialized footprint arithmetic")
    }

    /// Measurement descriptors, actual row writes, and actual payload writes.
    /// Final destination relations are computed separately from actual rows.
    pub(in crate::canonical_scene::store) fn construction_work(&self) -> u64 {
        construction_work(self.shape)
            .expect("appearance measurement checks construction work arithmetic")
    }

    pub(in crate::canonical_scene::store) const fn scratch_bytes(&self) -> u64 {
        0
    }

    /// Capacity facts are observable, but only this bound construction can write.
    pub(in crate::canonical_scene::store) const fn storage_plan(&self) -> AppearanceStoragePlan {
        self.shape
    }

    pub(super) fn resolve_image(
        &self,
        image: usize,
    ) -> Result<
        (&'input [u8], Presence<&'input ExtensionMediaType>),
        AppearanceAuthoringSemanticError,
    > {
        let authored = self.input.images().get(image).copied().ok_or(
            AppearanceAuthoringSemanticError::AccountingOverflow {
                dimension: "bound appearance image index",
            },
        )?;
        resolve_image_payload(image, authored, self.resource_snapshots)
    }
}

struct DescriptorMeter<'control, C> {
    control: &'control mut C,
    maximum: u64,
    work: u64,
}

impl<C: CanonicalAuthoringControl> DescriptorMeter<'_, C> {
    fn unit<T: Copy>(
        &mut self,
        action: impl Fn() -> Result<T, AppearanceAuthoringSemanticError> + Copy,
    ) -> Result<T, AppearanceAuthoringFailure<C::Error>> {
        let next = add(self.work, 1)?;
        require_limit(AppearanceAuthoringLimit::Work, next, self.maximum)?;
        let result = self
            .control
            .run_copy_unit(SceneValidationWork::Traversal, action)
            .map_err(AppearanceAuthoringFailure::Control)?;
        self.work = next;
        let result = result.map_err(AppearanceAuthoringFailure::Semantic)?;
        if next.is_multiple_of(SCENE_VALIDATION_POLL_INTERVAL) {
            self.control
                .poll()
                .map_err(AppearanceAuthoringFailure::Control)?;
        }
        Ok(result)
    }
}

fn check_shape(
    rows: [u64; 5],
    payloads: [u64; 2],
    semantic_cells: u64,
    limits: SceneValidationLimits,
) -> Result<AppearanceStoragePlan, AppearanceAuthoringSemanticError> {
    let entities = rows.into_iter().try_fold(0, add)?;
    let relations = mul(add(rows[2], rows[3])?, 2)?;
    for (limit, actual, maximum) in [
        (
            AppearanceAuthoringLimit::Entities,
            entities,
            limits.max_entities(),
        ),
        (
            AppearanceAuthoringLimit::Edges,
            relations,
            limits.max_edges(),
        ),
        (
            AppearanceAuthoringLimit::References,
            relations,
            limits.max_references(),
        ),
        (
            AppearanceAuthoringLimit::SemanticCells,
            semantic_cells,
            limits.max_payload_cells(),
        ),
    ] {
        require_limit(limit, actual, maximum)?;
    }
    let shape = AppearanceStoragePlan::for_shape(rows, payloads).map_err(plan_error)?;
    require_limit(
        AppearanceAuthoringLimit::CanonicalBytes,
        shape.canonical_bytes().map_err(plan_error)?,
        limits.max_canonical_bytes(),
    )?;
    require_limit(
        AppearanceAuthoringLimit::Work,
        construction_work(shape).map_err(plan_error)?,
        limits.max_work(),
    )?;
    Ok(shape)
}

fn construction_work(shape: AppearanceStoragePlan) -> Result<u64, StorePlanError> {
    let payload_work = shape.payload_work()?;
    shape
        .descriptor_work()
        .checked_add(shape.rows_work()?)
        .and_then(|work| work.checked_add(payload_work))
        .ok_or(StorePlanError::SizeOverflow)
}

fn validate_resource_snapshot_table(
    snapshots: ResourceSnapshotAuthoringTable<'_>,
) -> Result<(), AppearanceAuthoringSemanticError> {
    let snapshot_count = snapshots.snapshots().len();
    let resource_count = snapshots.resource_count();
    if snapshot_count == 0 || snapshot_count == resource_count {
        Ok(())
    } else {
        Err(
            AppearanceAuthoringSemanticError::ResourceSnapshotCardinalityMismatch {
                snapshot_count,
                resource_count,
            },
        )
    }
}

fn resolve_image_payload<'input>(
    image: usize,
    authored: ImageAuthoring<'input>,
    snapshots: ResourceSnapshotAuthoringTable<'input>,
) -> Result<(&'input [u8], Presence<&'input ExtensionMediaType>), AppearanceAuthoringSemanticError>
{
    match authored.payload() {
        ImagePayloadAuthoring::Encoded { bytes, media_type } => Ok((bytes, media_type)),
        ImagePayloadAuthoring::SessionResource {
            resource,
            media_type,
        } => {
            let index = usize::try_from(resource.index()).map_err(|_| overflow())?;
            if index >= snapshots.resource_count() {
                return Err(AppearanceAuthoringSemanticError::ImageResourceOutOfRange {
                    image,
                    resource: resource.index(),
                    resource_count: snapshots.resource_count(),
                });
            }
            let bytes = snapshots.snapshots().get(index).map(|row| row.bytes());
            match bytes {
                Some(Presence::Present(bytes)) => Ok((bytes, media_type)),
                Some(Presence::Absent) | None => Err(
                    AppearanceAuthoringSemanticError::ImageResourceSnapshotAbsent {
                        image,
                        resource: resource.index(),
                    },
                ),
            }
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
