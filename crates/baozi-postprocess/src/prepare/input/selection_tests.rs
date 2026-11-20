#![allow(
    clippy::result_large_err,
    reason = "test hooks preserve the original inline preparation and runtime causes"
)]

use super::super::cleanup_tests::Event as CleanupEvent;
use super::*;
use crate::{
    CancellationOrigin, ControlCause, GeometryFieldEffects, PostProcessControl,
    PostProcessOperation, PostProcessResourceEvidence, PostProcessRunDisposition,
    PostProcessRunError, SceneEditLimitUnit,
};
use baozi_operation::{
    CancellationSignal, CounterClass, DimensionPolicy, LedgerCause,
    MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, StoreRuntimeError,
};
use std::cell::RefCell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::prepare) enum Leaf {
    InitialLookup,
    Lookup,
    Append,
    Comparison,
    Swap,
    Duplicate,
}

#[derive(Clone, Copy)]
enum Fault {
    Observe,
    Deny(Leaf, usize),
    CancelLookup(usize),
    CancelLookupError,
    DenyAdoption,
    DenyNumericStorage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Before(Leaf),
    Entered(Leaf),
    Returned(Leaf, bool),
    Binding(PrimitiveId),
    BeforeAdoption,
    Adopted,
    Cleanup(CleanupEvent),
}

struct Snapshot {
    readers: Vec<PrimitiveId>,
    address: usize,
    capacity: usize,
    work: (u64, u64),
    polls: usize,
    event_index: usize,
}

struct Trace {
    fault: Fault,
    storage: Option<Snapshot>,
    frontier: Option<Snapshot>,
    rejected: Option<Snapshot>,
    adoption: Option<Snapshot>,
    semantic_error: Option<baozi_core::SceneLookupError>,
    current: Option<Leaf>,
    events: Vec<Event>,
    polls: usize,
    cancelled: bool,
}

thread_local! {
    static TRACE: RefCell<Option<Trace>> = const { RefCell::new(None) };
}

