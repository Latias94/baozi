//! Actual inline spatial writes with factual capacity admission.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError, allocate, backing_totals, capacity,
    count_work, finish, push,
};
use crate::entity::{CameraProjection, LightDefinition};

use super::construction::SpatialConstruction;
use super::{SpatialAuthoringSemanticError, SpatialStorage};

#[derive(Debug, thiserror::Error)]
pub(in crate::canonical_scene::store) enum SpatialStorageBuildError<E> {
    #[error(transparent)]
    Semantic(#[from] SpatialAuthoringSemanticError),
    #[error(transparent)]
    Storage(#[from] TypedStorageBuildError<E>),
}

/// One inline space action and one action per camera/light row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct SpatialStorageShape {
    cameras: CapacityPlan,
    lights: CapacityPlan,
}

impl SpatialStorageShape {
    pub(in crate::canonical_scene::store) fn for_storage(
        source: &SpatialStorage,
    ) -> Result<Self, StorePlanError> {
        Self::for_shape(
            u32::try_from(source.cameras.len()).map_err(|_| StorePlanError::SizeOverflow)?,
            u32::try_from(source.lights.len()).map_err(|_| StorePlanError::SizeOverflow)?,
        )
    }

    pub(in crate::canonical_scene::store) fn for_shape(
        cameras: u32,
        lights: u32,
    ) -> Result<Self, StorePlanError> {
        Ok(Self {
            cameras: capacity::<CameraProjection>(u64::from(cameras))?,
            lights: capacity::<LightDefinition>(u64::from(lights))?,
        })
    }

    pub(in crate::canonical_scene::store) const fn capacities(self) -> [CapacityPlan; 2] {
        [self.cameras, self.lights]
    }

    pub(in crate::canonical_scene::store) fn camera_count(self) -> u32 {
        self.cameras.desired_capacity() as u32
    }

    pub(in crate::canonical_scene::store) fn light_count(self) -> u32 {
        self.lights.desired_capacity() as u32
    }

    pub(in crate::canonical_scene::store) fn work(self) -> Result<u64, StorePlanError> {
        count_work(self.capacities())?
            .checked_add(1)
            .ok_or(StorePlanError::SizeOverflow)
    }

    /// Initialized storage header plus typed rows.
    /// Allocator spare capacity and retained-owner infrastructure are admitted separately.
    pub(in crate::canonical_scene::store) fn canonical_bytes(self) -> Result<u64, StorePlanError> {
        [
            (
                self.cameras.desired_capacity(),
                std::mem::size_of::<CameraProjection>(),
            ),
            (
                self.lights.desired_capacity(),
                std::mem::size_of::<LightDefinition>(),
            ),
        ]
        .into_iter()
        .try_fold(
            std::mem::size_of::<SpatialStorage>() as u64,
            |sum, (count, size)| {
                let bytes = u64::try_from(count)
                    .ok()
                    .and_then(|count| count.checked_mul(size as u64))
                    .ok_or(StorePlanError::SizeOverflow)?;
                sum.checked_add(bytes).ok_or(StorePlanError::SizeOverflow)
            },
        )
    }
}

impl SpatialConstruction<'_> {
    /// The retained lane admits both actual Vec capacities and the inline owner first.
    pub(in crate::canonical_scene::store) fn build<C: TypedStorageBuildControl>(
        self,
        mut control: C,
    ) -> Result<(SpatialStorage, u64, u64), SpatialStorageBuildError<C::Error>> {
        let shape = self.storage_shape();
        let mut cameras = allocate(shape.cameras)?;
        let mut lights = allocate(shape.lights)?;
        let space = control
            .run_unit(|| {
                let source = self.input.scene_space();
                source
                    .validate()
                    .map_err(SpatialAuthoringSemanticError::InvalidSceneSpace)?;
                Ok::<_, SpatialAuthoringSemanticError>(source.clone())
            })
            .map_err(TypedStorageBuildError::Control)??;
        for &camera in self.input.cameras() {
            push(&mut cameras, shape.cameras, camera, &mut control)?;
        }
        for &light in self.input.lights() {
            push(&mut lights, shape.lights, light, &mut control)?;
        }
        let (bytes, allocations) = backing_totals([
            finish(&cameras, shape.cameras)?,
            finish(&lights, shape.lights)?,
        ])?;
        Ok((
            SpatialStorage {
                space,
                cameras,
                lights,
            },
            bytes,
            allocations,
        ))
    }
}
