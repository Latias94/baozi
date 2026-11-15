//! Read-only effect discovery before a canonical edit invocation exists.

#![allow(
    clippy::result_large_err,
    reason = "resource failures propagate inline without rejection-path allocation"
)]

use super::{PreparationCause, Selection, TangentPolicy, TrianglePreparationOptions};
use crate::operation::RuntimePostProcessControl;
use crate::{
    ExistingNormals, ExistingTangents, PostProcessDimension, PostProcessResourceEvidence,
    SceneEditLimitUnit,
};
use baozi_core::{AttributeSemanticRef, PrimitiveRef, TopologyKind, ValidatedScene};
use baozi_operation::{CapacityPlan, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, StoreRuntimeError};

pub(super) struct Host {
    control: RuntimePostProcessControl,
    maximum: u64,
    attempted: u64,
    consumed: u64,
    peak_staging: u64,
    debt: u16,
}

struct SelectionStorage<'scene> {
    values: Vec<PrimitiveRef<'scene>>,
}

impl Drop for SelectionStorage<'_> {
    fn drop(&mut self) {
        let values = std::mem::take(&mut self.values);
        #[cfg(test)]
        let released = (values.as_ptr() as usize, values.len(), values.capacity());
        drop(values);
        #[cfg(test)]
        super::cleanup_tests::record(super::cleanup_tests::Event::PreparationSelectionDropped {
            address: released.0,
            len: released.1,
            capacity: released.2,
        });
    }
}

impl Host {
    #[inline(always)]
    pub(super) fn new(control: RuntimePostProcessControl, maximum: u64) -> Self {
        Self {
            control,
            maximum,
            attempted: 0,
            consumed: 0,
            peak_staging: 0,
            debt: 0,
        }
    }

    #[inline(always)]
    fn unit<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, PreparationCause> {
        if usize::from(self.debt) == MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS {
            self.control
                .checkpoint()
                .map_err(StoreRuntimeError::<PostProcessDimension>::Control)?;
            self.debt = 0;
        }
        self.attempted = self.attempted.checked_add(1).ok_or(StoreRuntimeError::<
            PostProcessDimension,
        >::Plan(
            baozi_operation::StorePlanError::SizeOverflow,
        ))?;
        if self.attempted > self.maximum {
            return Err(PreparationCause::Limit {
                resource: "preparation work",
                unit: SceneEditLimitUnit::WorkActions,
                actual: self.attempted,
                maximum: self.maximum,
            });
        }
        let value = action();
        self.consumed += 1;
        self.debt += 1;
        Ok(value)
    }