impl Trace {
    fn snapshot(&self, work: (u64, u64), values: &[PrimitiveRef<'_>]) -> Snapshot {
        Snapshot {
            readers: values.iter().map(|primitive| primitive.id()).collect(),
            address: values.as_ptr() as usize,
            capacity: self.storage.as_ref().map_or(0, |storage| storage.capacity),
            work,
            polls: self.polls,
            event_index: self.events.len(),
        }
    }

    fn selection_drops(&self) -> Vec<(usize, usize, usize)> {
        self.events
            .iter()
            .filter_map(|event| match event {
                Event::Cleanup(CleanupEvent::PreparationSelectionDropped {
                    address,
                    len,
                    capacity,
                }) => Some((*address, *len, *capacity)),
                _ => None,
            })
            .collect()
    }

    fn assert_stopped(&self, leaf: Leaf, expected: &[PrimitiveId]) {
        let storage = self
            .storage
            .as_ref()
            .expect("the actual unordered allocation");
        let frontier = self
            .frontier
            .as_ref()
            .expect("the designated real frontier ran");
        assert_eq!(frontier.readers, expected);
        assert_eq!(frontier.address, storage.address);
        assert_eq!(frontier.capacity, storage.capacity);
        assert!(storage.capacity >= expected.len());
        assert_eq!(
            self.selection_drops(),
            [(storage.address, expected.len(), storage.capacity)]
        );
        let completed = self.events[storage.event_index..frontier.event_index]
            .iter()
            .filter(|event| matches!(event, Event::Returned(_, true)))
            .count() as u64;
        assert_eq!(
            frontier.work,
            (storage.work.0 + completed, storage.work.1 + completed)
        );
        let later: Vec<_> = self.events[frontier.event_index..]
            .iter()
            .copied()
            .filter(|event| !matches!(event, Event::Cleanup(_)))
            .collect();
        assert_eq!(later, [Event::Before(leaf), Event::Returned(leaf, false)]);
        let rejected = self.rejected.as_ref().expect("the actual leaf rejection");
        assert_eq!(rejected.readers, frontier.readers);
        assert_eq!(rejected.address, frontier.address);
        assert_eq!(rejected.capacity, frontier.capacity);
        assert!(self.current.is_none());
        assert!(!self.events.iter().any(|event| matches!(
            event,
            Event::Binding(_)
                | Event::BeforeAdoption
                | Event::Adopted
                | Event::Cleanup(CleanupEvent::BuildStarted | CleanupEvent::Preparing(_))
        )));
    }
}

pub(in crate::prepare) fn storage_ready(work: (u64, u64), values: &Vec<PrimitiveRef<'_>>) {
    TRACE.with_borrow_mut(|trace| {
        let Some(trace) = trace else { return };
        assert!(trace.storage.is_none());
        assert!(values.is_empty());
        let mut storage = trace.snapshot(work, values);
        storage.capacity = values.capacity();
        trace.storage = Some(storage);
    });
}

pub(in crate::prepare) fn before_leaf(
    maximum: &mut u64,
    work: (u64, u64),
    leaf: Leaf,
    values: &[PrimitiveRef<'_>],
) {
    TRACE.with_borrow_mut(|trace| {
        let Some(trace) = trace else { return };
        assert!(trace.current.replace(leaf).is_none());
        trace.events.push(Event::Before(leaf));
        let targeted = match trace.fault {
            Fault::Deny(target, occurrence) => {
                leaf == target
                    && trace
                        .events
                        .iter()
                        .filter(|event| **event == Event::Before(leaf))
                        .count()
                        == occurrence
            }
            Fault::CancelLookup(prefix) => leaf == Leaf::Lookup && values.len() == prefix,
            _ => false,
        };
        if targeted {
            assert!(trace.frontier.is_none());
            let mut frontier = trace.snapshot(work, values);
            frontier.event_index -= 1;
            assert_eq!(work.0, work.1);
            if matches!(trace.fault, Fault::Deny(..)) {
                *maximum = work.1;
            } else {
                trace.cancelled = true;
            }
            trace.frontier = Some(frontier);
        }
    });
}

pub(in crate::prepare) fn entered_leaf() {
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.events.push(Event::Entered(trace.current.unwrap()));
        }
    });
}

pub(in crate::prepare) fn returned_leaf(
    work: (u64, u64),
    values: &[PrimitiveRef<'_>],
    returned: bool,
) {
    TRACE.with_borrow_mut(|trace| {
        let Some(trace) = trace else { return };
        let leaf = trace.current.take().unwrap();
        trace.events.push(Event::Returned(leaf, returned));
        if !returned {
            trace.rejected = Some(trace.snapshot(work, values));
        }
    });
}

pub(in crate::prepare) fn lookup_returned<T>(
    work: (u64, u64),
    values: &[PrimitiveRef<'_>],
    result: &Result<Result<T, baozi_core::SceneLookupError>, PostProcessCause>,
) {
    returned_leaf(work, values, result.is_ok());
    let Ok(Err(cause)) = result else { return };
    TRACE.with_borrow_mut(|trace| {
        let Some(trace) = trace else { return };
        if matches!(trace.fault, Fault::CancelLookupError) {
            assert!(trace.frontier.is_none());
            trace.semantic_error = Some(*cause);
            trace.frontier = Some(trace.snapshot(work, values));
            trace.cancelled = true;
        }
    });
}

pub(in crate::prepare) fn binding_started(target: PrimitiveId) {
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.events.push(Event::Binding(target));
        }
    });
}

