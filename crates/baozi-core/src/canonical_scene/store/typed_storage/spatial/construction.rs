//! Constant-size descriptor facts bound only to the original spatial input.

use baozi_operation::StorePlanError;

use crate::canonical_scene::store::production::CanonicalAuthoringControl;
use crate::canonical_scene::store::production::input::spatial::SpatialAuthoringBatch;
use crate::entity::{CameraProjection, LightKindCategory};
use crate::{SCENE_VALIDATION_POLL_INTERVAL, SceneValidationLimits, SceneValidationWork};

use super::build::SpatialStorageShape;
use super::{SpatialAuthoringFailure, SpatialAuthoringLimit, SpatialAuthoringSemanticError};

#[derive(Debug, Clone, Copy)]
struct SpatialShape {
    storage: SpatialStorageShape,
    semantic_cells: u64,
}

/// No node input, placement arrays, reservation, or row directory is retained.
#[derive(Debug)]
pub(in crate::canonical_scene::store) struct SpatialConstruction<'input> {
    pub(super) input: SpatialAuthoringBatch<'input>,
    shape: SpatialShape,
}

impl<'input> SpatialConstruction<'input> {
    pub(in crate::canonical_scene::store) fn measure<C: CanonicalAuthoringControl>(
        input: SpatialAuthoringBatch<'input>,
        limits: SceneValidationLimits,
        control: &mut C,
    ) -> Result<Self, SpatialAuthoringFailure<C::Error>> {
        control.poll().map_err(SpatialAuthoringFailure::Control)?;
        let camera_count = collection_count(input.cameras().len(), "cameras")?;
        let light_count = collection_count(input.lights().len(), "lights")?;
        let storage =
            SpatialStorageShape::for_shape(camera_count, light_count).map_err(plan_error)?;
        require_limit(
            SpatialAuthoringLimit::Entities,
            u64::from(camera_count) + u64::from(light_count),
            limits.max_entities(),
        )?;
        require_limit(
            SpatialAuthoringLimit::CanonicalBytes,
            storage.canonical_bytes().map_err(plan_error)?,
            limits.max_canonical_bytes(),
        )?;
        require_limit(
            SpatialAuthoringLimit::Work,
            construction_work(storage).map_err(plan_error)?,
            limits.max_work(),
        )?;
        // SceneSpace and camera/light optional fields affect logical cell cardinalities.
        // Actual public-space validity belongs to the receiving writer.
        let mut semantic_cells = 7 + u64::from(input.scene_space().unit_scale_to_meters.is_some());
        require_limit(
            SpatialAuthoringLimit::SemanticCells,
            semantic_cells,
            limits.max_payload_cells(),
        )?;
        let mut work = 0_u64;
        for camera in input.cameras() {
            let cells = control
                .run_copy_unit(SceneValidationWork::Traversal, || {
                    let optional = match *camera {
                        CameraProjection::Perspective(projection) => {
                            u64::from(projection.aspect_ratio().is_some())
                                + u64::from(projection.far().is_some())
                        }
                        CameraProjection::Orthographic(_) => 2,
                    };
                    7 + optional
                })
                .map_err(SpatialAuthoringFailure::Control)?;
            semantic_cells = add(semantic_cells, cells)?;
            require_limit(
                SpatialAuthoringLimit::SemanticCells,
                semantic_cells,
                limits.max_payload_cells(),
            )?;
            work += 1;
            if work.is_multiple_of(SCENE_VALIDATION_POLL_INTERVAL) {
                control.poll().map_err(SpatialAuthoringFailure::Control)?;
            }
        }
        for light in input.lights() {
            let cells = control
                .run_copy_unit(SceneValidationWork::Traversal, || {
                    let kind = light.kind();
                    let optional = match kind.category() {
                        LightKindCategory::Directional => 0,
                        LightKindCategory::Point => u64::from(kind.range().is_some()),
                        LightKindCategory::Spot => 2 + u64::from(kind.range().is_some()),
                    };
                    9 + optional
                })
                .map_err(SpatialAuthoringFailure::Control)?;
            semantic_cells = add(semantic_cells, cells)?;
            require_limit(
                SpatialAuthoringLimit::SemanticCells,
                semantic_cells,
                limits.max_payload_cells(),
            )?;
            work += 1;
            if work.is_multiple_of(SCENE_VALIDATION_POLL_INTERVAL) {
                control.poll().map_err(SpatialAuthoringFailure::Control)?;
            }
        }
        control.poll().map_err(SpatialAuthoringFailure::Control)?;
        Ok(Self {
            input,
            shape: SpatialShape {
                storage,
                semantic_cells,
            },
        })
    }

