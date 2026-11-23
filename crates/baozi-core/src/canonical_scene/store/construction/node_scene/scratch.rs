//! Scoped backing for the actual destination-relation algorithms.

use std::fmt::Debug;

use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreReservation, StoreOutputExecution,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StorePlanError, StoreRuntimeError,
};

use crate::canonical_scene::store::typed_storage::SceneTables;
use crate::canonical_scene::store::typed_storage::animation::validation::{
    AnimationValidationScratch, AnimationValidationScratchRequirements,
};
use crate::canonical_scene::store::typed_storage::deformation::relations::{
    DeformationRelationRequirements, DeformationRelationScratch, PaletteJointLocation,
};
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;

/// These are actual allocation capacities, scoped to one relation invocation.
/// No work schedule or table-count directory survives in the Scene.
pub(in crate::canonical_scene::store) fn relation_scratch_capacities(
    tables: &SceneTables,
    deformation: DeformationRelationRequirements,
) -> Result<([CapacityPlan; 5], u64), StorePlanError> {
    let animation_marks = if let Some(animation) = &tables.animation {
        AnimationValidationScratchRequirements::try_new(
            animation.as_ref().channels.len(),
            tables.nodes.authored_node_count(),
            tables.geometry.mesh_instances().len(),
        )
        .ok_or(StorePlanError::SizeOverflow)?
        .target_marks
    } else {
        0
    };
    let capacities = [
        capacity::<u32>(tables.spatial.cameras.len())?,
        capacity::<u32>(tables.spatial.lights.len())?,
        capacity::<Option<PaletteJointLocation>>(deformation.palette_maxima)?,
        capacity::<u64>(deformation.uniqueness_marks)?,
        capacity::<u32>(animation_marks)?,
    ];
    let bytes = capacities
        .iter()
        .try_fold(0_u64, |sum, plan| {
            sum.checked_add(plan.envelope_delta_bytes())
        })
        .ok_or(StorePlanError::SizeOverflow)?;
    Ok((capacities, bytes))
}

/// Buffers precede their reservation, so physical destruction precedes refund on every exit.
pub(in crate::canonical_scene::store) struct ScopedSceneRelationScratch<R> {
    camera_placements: Vec<u32>,
    light_placements: Vec<u32>,
    deformation_palette_maxima: Vec<Option<PaletteJointLocation>>,
    deformation_uniqueness_marks: Vec<u64>,
    animation_target_marks: Vec<u32>,
    capacities: [CapacityPlan; 5],
    _reservation: R,
}

pub(in crate::canonical_scene::store) struct SceneRelationScratch<'scratch> {
    pub(in crate::canonical_scene::store) camera_placements: &'scratch mut [u32],
    pub(in crate::canonical_scene::store) light_placements: &'scratch mut [u32],
    pub(in crate::canonical_scene::store) deformation: DeformationRelationScratch<'scratch>,
    pub(in crate::canonical_scene::store) animation: AnimationValidationScratch<'scratch>,
}