pub(in crate::prepare) fn before_adoption(
    operation: &mut ActiveRuntime<'_>,
    values: &Vec<PrimitiveRef<'_>>,
    bytes: u64,
) -> Result<(), StoreRuntimeError<crate::PostProcessDimension>> {
    TRACE.with_borrow_mut(|trace| {
        let Some(trace) = trace else { return Ok(()) };
        let storage = trace
            .storage
            .as_ref()
            .expect("host-owned unordered storage");
        assert_eq!(values.as_ptr() as usize, storage.address);
        assert_eq!(values.capacity(), storage.capacity);
        assert_eq!(
            bytes,
            (values.capacity() * size_of::<PrimitiveRef<'_>>()) as u64
        );
        let work = operation.work_counters(crate::PostProcessDimension::Work as usize)?;
        assert_eq!(
            work,
            (0, 0),
            "adoption precedes every numeric/prepared action"
        );
        trace.events.push(Event::BeforeAdoption);
        trace.adoption = Some(trace.snapshot(work, values));
        if matches!(trace.fault, Fault::DenyAdoption) {
            operation.tighten_dimension_policy(
                crate::PostProcessDimension::ScratchBytes as usize,
                DimensionPolicy::reservable_bytes(0, 0, 0),
            )?;
        }
        Ok(())
    })
}

pub(in crate::prepare) fn adopted(
    operation: &mut ActiveRuntime<'_>,
    values: &Vec<PrimitiveRef<'_>>,
    bytes: u64,
) -> Result<(), StoreRuntimeError<crate::PostProcessDimension>> {
    TRACE.with_borrow_mut(|trace| {
        let Some(trace) = trace else { return Ok(()) };
        let adoption = trace.adoption.as_ref().unwrap();
        assert_eq!(values.as_ptr() as usize, adoption.address);
        assert_eq!(values.capacity(), adoption.capacity);
        assert_eq!(
            operation.work_counters(crate::PostProcessDimension::Work as usize)?,
            (0, 0)
        );
        trace.events.push(Event::Adopted);
        if matches!(trace.fault, Fault::DenyNumericStorage) {
            // Tightening must accept the same Vec's existing charge, then deny its real overlap.
            operation.tighten_dimension_policy(
                crate::PostProcessDimension::ScratchBytes as usize,
                DimensionPolicy::reservable_bytes(0, 0, bytes),
            )?;
        }
        Ok(())
    })
}

pub(in crate::prepare) fn record_cleanup(event: CleanupEvent) {
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.events.push(Event::Cleanup(event));
        }
    });
}

struct Recording;

impl Recording {
    fn start(fault: Fault) -> Self {
        TRACE.with_borrow_mut(|trace| {
            assert!(
                trace
                    .replace(Trace {
                        fault,
                        storage: None,
                        frontier: None,
                        rejected: None,
                        adoption: None,
                        semantic_error: None,
                        current: None,
                        events: Vec::new(),
                        polls: 0,
                        cancelled: false,
                    })
                    .is_none()
            );
        });
        Self
    }

    fn finish(self) -> Trace {
        TRACE.with_borrow_mut(|trace| trace.take().unwrap())
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        TRACE.with_borrow_mut(|trace| {
            let _ = trace.take();
        });
    }
}

struct SelectionCancellation;

impl CancellationSignal for SelectionCancellation {
    fn is_cancelled(&self) -> bool {
        TRACE.with_borrow_mut(|trace| {
            let Some(trace) = trace else { return false };
            trace.polls += 1;
            trace.cancelled
        })
    }
}

fn many_fixture() -> baozi_import::ImportReport {
    crate::test_fixtures::import_obj(
        b"v -0.0 0 0\nv 1 0 0\nv 0 1 0\no first\nf 1 2 3\no second\nf 1 3 2\no third\nf 2 1 3\n",
    )
}

#[derive(Debug, PartialEq, Eq)]
struct SourcePrimitive {
    target: PrimitiveId,
    topology: TopologyKind,
    indices: Option<Vec<u32>>,
    attributes: Vec<(String, Vec<u64>)>,
}

