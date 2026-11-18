//! Read-only effect discovery before a canonical edit invocation exists.

#![allow(
    clippy::result_large_err,
    reason = "resource failures propagate inline without rejection-path allocation"
)]

#[cfg(test)]
use super::input::selection_tests::{self, Leaf};
use super::input::{BoundPrimitive, SpatialBindings, scene_primitives};
use super::{Selection, TangentPolicy, TrianglePreparationOptions};
use crate::operation::runtime::{ActiveRuntime, run_unit};
use crate::operation::{PostProcessOwner, RuntimePostProcessControl};
use crate::{
    PostProcessCause, PostProcessDimension, PostProcessResourceEvidence, SceneEditLimitUnit,
};
use baozi_core::{PrimitiveId, PrimitiveRef, TopologyKind, ValidatedScene};
use baozi_operation::__retained_store_integration::authority::RetainedStoreReservation;
use baozi_operation::{CapacityPlan, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, StoreRuntimeError};

pub(super) struct Host {
    control: RuntimePostProcessControl,
    maximum: u64,
    attempted: u64,
    consumed: u64,
    peak_staging: u64,
    debt: u16,
}

pub(super) struct Discovery<'scene, 'targets, I> {
    pub first: BoundPrimitive<'scene>,
    pub selected: SelectionCursor<'scene, 'targets, I>,
    pub first_index: usize,
}

pub(super) enum SelectionCursor<'scene, 'targets, I> {
    One(Option<PrimitiveRef<'scene>>),
    Ordered {
        ids: &'targets [PrimitiveId],
        next: usize,
    },
    Unordered {
        storage: SelectionStorage<'scene>,
        next: usize,
    },
    Scene {
        start: I,
        remaining: I,
        len: usize,
    },
}

pub(super) struct SelectionStorage<'scene> {
    values: Vec<PrimitiveRef<'scene>>,
    bytes: u64,
    reservation: Option<RetainedStoreReservation<PostProcessOwner, PostProcessDimension>>,
}

impl Drop for SelectionStorage<'_> {
    fn drop(&mut self) {
        let values = std::mem::take(&mut self.values);
        #[cfg(test)]
        let released = (values.as_ptr() as usize, values.len(), values.capacity());
        if let Some(reservation) = self.reservation.take() {
            reservation.release_storage(values);
        } else {
            drop(values);
        }
        #[cfg(test)]
        super::cleanup_tests::record(super::cleanup_tests::Event::PreparationSelectionDropped {
            address: released.0,
            len: released.1,
            capacity: released.2,
        });
    }
}

pub(super) enum Prefix<'cursor, 'scene, I> {
    Empty,
    Ids(std::slice::Iter<'cursor, PrimitiveId>),
    Unordered(std::slice::Iter<'cursor, PrimitiveRef<'scene>>),
    Scene(std::iter::Take<I>),
}

impl<'scene, I: Iterator<Item = PrimitiveRef<'scene>>> Prefix<'_, 'scene, I> {
    pub(super) fn next(
        &mut self,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Option<PrimitiveId>, PostProcessCause> {
        Ok(match self {
            Self::Empty => None,
            Self::Ids(ids) => run_unit(operation, || ids.next().copied())?,
            Self::Unordered(values) => run_unit(operation, || values.next().map(|p| p.id()))?,
            Self::Scene(primitives) => match run_unit(operation, || primitives.next())? {
                Some(primitive) => Some(run_unit(operation, || primitive.id())?),
                None => None,
            },
        })
    }
}

impl<'scene, I: Iterator<Item = PrimitiveRef<'scene>> + Clone> SelectionCursor<'scene, '_, I> {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::One(_) => 1,
            Self::Ordered { ids, .. } => ids.len(),
            Self::Unordered { storage, .. } => storage.values.len(),
            Self::Scene { len, .. } => *len,
        }
    }