    #[inline(always)]
    pub(super) fn inspect(
        &mut self,
        scene: &ValidatedScene,
        selection: Selection<'_>,
        options: TrianglePreparationOptions,
    ) -> Result<bool, PreparationCause> {
        self.control
            .checkpoint()
            .map_err(StoreRuntimeError::<PostProcessDimension>::Control)?;
        let targets = match selection {
            Selection::Scene => {
                let topologies = scene.topologies();
                if !topologies.has_surfaces() {
                    return Ok(false);
                }
                if options.normals.is_none()
                    && options.tangents == TangentPolicy::Preserve
                    && !topologies.contains(TopologyKind::TriangleStrip)
                    && !topologies.contains(TopologyKind::TriangleFan)
                    && !topologies.contains(TopologyKind::Polygons)
                {
                    return Ok(false);
                }
                let mut primitives = super::input::scene_primitives(scene);
                while let Some(primitive) = self.unit(|| primitives.next())? {
                    if self.needs_edit(primitive, selection, options)? {
                        return Ok(true);
                    }
                }
                return Ok(false);
            }
            Selection::Explicit(targets) => targets,
        };
        match targets {
            [] => Ok(false),
            [target] => {
                let primitive = self
                    .unit(|| scene.primitive(*target))?
                    .map_err(PreparationCause::Target)?;
                self.needs_edit(primitive, selection, options)
            }
            _ => {
                let mut previous = None;
                let mut ordered = true;
                for &target in targets {
                    ordered &= self
                        .unit(|| {
                            scene.primitive(target).map(|primitive| {
                                let current = primitive.id();
                                let follows = previous.is_none_or(|old| old < current);
                                previous = Some(current);
                                follows
                            })
                        })?
                        .map_err(PreparationCause::Target)?;
                }
                if ordered {
                    for &target in targets {
                        let primitive = self
                            .unit(|| scene.primitive(target))?
                            .map_err(PreparationCause::Target)?;
                        if self.needs_edit(primitive, selection, options)? {
                            return Ok(true);
                        }
                    }
                    return Ok(false);
                }
                let plan = CapacityPlan::for_type::<PrimitiveRef<'_>>(0, 0, targets.len())
                    .map_err(|cause| {
                        StoreRuntimeError::<PostProcessDimension>::Plan(cause.into())
                    })?;
                let bytes = plan.envelope_delta_bytes().map_err(|cause| {
                    StoreRuntimeError::<PostProcessDimension>::Plan(cause.into())
                })?;
                if bytes > options.budgets.storage_bytes {
                    return Err(PreparationCause::Limit {
                        resource: "preparation selection",
                        unit: SceneEditLimitUnit::Bytes,
                        actual: bytes,
                        maximum: options.budgets.storage_bytes,
                    });
                }
                self.control
                    .checkpoint()
                    .map_err(StoreRuntimeError::<PostProcessDimension>::Control)?;
                let mut selected = SelectionStorage { values: Vec::new() };
                self.unit(|| {
                    selected
                        .values
                        .try_reserve_exact(plan.allocator_additional())
                })?
                .map_err(|_| StoreRuntimeError::<PostProcessDimension>::AllocationFailed)?;
                self.peak_staging =
                    plan.finish(0, selected.values.capacity())
                        .map_err(|cause| {
                            StoreRuntimeError::<PostProcessDimension>::Plan(cause.into())
                        })?;
                if self.peak_staging > options.budgets.storage_bytes {
                    return Err(PreparationCause::Limit {
                        resource: "preparation selection",
                        unit: SceneEditLimitUnit::Bytes,
                        actual: self.peak_staging,
                        maximum: options.budgets.storage_bytes,
                    });
                }
                for &target in targets {
                    let primitive = self
                        .unit(|| scene.primitive(target))?
                        .map_err(PreparationCause::Target)?;
                    self.unit(|| selected.values.push(primitive))?;
                }
                self.sort(&mut selected.values)?;
                for pair in selected.values.windows(2) {
                    if self.unit(|| pair[0].id() == pair[1].id())? {
                        return Err(PreparationCause::DuplicateTarget);
                    }
                }
                for &primitive in &selected.values {
                    if self.needs_edit(primitive, selection, options)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    #[inline(always)]
    fn needs_edit(
        &mut self,
        primitive: PrimitiveRef<'_>,
        selection: Selection<'_>,
        options: TrianglePreparationOptions,
    ) -> Result<bool, PreparationCause> {
        let (topology, empty) = self.unit(|| {
            let topology = primitive.topology();
            let check_faces = topology != TopologyKind::TriangleList
                || options.normals.is_some()
                || options.tangents != TangentPolicy::Preserve;
            (topology, check_faces && primitive.face_count() == 0)
        })?;
        if !selection.prepares(topology, options.lowering)? || empty {
            return Ok(false);
        }
        if topology != TopologyKind::TriangleList {
            return Ok(true);
        }
        if options.normals.is_none() && options.tangents == TangentPolicy::Preserve {
            return Ok(false);
        }
        let (mut normals, mut tangents) = (false, false);
        let mut attributes = primitive.attributes();
        while let Some(semantic) =
            self.unit(|| attributes.next().map(|attribute| attribute.semantic()))?
        {
            match semantic {
                AttributeSemanticRef::Position => {}
                AttributeSemanticRef::Normal => normals = true,
                AttributeSemanticRef::Tangent => tangents = true,
                _ => break,
            }
        }
        Ok(options
            .normals
            .is_some_and(|normal| !normals || normal.existing == ExistingNormals::Replace)
            || match options.tangents {
                TangentPolicy::Preserve => false,
                TangentPolicy::Remove => tangents,
                TangentPolicy::Generate(options) => {
                    !tangents || options.existing == ExistingTangents::Replace
                }
            })
    }

    fn sort(&mut self, values: &mut [PrimitiveRef<'_>]) -> Result<(), PreparationCause> {
        let len = values.len();
        for root in (0..values.len() / 2).rev() {
            self.sift(values, root, len)?;
        }
        for end in (1..values.len()).rev() {
            self.unit(|| values.swap(0, end))?;
            self.sift(values, 0, end)?;
        }
        Ok(())
    }

    fn sift(
        &mut self,
        values: &mut [PrimitiveRef<'_>],
        mut root: usize,
        end: usize,
    ) -> Result<(), PreparationCause> {
        while let Some(left) = root
            .checked_mul(2)
            .and_then(|n| n.checked_add(1))
            .filter(|&n| n < end)
        {
            let child =
                if left + 1 < end && self.unit(|| values[left].id() < values[left + 1].id())? {
                    left + 1
                } else {
                    left
                };
            if !self.unit(|| values[root].id() < values[child].id())? {
                break;
            }
            self.unit(|| values.swap(root, child))?;
            root = child;
        }
        Ok(())
    }

    #[inline(always)]
    pub(super) fn into_parts(self) -> (RuntimePostProcessControl, PostProcessResourceEvidence) {
        (
            self.control,
            PostProcessResourceEvidence::preparation(
                self.attempted,
                self.consumed,
                self.peak_staging,
            ),
        )
    }
}