fn source_snapshot(scene: &ValidatedScene) -> Vec<SourcePrimitive> {
    scene
        .meshes()
        .flat_map(|mesh| mesh.primitives())
        .map(|primitive| SourcePrimitive {
            target: primitive.id(),
            topology: primitive.topology(),
            indices: primitive.indices().map(<[u32]>::to_vec),
            attributes: primitive
                .attributes()
                .map(|attribute| {
                    let bits = match attribute.data() {
                        AttributeData::DenseF32 { values, .. } => values
                            .iter()
                            .map(|value| u64::from(value.to_bits()))
                            .collect(),
                        AttributeData::DenseF64 { values, .. } => {
                            values.iter().map(|value| value.to_bits()).collect()
                        }
                        AttributeData::DenseU32 { values, .. } => {
                            values.iter().copied().map(u64::from).collect()
                        }
                        _ => panic!("the OBJ fixture has only dense floating or unsigned fields"),
                    };
                    (
                        format!(
                            "{:?}/{:?}/{}",
                            attribute.semantic(),
                            attribute.domain(),
                            attribute.lanes()
                        ),
                        bits,
                    )
                })
                .collect(),
        })
        .collect()
}

fn owned_unattached_failure(
    scene: ValidatedScene,
    error: PostProcessRunError,
    import: baozi_import::ImportEvidence,
    original: &[SourcePrimitive],
) -> (PostProcessCause, PostProcessResourceEvidence) {
    let generation = original[0].target.generation();
    assert_eq!(scene.generation(), generation);
    assert!(import.matches_scene(&scene));
    assert_eq!(source_snapshot(&scene), original);
    drop(scene);
    drop(import);
    let PostProcessRunError::Rejected {
        operation:
            PostProcessOperation::PrepareTriangles {
                input_generation, ..
            },
        cause,
        resources,
    } = error
    else {
        panic!("selection rejection retains its typed preparation error");
    };
    assert_eq!(input_generation, generation);
    (cause, resources)
}

#[test]
fn actual_discovery_selection_denies_each_leaf_before_its_closure() {
    for leaf in [
        Leaf::Lookup,
        Leaf::Append,
        Leaf::Comparison,
        Leaf::Swap,
        Leaf::Duplicate,
    ] {
        let (mut scene, import) = many_fixture().into_parts();
        let original = source_snapshot(&scene);
        let authored = [original[0].target, original[1].target, original[2].target];
        let targets = [authored[2], authored[0], authored[1]];
        let (occurrence, expected) = match leaf {
            Leaf::Lookup | Leaf::Append => (2, vec![authored[2]]),
            Leaf::Comparison => (2, targets.to_vec()),
            Leaf::Swap => (1, targets.to_vec()),
            Leaf::Duplicate => (1, authored.to_vec()),
            Leaf::InitialLookup => unreachable!(),
        };
        let recording = Recording::start(Fault::Deny(leaf, occurrence));
        let error = super::super::prepare_triangles(
            &mut scene,
            &targets,
            TrianglePreparationOptions::default(),
            PostProcessControl::default(),
        )
        .unwrap_err();
        let trace = recording.finish();
        trace.assert_stopped(leaf, &expected);
        let before = trace.frontier.as_ref().unwrap().work;
        assert_eq!(
            trace.rejected.as_ref().unwrap().work,
            (before.0 + 1, before.1)
        );
        let (cause, resources) = owned_unattached_failure(scene, error, import, &original);
        assert!(matches!(
            cause,
            PostProcessCause::Limit {
                resource: "preparation work",
                unit: SceneEditLimitUnit::WorkActions,
                actual,
                maximum,
            } if (actual, maximum) == (before.0 + 1, before.1)
        ));
        assert_eq!(resources.attempted_work_actions(), before.0 + 1);
        assert_eq!(resources.consumed_work_actions(), before.1);
        let actual =
            (trace.storage.as_ref().unwrap().capacity * size_of::<PrimitiveRef<'_>>()) as u64;
        assert_eq!(resources.peak_staging_bytes(), actual);
    }
}

#[test]
fn actual_discovery_lookup_cancellation_preserves_the_completed_reader_prefix() {
    let (mut scene, import) = many_fixture().into_parts();
    let original = source_snapshot(&scene);
    let authored = [original[0].target, original[1].target, original[2].target];
    let interval = MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS;
    let count = interval / 2 + 1;
    assert_eq!((interval - count - 1) % 2, 0);
    let prefix = (interval - count - 1) / 2;
    let targets: Vec<_> = authored.into_iter().cycle().take(count).collect();
    let recording = Recording::start(Fault::CancelLookup(prefix));
    let error = super::super::prepare_triangles(
        &mut scene,
        &targets,
        TrianglePreparationOptions::default(),
        PostProcessControl::default().with_cancellation_signal(SelectionCancellation),
    )
    .unwrap_err();
    let trace = recording.finish();
    trace.assert_stopped(Leaf::Lookup, &targets[..prefix]);
    let frontier = trace.frontier.as_ref().unwrap();
    let rejected = trace.rejected.as_ref().unwrap();
    assert_eq!(frontier.work, (interval as u64, interval as u64));
    assert_eq!(rejected.work, frontier.work);
    assert_eq!(rejected.polls, frontier.polls + 1);
    assert_eq!(
        trace.polls, rejected.polls,
        "known-error cleanup does not poll"
    );
    let (cause, resources) = owned_unattached_failure(scene, error, import, &original);
    assert!(matches!(
        cause,
        PostProcessCause::Control(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal,
        })
    ));
    assert_eq!(resources.attempted_work_actions(), interval as u64);
    assert_eq!(resources.consumed_work_actions(), interval as u64);
}