    pub(in crate::canonical_scene::store) const fn storage_shape(&self) -> SpatialStorageShape {
        self.shape.storage
    }

    pub(in crate::canonical_scene::store) fn camera_count(&self) -> u32 {
        self.shape.storage.camera_count()
    }

    pub(in crate::canonical_scene::store) fn light_count(&self) -> u32 {
        self.shape.storage.light_count()
    }

    pub(in crate::canonical_scene::store) fn entity_count(&self) -> u64 {
        u64::from(self.camera_count()) + u64::from(self.light_count())
    }

    /// Placements are counted exactly once by NodeConstruction descriptors.
    pub(in crate::canonical_scene::store) const fn edge_count(&self) -> u64 {
        0
    }

    pub(in crate::canonical_scene::store) const fn reference_count(&self) -> u64 {
        0
    }

    pub(in crate::canonical_scene::store) const fn semantic_cell_count(&self) -> u64 {
        self.shape.semantic_cells
    }

    pub(in crate::canonical_scene::store) fn canonical_bytes(&self) -> u64 {
        self.shape
            .storage
            .canonical_bytes()
            .expect("spatial measurement checks footprint arithmetic")
    }

    /// One optional-field descriptor per definition, then space and definition writes.
    pub(in crate::canonical_scene::store) fn construction_work(&self) -> u64 {
        construction_work(self.shape.storage)
            .expect("spatial measurement checks construction work arithmetic")
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn measurement_work(&self) -> u64 {
        self.entity_count()
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn build_work(&self) -> u64 {
        self.shape
            .storage
            .work()
            .expect("spatial measurement checks writer work arithmetic")
    }

    pub(in crate::canonical_scene::store) const fn scratch_bytes(&self) -> u64 {
        0
    }
}

fn construction_work(shape: SpatialStorageShape) -> Result<u64, StorePlanError> {
    shape
        .work()?
        .checked_add(u64::from(shape.camera_count()) + u64::from(shape.light_count()))
        .ok_or(StorePlanError::SizeOverflow)
}

fn collection_count(
    count: usize,
    collection: &'static str,
) -> Result<u32, SpatialAuthoringSemanticError> {
    u32::try_from(count)
        .map_err(|_| SpatialAuthoringSemanticError::CountDomainTooLarge { collection })
}

fn add(left: u64, right: u64) -> Result<u64, SpatialAuthoringSemanticError> {
    left.checked_add(right)
        .ok_or(SpatialAuthoringSemanticError::AccountingOverflow {
            dimension: "spatial descriptor cells",
        })
}

fn plan_error(_: StorePlanError) -> SpatialAuthoringSemanticError {
    SpatialAuthoringSemanticError::AccountingOverflow {
        dimension: "spatial storage shape",
    }
}

fn require_limit(
    limit: SpatialAuthoringLimit,
    actual: u64,
    maximum: u64,
) -> Result<(), SpatialAuthoringSemanticError> {
    if actual <= maximum {
        Ok(())
    } else {
        Err(SpatialAuthoringSemanticError::LimitExceeded {
            limit,
            actual,
            maximum,
        })
    }
}