    pub(super) fn adopt(
        &mut self,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<(), PostProcessCause> {
        if let Self::Unordered { storage, .. } = self {
            // The host covers this same live Vec until the original ledger admits its capacity.
            #[cfg(test)]
            selection_tests::before_adoption(operation, &storage.values, storage.bytes)?;
            storage.reservation = Some(
                operation
                    .reserve_retained(PostProcessDimension::ScratchBytes as usize, storage.bytes)?,
            );
            #[cfg(test)]
            selection_tests::adopted(operation, &storage.values, storage.bytes)?;
        }
        Ok(())
    }

    pub(super) fn next(
        &mut self,
        scene: &'scene ValidatedScene,
        operation: &mut ActiveRuntime<'_>,
    ) -> Result<Option<PrimitiveRef<'scene>>, PostProcessCause> {
        Ok(match self {
            Self::One(primitive) => primitive.take(),
            Self::Ordered { ids, next } => match ids.get(*next) {
                Some(&id) => {
                    let primitive = run_unit(operation, || scene.primitive(id))?
                        .map_err(PostProcessCause::Target)?;
                    *next += 1;
                    Some(primitive)
                }
                None => None,
            },
            Self::Unordered { storage, next } => {
                let primitive = storage.values.get(*next).copied();
                *next += usize::from(primitive.is_some());
                primitive
            }
            Self::Scene { remaining, .. } => run_unit(operation, || remaining.next())?,
        })
    }

    pub(super) fn prefix(&self, count: usize) -> Prefix<'_, 'scene, I> {
        match self {
            Self::One(_) => Prefix::Empty,
            Self::Ordered { ids, .. } => Prefix::Ids(ids[..count].iter()),
            Self::Unordered { storage, .. } => Prefix::Unordered(storage.values[..count].iter()),
            Self::Scene { start, .. } => Prefix::Scene(start.clone().take(count)),
        }
    }