#[test]
fn initial_lookup_error_completes_before_duplicate_semantics_storage_and_cleanup() {
    let foreign = crate::test_fixtures::canonical_triangle_scene();
    let invalid = scene_primitives(&foreign).next().unwrap().id();
    let (mut scene, import) = many_fixture().into_parts();
    let original = source_snapshot(&scene);
    let expected = baozi_core::SceneLookupError::GenerationMismatch {
        kind: baozi_core::SceneEntityKind::Primitive,
        expected: scene.generation(),
        actual: invalid.generation(),
    };
    let targets = [original[0].target, original[0].target, invalid];
    let recording = Recording::start(Fault::CancelLookupError);
    let error = super::super::prepare_triangles(
        &mut scene,
        &targets,
        TrianglePreparationOptions {
            budgets: super::super::PostProcessBudgets {
                storage_bytes: 0,
                ..Default::default()
            },
            ..Default::default()
        },
        PostProcessControl::default().with_cancellation_signal(SelectionCancellation),
    )
    .unwrap_err();
    let trace = recording.finish();
    let returned = trace.frontier.as_ref().unwrap();
    assert_eq!(
        returned.work,
        (3, 3),
        "semantic-error leaves complete normally"
    );
    assert_eq!(
        trace.polls, returned.polls,
        "failed discovery does not add a cleanup poll"
    );
    assert_eq!(trace.semantic_error, Some(expected));
    assert!(trace.storage.is_none());
    assert!(trace.selection_drops().is_empty());
    assert!(
        !trace
            .events
            .iter()
            .any(|event| matches!(event, Event::Binding(_) | Event::BeforeAdoption))
    );
    let (cause, resources) = owned_unattached_failure(scene, error, import, &original);
    assert!(matches!(cause, PostProcessCause::Target(actual) if actual == expected));
    assert_eq!(
        (
            resources.attempted_work_actions(),
            resources.consumed_work_actions()
        ),
        (3, 3)
    );
    assert_eq!(resources.peak_staging_bytes(), 0);
}