impl<O, D> ScopedSceneRelationScratch<RetainedStoreReservation<O, D>>
where
    O: OperationOwner,
    D: Copy + Debug + Send + Sync + 'static,
{
    pub(in crate::canonical_scene::store) fn try_allocate<PP, U>(
        execution: &mut StoreOutputExecution<'_, O, PP, U, D>,
        capacities: [CapacityPlan; 5],
        envelope_bytes: u64,
    ) -> Result<Self, StoreRuntimeError<D>>
    where
        PP: ProgressPhase,
        U: ProgressUnit,
    {
        let (
            (
                camera_placements,
                light_placements,
                deformation_palette_maxima,
                deformation_uniqueness_marks,
                animation_target_marks,
            ),
            reservation,
        ) = execution.build_scratch(envelope_bytes, |execution, reservation| {
            let camera_placements = allocate(capacities[0])?;
            let light_placements = allocate(capacities[1])?;
            let deformation_palette_maxima = allocate(capacities[2])?;
            let deformation_uniqueness_marks = allocate(capacities[3])?;
            let animation_target_marks = allocate(capacities[4])?;
            let bytes = [
                qualified_bytes(capacities[0], &camera_placements)?,
                qualified_bytes(capacities[1], &light_placements)?,
                qualified_bytes(capacities[2], &deformation_palette_maxima)?,
                qualified_bytes(capacities[3], &deformation_uniqueness_marks)?,
                qualified_bytes(capacities[4], &animation_target_marks)?,
            ]
            .into_iter()
            .try_fold(0_u64, |sum, bytes| sum.checked_add(bytes))
            .ok_or(StoreRuntimeError::Plan(StorePlanError::SizeOverflow))?;
            execution.resize(reservation, bytes)?;
            Ok((
                camera_placements,
                light_placements,
                deformation_palette_maxima,
                deformation_uniqueness_marks,
                animation_target_marks,
            ))
        })?;
        Ok(Self {
            camera_placements,
            light_placements,
            deformation_palette_maxima,
            deformation_uniqueness_marks,
            animation_target_marks,
            capacities,
            _reservation: reservation,
        })
    }
}

impl<R> ScopedSceneRelationScratch<R> {
    pub(in crate::canonical_scene::store) fn initialize<C: TypedStorageValidationControl>(
        &mut self,
        control: &mut C,
    ) -> Result<bool, C::Error> {
        for (values, plan) in [
            (&mut self.camera_placements, self.capacities[0]),
            (&mut self.light_placements, self.capacities[1]),
            (&mut self.animation_target_marks, self.capacities[4]),
        ] {
            if !initialize(control, values, plan, 0)? {
                return Ok(false);
            }
        }
        Ok(initialize(
            control,
            &mut self.deformation_palette_maxima,
            self.capacities[2],
            None,
        )? && initialize(
            control,
            &mut self.deformation_uniqueness_marks,
            self.capacities[3],
            0,
        )?)
    }

    pub(in crate::canonical_scene::store) fn view(&mut self) -> SceneRelationScratch<'_> {
        SceneRelationScratch {
            camera_placements: &mut self.camera_placements,
            light_placements: &mut self.light_placements,
            deformation: DeformationRelationScratch::new(
                &mut self.deformation_palette_maxima,
                &mut self.deformation_uniqueness_marks,
            ),
            animation: AnimationValidationScratch::new(&mut self.animation_target_marks),
        }
    }
}

fn capacity<T>(count: usize) -> Result<CapacityPlan, StorePlanError> {
    CapacityPlan::for_type::<T>(0, 0, count).map_err(|_| StorePlanError::SizeOverflow)
}

fn allocate<T, D>(plan: CapacityPlan) -> Result<Vec<T>, StoreRuntimeError<D>> {
    plan.verify_preflight(0, 0)
        .map_err(|_| StoreRuntimeError::Plan(StorePlanError::SizeOverflow))?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(plan.allocator_additional())
        .map_err(|_| StoreRuntimeError::BatchAllocationFailed)?;
    Ok(values)
}

fn qualified_bytes<T, D>(plan: CapacityPlan, values: &Vec<T>) -> Result<u64, StoreRuntimeError<D>> {
    plan.finish(values.len(), values.capacity())
        .map_err(|_| StoreRuntimeError::Plan(StorePlanError::SizeOverflow))
}

fn initialize<C: TypedStorageValidationControl, T: Copy>(
    control: &mut C,
    values: &mut Vec<T>,
    plan: CapacityPlan,
    value: T,
) -> Result<bool, C::Error> {
    if !values.is_empty() || values.capacity() < plan.desired_capacity() {
        return Ok(false);
    }
    for _ in 0..plan.desired_capacity() {
        if control.run_unit(|| values.push(value))? != Some(()) {
            return Ok(false);
        }
    }
    Ok(true)
}