    #[cfg(test)]
    pub(super) fn scratch_values(&self) -> Option<&Vec<PrimitiveRef<'scene>>> {
        match self {
            Self::Unordered { storage, .. } => Some(&storage.values),
            _ => None,
        }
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
    fn unit<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, PostProcessCause> {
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
            return Err(PostProcessCause::Limit {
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
    pub(super) fn inspect<'scene, 'targets>(
        &mut self,
        scene: &'scene ValidatedScene,
        selection: Selection<'targets>,
        options: TrianglePreparationOptions,
    ) -> Result<
        Option<
            Discovery<
                'scene,
                'targets,
                impl Iterator<Item = PrimitiveRef<'scene>> + Clone + use<'scene>,
            >,
        >,
        PostProcessCause,
    > {
        self.control
            .checkpoint()
            .map_err(StoreRuntimeError::<PostProcessDimension>::Control)?;
        let mut selected = match selection {
            Selection::Scene => {
                let topologies = scene.topologies();
                if !topologies.has_surfaces()
                    || options.normals.is_none()
                        && options.tangents == TangentPolicy::Preserve
                        && !topologies.contains(TopologyKind::TriangleStrip)
                        && !topologies.contains(TopologyKind::TriangleFan)
                        && !topologies.contains(TopologyKind::Polygons)
                {
                    return Ok(None);
                }
                let start = scene_primitives(scene);
                SelectionCursor::Scene {
                    remaining: start.clone(),
                    start,
                    len: scene.primitive_count(),
                }
            }
            Selection::Explicit([]) => return Ok(None),
            Selection::Explicit([target]) => {
                let primitive = self
                    .unit(|| scene.primitive(*target))?
                    .map_err(PostProcessCause::Target)?;
                SelectionCursor::One(Some(primitive))
            }
            Selection::Explicit(targets) => {
                let mut previous = None;
                let mut ordered = true;
                // Resolve every caller ID before duplicate or semantic rejection.
                for &target in targets {
                    #[cfg(test)]
                    selection_tests::before_leaf(
                        &mut self.maximum,
                        (self.attempted, self.consumed),
                        Leaf::InitialLookup,
                        &[],
                    );
                    let lookup = self.unit(|| {
                        #[cfg(test)]
                        selection_tests::entered_leaf();
                        scene.primitive(target).map(|primitive| {
                            let current = primitive.id();
                            let follows = previous.is_none_or(|old| old < current);
                            previous = Some(current);
                            follows
                        })
                    });
                    #[cfg(test)]
                    selection_tests::lookup_returned((self.attempted, self.consumed), &[], &lookup);
                    ordered &= lookup?.map_err(PostProcessCause::Target)?;
                }
                if ordered {
                    SelectionCursor::Ordered {
                        ids: targets,
                        next: 0,
                    }
                } else {
                    let plan = CapacityPlan::for_type::<PrimitiveRef<'_>>(0, 0, targets.len())
                        .map_err(|cause| {
                            StoreRuntimeError::<PostProcessDimension>::Plan(cause.into())
                        })?;
                    let bytes = plan.envelope_delta_bytes().map_err(|cause| {
                        StoreRuntimeError::<PostProcessDimension>::Plan(cause.into())
                    })?;
                    self.admit_selection(bytes, options)?;
                    self.control
                        .checkpoint()
                        .map_err(StoreRuntimeError::<PostProcessDimension>::Control)?;
                    let mut storage = SelectionStorage {
                        values: Vec::new(),
                        bytes: 0,
                        reservation: None,
                    };
                    self.unit(|| {
                        storage
                            .values
                            .try_reserve_exact(plan.allocator_additional())
                    })?
                    .map_err(|_| StoreRuntimeError::<PostProcessDimension>::AllocationFailed)?;
                    storage.bytes = plan.finish(0, storage.values.capacity()).map_err(|cause| {
                        StoreRuntimeError::<PostProcessDimension>::Plan(cause.into())
                    })?;
                    self.peak_staging = storage.bytes;
                    self.admit_selection(storage.bytes, options)?;
                    #[cfg(test)]
                    selection_tests::storage_ready(
                        (self.attempted, self.consumed),
                        &storage.values,
                    );
                    for &target in targets {
                        #[cfg(test)]
                        selection_tests::before_leaf(
                            &mut self.maximum,
                            (self.attempted, self.consumed),
                            Leaf::Lookup,
                            &storage.values,
                        );
                        let lookup = self.unit(|| {
                            #[cfg(test)]
                            selection_tests::entered_leaf();
                            scene.primitive(target)
                        });
                        #[cfg(test)]
                        selection_tests::lookup_returned(
                            (self.attempted, self.consumed),
                            &storage.values,
                            &lookup,
                        );
                        let primitive = lookup?.map_err(PostProcessCause::Target)?;
                        #[cfg(test)]
                        selection_tests::before_leaf(
                            &mut self.maximum,
                            (self.attempted, self.consumed),
                            Leaf::Append,
                            &storage.values,
                        );
                        let appended = self.unit(|| {
                            #[cfg(test)]
                            selection_tests::entered_leaf();
                            storage.values.push(primitive)
                        });
                        #[cfg(test)]
                        selection_tests::returned_leaf(
                            (self.attempted, self.consumed),
                            &storage.values,
                            appended.is_ok(),
                        );
                        appended?;
                    }
                    self.sort(&mut storage.values)?;
                    for pair in storage.values.windows(2) {
                        #[cfg(test)]
                        selection_tests::before_leaf(
                            &mut self.maximum,
                            (self.attempted, self.consumed),
                            Leaf::Duplicate,
                            &storage.values,
                        );
                        let duplicate = self.unit(|| {
                            #[cfg(test)]
                            selection_tests::entered_leaf();
                            pair[0].id() == pair[1].id()
                        });
                        #[cfg(test)]
                        selection_tests::returned_leaf(
                            (self.attempted, self.consumed),
                            &storage.values,
                            duplicate.is_ok(),
                        );
                        if duplicate? {
                            return Err(PostProcessCause::DuplicateTarget);
                        }
                    }
                    SelectionCursor::Unordered { storage, next: 0 }
                }
            }
        };
        let mut first_index = 0;
        loop {
            let primitive = match &mut selected {
                SelectionCursor::One(primitive) => primitive.take(),
                SelectionCursor::Ordered { ids, next } => match ids.get(*next) {
                    Some(&id) => {
                        let primitive = self
                            .unit(|| scene.primitive(id))?
                            .map_err(PostProcessCause::Target)?;
                        *next += 1;
                        Some(primitive)
                    }
                    None => None,
                },
                SelectionCursor::Unordered { storage, next } => {
                    let primitive = storage.values.get(*next).copied();
                    *next += usize::from(primitive.is_some());
                    primitive
                }
                SelectionCursor::Scene { remaining, .. } => self.unit(|| remaining.next())?,
            };
            let Some(primitive) = primitive else {
                return Ok(None);
            };
            if let Some(first) = self.bind(primitive, selection, options)? {
                return Ok(Some(Discovery {
                    first,
                    selected,
                    first_index,
                }));
            }
            first_index += 1;
        }
    }

    fn admit_selection(
        &self,
        bytes: u64,
        options: TrianglePreparationOptions,
    ) -> Result<(), PostProcessCause> {
        if bytes > options.budgets.storage_bytes {
            return Err(PostProcessCause::Limit {
                resource: "preparation selection",
                unit: SceneEditLimitUnit::Bytes,
                actual: bytes,
                maximum: options.budgets.storage_bytes,
            });
        }
        Ok(())
    }

    #[inline(always)]
    fn bind<'scene>(
        &mut self,
        primitive: PrimitiveRef<'scene>,
        selection: Selection<'_>,
        options: TrianglePreparationOptions,
    ) -> Result<Option<BoundPrimitive<'scene>>, PostProcessCause> {
        let (topology, faces) = self.unit(|| (primitive.topology(), primitive.face_count()))?;
        if !selection.prepares(topology, options.lowering)? || faces == 0 {
            return Ok(None);
        }
        let mut bound = BoundPrimitive {
            primitive,
            topology,
            faces,
            spatial: None,
        };
        if topology != TopologyKind::TriangleList {
            return Ok(Some(bound));
        }
        if options.normals.is_none() && options.tangents == TangentPolicy::Preserve {
            return Ok(None);
        }
        let mut spatial = SpatialBindings::default();
        let mut attributes = primitive.attributes();
        #[cfg(test)]
        super::input::selection_tests::binding_started(primitive.id());
        while self.unit(|| spatial.visit(&mut attributes, options))? {}
        let changes = spatial.changes(options);
        bound.spatial = Some(spatial);
        Ok(changes.then_some(bound))
    }

    fn sort(&mut self, values: &mut [PrimitiveRef<'_>]) -> Result<(), PostProcessCause> {
        let len = values.len();
        for root in (0..values.len() / 2).rev() {
            self.sift(values, root, len)?;
        }
        for end in (1..values.len()).rev() {
            #[cfg(test)]
            selection_tests::before_leaf(
                &mut self.maximum,
                (self.attempted, self.consumed),
                Leaf::Swap,
                values,
            );
            let swapped = self.unit(|| {
                #[cfg(test)]
                selection_tests::entered_leaf();
                values.swap(0, end)
            });
            #[cfg(test)]
            selection_tests::returned_leaf(
                (self.attempted, self.consumed),
                values,
                swapped.is_ok(),
            );
            swapped?;
            self.sift(values, 0, end)?;
        }
        Ok(())
    }

    fn sift(
        &mut self,
        values: &mut [PrimitiveRef<'_>],
        mut root: usize,
        end: usize,
    ) -> Result<(), PostProcessCause> {
        while let Some(left) = root
            .checked_mul(2)
            .and_then(|n| n.checked_add(1))
            .filter(|&n| n < end)
        {
            let child = if left + 1 < end && {
                #[cfg(test)]
                selection_tests::before_leaf(
                    &mut self.maximum,
                    (self.attempted, self.consumed),
                    Leaf::Comparison,
                    values,
                );
                let comparison = self.unit(|| {
                    #[cfg(test)]
                    selection_tests::entered_leaf();
                    values[left].id() < values[left + 1].id()
                });
                #[cfg(test)]
                selection_tests::returned_leaf(
                    (self.attempted, self.consumed),
                    values,
                    comparison.is_ok(),
                );
                comparison?
            } {
                left + 1
            } else {
                left
            };
            #[cfg(test)]
            selection_tests::before_leaf(
                &mut self.maximum,
                (self.attempted, self.consumed),
                Leaf::Comparison,
                values,
            );
            let comparison = self.unit(|| {
                #[cfg(test)]
                selection_tests::entered_leaf();
                values[root].id() < values[child].id()
            });
            #[cfg(test)]
            selection_tests::returned_leaf(
                (self.attempted, self.consumed),
                values,
                comparison.is_ok(),
            );
            if !comparison? {
                break;
            }
            #[cfg(test)]
            selection_tests::before_leaf(
                &mut self.maximum,
                (self.attempted, self.consumed),
                Leaf::Swap,
                values,
            );
            let swapped = self.unit(|| {
                #[cfg(test)]
                selection_tests::entered_leaf();
                values.swap(root, child)
            });
            #[cfg(test)]
            selection_tests::returned_leaf(
                (self.attempted, self.consumed),
                values,
                swapped.is_ok(),
            );
            swapped?;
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