#[test]
fn unordered_backing_stays_identical_through_adoption_and_failure_release() {
    for fault in [Fault::DenyAdoption, Fault::DenyNumericStorage] {
        let (mut scene, import) = many_fixture().into_parts();
        let original = source_snapshot(&scene);
        let targets = [original[2].target, original[0].target, original[1].target];
        let recording = Recording::start(fault);
        let error = super::super::prepare_triangles(
            &mut scene,
            &targets,
            TrianglePreparationOptions {
                normals: Some(crate::NormalOptions::default()),
                ..Default::default()
            },
            PostProcessControl::default(),
        )
        .unwrap_err();
        let trace = recording.finish();
        let storage = trace.storage.as_ref().unwrap();
        let adoption = trace.adoption.as_ref().unwrap();
        let actual = (storage.capacity * size_of::<PrimitiveRef<'_>>()) as u64;
        assert_eq!(adoption.work, (0, 0));
        assert_eq!(
            (adoption.address, adoption.capacity),
            (storage.address, storage.capacity)
        );
        assert_eq!(
            adoption.readers,
            original.iter().map(|p| p.target).collect::<Vec<_>>()
        );
        assert_eq!(
            trace.selection_drops(),
            [(storage.address, targets.len(), storage.capacity)]
        );
        assert_eq!(
            trace.events.contains(&Event::Adopted),
            matches!(fault, Fault::DenyNumericStorage)
        );
        assert!(!trace.events.iter().any(|event| matches!(
            event,
            Event::Cleanup(CleanupEvent::ScratchDropped { .. } | CleanupEvent::BuildStarted)
        )));
        let (cause, resources) = owned_unattached_failure(scene, error, import, &original);
        let PostProcessCause::Runtime(StoreRuntimeError::Ledger(LedgerCause::LimitExceeded {
            dimension,
            class,
            value,
            limit,
        })) = &cause
        else {
            panic!("original capacity admission failure: {cause:?}")
        };
        assert_eq!(*dimension, crate::PostProcessDimension::ScratchBytes);
        assert_eq!(*class, CounterClass::Live);
        match fault {
            Fault::DenyAdoption => assert_eq!((*value, *limit), (actual, 0)),
            Fault::DenyNumericStorage => {
                assert_eq!(*limit, actual);
                let normal_bytes = baozi_operation::CapacityPlan::for_type::<[f32; 3]>(0, 0, 1)
                    .unwrap()
                    .envelope_delta_bytes()
                    .unwrap();
                assert_eq!(*value, actual + normal_bytes);
            }
            _ => unreachable!(),
        }
        assert_eq!(resources.peak_staging_bytes(), actual);
        assert_eq!(
            resources.attempted_work_actions(),
            resources.consumed_work_actions()
        );
        let drop_index = trace
            .events
            .iter()
            .position(|event| {
                matches!(
                    event,
                    Event::Cleanup(CleanupEvent::PreparationSelectionDropped { .. })
                )
            })
            .unwrap();
        let frozen = trace
            .events
            .iter()
            .position(|event| matches!(event, Event::Cleanup(CleanupEvent::Frozen(_))))
            .unwrap();
        assert!(
            drop_index < frozen,
            "backing and reservation are gone before ledger completion"
        );
    }
}

#[test]
fn ordered_unchanged_selection_has_no_backing_or_ledger_scratch() {
    let (mut scene, import) = many_fixture().into_parts();
    let original = source_snapshot(&scene);
    let targets: Vec<_> = original.iter().map(|p| p.target).collect();
    let recording = Recording::start(Fault::Observe);
    let report = super::super::prepare_triangles(
        &mut scene,
        &targets,
        TrianglePreparationOptions {
            budgets: super::super::PostProcessBudgets {
                storage_bytes: 0,
                ..Default::default()
            },
            ..Default::default()
        },
        PostProcessControl::default(),
    )
    .unwrap();
    let trace = recording.finish();
    assert_eq!(report.disposition(), PostProcessRunDisposition::Unchanged);
    assert_eq!(
        report.resources().attempted_work_actions(),
        3 * targets.len() as u64
    );
    assert_eq!(
        report.resources().consumed_work_actions(),
        3 * targets.len() as u64
    );
    assert_eq!(report.resources().peak_staging_bytes(), 0);
    assert!(trace.storage.is_none());
    assert!(trace.adoption.is_none());
    assert!(trace.selection_drops().is_empty());
    assert_eq!(source_snapshot(&scene), original);
    assert!(import.matches_scene(&scene));
}

#[test]
fn discovery_charges_only_the_spatial_fields_it_binds() {
    let report = crate::test_fixtures::import_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\ns 1\nf 1 2 3\n");
    let scene = report.scene();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert!(
        primitive
            .attribute(AttributeSemanticRef::SmoothingGroup, AttributeDomain::Face)
            .is_some()
    );
    let options = TrianglePreparationOptions {
        normals: Some(crate::NormalOptions::default()),
        ..Default::default()
    };
    // Discovery advances the scene cursor, reads topology, and binds Position.
    let mut host = super::super::lean::Host::new(PostProcessControl::default().into_runtime(), 3);
    assert!(
        host.inspect(scene, Selection::Scene, options)
            .unwrap()
            .is_some()
    );
    let (_, resources) = host.into_parts();
    assert_eq!(resources.attempted_work_actions(), 3);
    assert_eq!(resources.consumed_work_actions(), 3);
}

#[test]
fn retained_first_binding_preserves_full_selection_count_and_canonical_changed_tail_order() {
    for mode in 0..3 {
        let (mut scene, _) = crate::test_fixtures::import_obj(
            b"v -0.0 0 0\nv 1 0 0\nv 0 1 0\nvn -0.0 0 1\n\
              o first\nf 1//1 2//1 3//1\no second\nf 1//1 3//1 2//1\n\
              o first-change\nf 1 2 3\no second-change\nf 2 1 3\n\
              o suffix\nf 2//1 1//1 3//1\n",
        )
        .into_parts();
        let original = source_snapshot(&scene);
        assert_eq!(original.len(), 5);
        let mut targets: Vec<_> = original.iter().map(|p| p.target).collect();
        if mode == 1 {
            targets.reverse();
        }
        let options = TrianglePreparationOptions {
            normals: Some(crate::NormalOptions::default()),
            ..Default::default()
        };
        let recording = Recording::start(Fault::Observe);
        let report = if mode == 2 {
            super::super::prepare_scene_triangles(
                &mut scene,
                options,
                PostProcessControl::default(),
            )
        } else {
            super::super::prepare_triangles(
                &mut scene,
                &targets,
                options,
                PostProcessControl::default(),
            )
        }
        .unwrap();
        let trace = recording.finish();
        let geometry = crate::test_fixtures::geometry(&report);
        assert_eq!(geometry.selected_target_count(), original.len());
        assert_eq!(
            geometry.field_effects(),
            GeometryFieldEffects {
                normal_writes: 2,
                ..Default::default()
            }
        );
        assert_eq!(geometry.remaps().len(), 0);
        let current = source_snapshot(&scene);
        assert_eq!(current.len(), original.len());
        for (index, source) in original.iter().enumerate() {
            let primitive = geometry.resolve_primitive(&scene, source.target).unwrap();
            assert_eq!(primitive.id(), current[index].target);
            if matches!(index, 2 | 3) {
                let normal = primitive.normals(AttributeDomain::Face).unwrap();
                assert_eq!(normal.len(), 1);
                assert!(primitive.normals(AttributeDomain::Corner).is_none());
            } else {
                assert_eq!(current[index].attributes, source.attributes);
            }
            assert_eq!(
                trace
                    .events
                    .iter()
                    .filter(|event| **event == Event::Binding(source.target))
                    .count(),
                1,
                "each spatial binding is visited once, including the retained first change"
            );
        }
        let bindings: Vec<_> = trace
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Binding(target) => Some(*target),
                _ => None,
            })
            .collect();
        assert_eq!(
            bindings,
            original
                .iter()
                .map(|primitive| primitive.target)
                .collect::<Vec<_>>(),
            "the retained first binding and changed tail follow canonical primitive order"
        );
        if mode == 1 {
            let storage = trace.storage.as_ref().unwrap();
            let adoption = trace.adoption.as_ref().unwrap();
            assert_eq!(
                (adoption.address, adoption.capacity),
                (storage.address, storage.capacity)
            );
            assert_eq!(
                trace.selection_drops(),
                [(storage.address, targets.len(), storage.capacity)]
            );
            let actual = (storage.capacity * size_of::<PrimitiveRef<'_>>()) as u64;
            assert!(
                report.resources().peak_staging_bytes() > actual,
                "selection overlaps real numeric/prepared storage"
            );
        } else {
            assert!(trace.storage.is_none());
            assert!(trace.adoption.is_none());
        }
        assert!(report.matches_scene(&scene));
    }
}
