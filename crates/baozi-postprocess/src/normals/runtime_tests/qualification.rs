#![allow(
    clippy::result_large_err,
    reason = "qualification retains the real inline normal adapter failure vocabulary"
)]

use baozi_core::__scene_integration::integration::SceneVectorValues;
use baozi_core::{AttributeData, AttributeDomain, ValidatedScene};
use baozi_operation::__retained_store_integration::authority::DirectStoreFinished;
use baozi_operation::{
    CancellationOrigin, ControlCause, CounterClass, DimensionPolicy, LedgerCause,
    StorePreparationFailureClass, StoreRuntimeError, StoreTerminalCause,
};
use std::convert::Infallible;

use super::{Arc, AtomicUsize, Ordering, StopAtPoll, common};
use crate::PostProcessControl;
use crate::normals::{NormalMode, input, kernel};
use crate::operation::runtime;

// Direct startup shares the source account and the actual terminal snapshot lease.
// Each owner completes one reference clone and one typed handle on the original work role.
const ENTRY_WORK: u64 = 4;

fn with_operation<T>(
    scene: &ValidatedScene,
    control: PostProcessControl,
    body: impl FnOnce(&mut runtime::EditOperation, runtime::RuntimeKeys) -> T,
) -> (DirectStoreFinished<Infallible, Infallible>, T) {
    runtime::with_test_operation(scene, control, move |operation, keys| {
        assert!(!operation.direct.account().snapshot().poisoned());
        body(operation, keys)
    })
}

fn with_initial_work<R, E: From<StoreRuntimeError>>(
    operation: &mut runtime::EditOperation,
    keys: runtime::RuntimeKeys,
    body: impl FnOnce(&mut runtime::ActiveRuntime<'_>) -> Result<R, E>,
) -> Result<R, E> {
    operation.with_action_execution(|active| {
        assert_eq!(
            active.work_counters(keys.work).unwrap(),
            (ENTRY_WORK, ENTRY_WORK, 0)
        );
        body(active)
    })
}

fn live_storage(operation: &mut runtime::EditOperation) -> (u64, u64, bool) {
    let physical = operation.direct.account().snapshot();
    (
        physical.live_retained_bytes(),
        physical.live_retained_allocations(),
        physical.poisoned(),
    )
}

fn finish(
    operation: DirectStoreFinished<Infallible, Infallible>,
    keys: runtime::RuntimeKeys,
    failure: Option<StorePreparationFailureClass>,
    attempted: u64,
    consumed: u64,
) {
    assert!(operation.output.is_none());
    match (operation.terminal_cause, failure) {
        (StoreTerminalCause::Success, None) => {}
        (StoreTerminalCause::Failure(cause), Some(expected)) => assert_eq!(cause.class(), expected),
        _ => panic!("normal execution must keep the selected terminal cause"),
    }
    if failure == Some(StorePreparationFailureClass::Control) {
        assert_eq!(
            operation.control_cause,
            Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal
            })
        );
    } else {
        assert_eq!(operation.control_cause, None);
    }
    let facts = operation.snapshot.as_ref();
    let work = facts.dimension(keys.work).unwrap();
    assert_eq!((work.attempted(), work.consumed()), (attempted, consumed));
    assert_eq!(facts.current_live_bytes(), 0);
    assert_eq!(facts.active_reservations(), 0);
    let scratch = facts.dimension(keys.scratch).unwrap();
    assert_eq!(scratch.current_live_bytes(), 0);
    assert_eq!(scratch.pending_publication(), 0);
    assert_eq!(scratch.committed_canonical_output(), 0);
    let output = facts.dimension(keys.scene_output).unwrap();
    assert_eq!(output.pending_publication(), 0);
    assert_eq!(output.committed_canonical_output(), 0);
}

fn assert_cancelled(result: Result<(), input::InputError>) {
    let cause = match result {
        Err(input::InputError::Runtime(cause))
        | Err(input::InputError::Kernel(kernel::Error::Control(cause))) => cause,
        other => panic!("expected a normal adapter cancellation, got {other:?}"),
    };
    assert!(matches!(
        cause,
        StoreRuntimeError::Control(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal,
        })
    ));
}

fn assert_budget_rejection(
    result: Result<(), input::InputError>,
    keys: runtime::RuntimeKeys,
    class: CounterClass,
    allowed: u64,
) {
    let Err(input::InputError::Kernel(kernel::Error::Control(StoreRuntimeError::Ledger(
        LedgerCause::LimitExceeded {
            dimension,
            class: actual,
            value,
            limit,
        },
    )))) = result
    else {
        panic!("the next kernel leaf must be rejected before physical work: {result:?}");
    };
    assert_eq!(dimension, keys.work);
    assert_eq!(actual, class);
    assert_eq!((value, limit), (allowed + 1, allowed));
}

fn restrict_work(
    active: &mut runtime::ActiveRuntime<'_>,
    keys: runtime::RuntimeKeys,
    class: CounterClass,
    allowed: u64,
) {
    let attempted = if class == CounterClass::Attempted {
        allowed
    } else {
        runtime::MAX_WORK
    };
    active
        .tighten_dimension_policy(keys.work, DimensionPolicy::counter(attempted, allowed, 0))
        .unwrap();
}

#[test]
fn projected_flat_cancellation_keeps_periodic_and_final_short_region_prefixes() {
    // 198 output rows form seven chunks. One position chunk precedes the face phase.
    // Each face chunk combines evaluation and output for at most21 faces (252 credits).
    // The next chunk polls before its reads, including the final three-face tail.
    const FACES: usize = 66;
    const CORNERS: u64 = 198;
    const BEFORE_FACES: u64 = ENTRY_WORK + 2 + 7 + 1;
    const COMPLETE: u64 = BEFORE_FACES + 4;
    let mut obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\n".to_vec();
    for _ in 0..FACES {
        obj.extend_from_slice(b"f 1 2 3\n");
    }
    let (scene, import) = common::import_obj(&obj).into_parts();
    let generation = scene.generation();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let target = primitive.id();
    let positions = primitive.positions().unwrap();
    let indices: Vec<_> = (0..FACES).flat_map(|_| [0_u32, 1, 2]).collect();
    assert_eq!(primitive.indices(), Some(indices.as_slice()));
    assert!(matches!(
        positions.data(),
        AttributeData::DenseF32 { lanes: 3, .. }
    ));

    // Region entry, allocation, kernel entry, validation boundary, 3 weighted frontiers,
    // kernel final and execution final. Prefixes are literal action outcomes, not cost credits.
    for (stop, completed) in [
        (0, ENTRY_WORK),
        (1, ENTRY_WORK),
        (2, ENTRY_WORK + 9),
        (3, BEFORE_FACES),
        (4, BEFORE_FACES + 1),
        (5, BEFORE_FACES + 2),
        (6, BEFORE_FACES + 3),
        (7, COMPLETE),
        (8, COMPLETE),
        (usize::MAX, COMPLETE),
    ] {
        let polls = Arc::new(AtomicUsize::new(0));
        let (operation, (keys, failure)) = with_operation(
            &scene,
            PostProcessControl::default().with_cancellation_signal(StopAtPoll {
                polls: polls.clone(),
                stop,
                panic: false,
            }),
            |operation, keys| {
                polls.store(0, Ordering::Relaxed);
                let physical = live_storage(operation);
                let mut returned_output = false;
                let result = with_initial_work(operation, keys, |active| {
                    let generated = input::generate(
                        input::NormalInput::projected(
                            positions,
                            primitive.indices(),
                            None,
                            CORNERS as u32,
                            NormalMode::Flat,
                            false,
                        ),
                        active,
                        keys,
                    )?;
                    let SceneVectorValues::F32(values) = generated.values() else {
                        panic!("F32 positions must keep F32 normal output");
                    };
                    assert_eq!(values.len(), CORNERS as usize);
                    assert!(values.iter().all(|value| *value == [0.0, 0.0, 1.0]));
                    returned_output = true;
                    Ok::<_, input::InputError>(())
                });
                assert_eq!(returned_output, stop >= 8);
                assert_eq!(
                    polls.load(Ordering::Relaxed),
                    if stop == usize::MAX { 9 } else { stop + 1 }
                );
                let failure = if stop == usize::MAX {
                    result.unwrap();
                    None
                } else {
                    assert_cancelled(result);
                    Some(StorePreparationFailureClass::Control)
                };
                assert_eq!(live_storage(operation), physical);
                (keys, failure)
            },
        );
        finish(operation, keys, failure, completed, completed);
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        let original = scene.primitive(target).unwrap();
        assert_eq!(original.indices(), Some(indices.as_slice()));
        assert_eq!(
            original.positions().unwrap().data(),
            AttributeData::DenseF32 {
                lanes: 3,
                values: &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            }
        );
        assert!(original.normals(AttributeDomain::Corner).is_none());
    }
}

#[test]
fn projected_smooth_cancellation_keeps_ordering_and_final_short_prefixes() {
    const FACES: usize = 90;
    const CORNERS: u64 = 3 * FACES as u64;
    // 9 output +9 order/tail +3 cache chunks, three shares, one position chunk,
    // and four face chunks complete before ordering.
    const BEFORE_ORDER: u64 = ENTRY_WORK + 6 + 21 + 1 + 4;
    // Ordering adds3 group +1 reset +9 histogram +1 prefix +9 scatter chunks =23 actions.
    // Each of three buckets has two candidate chunks, two output chunks, a start and finish.
    const COMPLETE: u64 = BEFORE_ORDER + 23 + 18;
    let mut obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\ns 1\n".to_vec();
    for _ in 0..FACES {
        obj.extend_from_slice(b"f 1 2 3\n");
    }
    let (scene, import) = common::import_obj(&obj).into_parts();
    let generation = scene.generation();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let positions = primitive.positions().unwrap();
    let groups = [1_u32; FACES];
    assert_eq!(positions.len(), 3);
    assert_eq!(primitive.indices().unwrap().len(), CORNERS as usize);

    // Poll11 is ordering entry. Eight32-credit chunks fit before poll12;
    // another eight fit before poll13; poll14 begins accumulation.
    for (stop, completed) in [
        (11, BEFORE_ORDER),
        (12, BEFORE_ORDER + 8),
        (13, BEFORE_ORDER + 16),
        (14, BEFORE_ORDER + 23),
        (15, BEFORE_ORDER + 25),
        (16, BEFORE_ORDER + 27),
        (19, BEFORE_ORDER + 33),
        (23, COMPLETE),
        (24, COMPLETE),
        (usize::MAX, COMPLETE),
    ] {
        let polls = Arc::new(AtomicUsize::new(0));
        let (operation, (keys, failure)) = with_operation(
            &scene,
            PostProcessControl::default().with_cancellation_signal(StopAtPoll {
                polls: polls.clone(),
                stop,
                panic: false,
            }),
            |operation, keys| {
                polls.store(0, Ordering::Relaxed);
                let physical = live_storage(operation);
                let mut returned_output = false;
                let result = with_initial_work(operation, keys, |active| {
                    let generated = input::generate(
                        input::NormalInput::projected(
                            positions,
                            primitive.indices(),
                            Some(&groups),
                            CORNERS as u32,
                            NormalMode::Smooth,
                            false,
                        ),
                        active,
                        keys,
                    )?;
                    let SceneVectorValues::F32(values) = generated.values() else {
                        panic!("F32 positions must keep F32 normal output");
                    };
                    assert_eq!(values.len(), CORNERS as usize);
                    assert!(values.iter().all(|value| *value == [0.0, 0.0, 1.0]));
                    returned_output = true;
                    Ok::<_, input::InputError>(())
                });
                assert_eq!(returned_output, stop >= 24);
                assert_eq!(
                    polls.load(Ordering::Relaxed),
                    if stop == usize::MAX { 25 } else { stop + 1 }
                );
                let failure = if stop == usize::MAX {
                    result.unwrap();
                    None
                } else {
                    assert_cancelled(result);
                    Some(StorePreparationFailureClass::Control)
                };
                assert_eq!(live_storage(operation), physical);
                (keys, failure)
            },
        );
        finish(operation, keys, failure, completed, completed);
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        assert!(primitive.normals(AttributeDomain::Corner).is_none());
    }
}

#[test]
fn enlarged_order_admission_rejects_without_retrying_the_general_algorithm() {
    let (scene, import) = common::canonical_triangle_import().into_parts();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let positions = primitive.positions().unwrap();
    let generation = scene.generation();
    let ids = [0_u32, 1, 2, 0, 1, 2];
    // Six output rows admit an eight-row envelope. C=6 used eight order slots;
    // C+V=9 now requires sixteen. Even the smallest output backing rejects the latter.
    let workspace_limit =
        8 * std::mem::size_of::<[f32; 3]>() as u64 + 8 * std::mem::size_of::<usize>() as u64;
    let (operation, (keys, completed)) =
        with_operation(&scene, PostProcessControl::default(), |operation, keys| {
            let physical = live_storage(operation);
            // The terminal snapshot already occupies this invocation's scratch role.
            let snapshot_bytes = operation
                .direct
                .with_exclusive_execution::<_, StoreRuntimeError>(|active| {
                    active.dimension_state(keys.scratch)
                })
                .unwrap()
                .live_bytes();
            let limit = snapshot_bytes + workspace_limit;
            let mut returned_output = false;
            let result: Result<(), input::InputError> =
                with_initial_work(operation, keys, |active| {
                    active
                        .tighten_dimension_policy(
                            keys.scratch,
                            DimensionPolicy::reservable_bytes(0, 0, 0, limit),
                        )
                        .unwrap();
                    input::generate(
                        input::NormalInput::projected(
                            positions,
                            Some(&ids),
                            None,
                            6,
                            NormalMode::Smooth,
                            false,
                        ),
                        active,
                        keys,
                    )?;
                    returned_output = true;
                    Ok(())
                });
            assert!(
                !returned_output,
                "storage rejection must not retry the general workspace"
            );
            let Err(input::InputError::Runtime(StoreRuntimeError::Ledger(
                LedgerCause::LimitExceeded {
                    dimension,
                    class,
                    value,
                    limit: actual_limit,
                },
            ))) = result
            else {
                panic!("expected the enlarged scratch admission error, got {result:?}");
            };
            assert_eq!(dimension, keys.scratch);
            assert_eq!(class, CounterClass::Live);
            assert_eq!(actual_limit, limit);
            assert!(value > limit);
            assert_eq!(live_storage(operation), physical);
            // Only output storage's two share units and its one six-row chunk completed.
            let completed = ENTRY_WORK + 3;
            (keys, completed)
        });
    finish(
        operation,
        keys,
        Some(StorePreparationFailureClass::Ledger),
        completed,
        completed,
    );
    assert_eq!(scene.generation(), generation);
    assert!(import.matches_scene(&scene));
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
}

#[test]
fn projected_dense_action_denial_keeps_sort_and_output_prefixes() {
    let (scene, import) = common::canonical_triangle_import().into_parts();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let positions = primitive.positions().unwrap();
    let generation = scene.generation();
    // Flat: after startup, share2+init1+validation1+face/output1 complete five actions.
    // Smooth: three shares and three initialization chunks precede validation and face work.
    // Ordering adds four actions; each of three buckets completes four more.
    // A hard group uses one proof, one identity chunk, and bounded heap levels/extractions
    // before the same candidate protocol.
    let hard_groups = [0_u32];
    for (mode, groups, allowed, complete) in [
        (NormalMode::Flat, None, ENTRY_WORK + 2, ENTRY_WORK + 5), // Denied initialization.
        (NormalMode::Flat, None, ENTRY_WORK + 3, ENTRY_WORK + 5), // Denied position chunk.
        (NormalMode::Flat, None, ENTRY_WORK + 4, ENTRY_WORK + 5), // Denied face/output chunk.
        (NormalMode::Flat, None, ENTRY_WORK + 5, ENTRY_WORK + 5),
        (NormalMode::Smooth, None, ENTRY_WORK + 11, ENTRY_WORK + 27), // Denied reset chunk.
        (NormalMode::Smooth, None, ENTRY_WORK + 12, ENTRY_WORK + 27), // Denied histogram chunk.
        (NormalMode::Smooth, None, ENTRY_WORK + 13, ENTRY_WORK + 27), // Denied prefix chunk.
        (NormalMode::Smooth, None, ENTRY_WORK + 14, ENTRY_WORK + 27), // Denied scatter chunk.
        (NormalMode::Smooth, None, ENTRY_WORK + 18, ENTRY_WORK + 27), // Denied first bucket output.
        (NormalMode::Smooth, None, ENTRY_WORK + 26, ENTRY_WORK + 27),
        (NormalMode::Smooth, None, ENTRY_WORK + 27, ENTRY_WORK + 27),
        (
            NormalMode::Smooth,
            Some(hard_groups.as_slice()),
            ENTRY_WORK + 11,
            ENTRY_WORK + 29,
        ),
        (
            NormalMode::Smooth,
            Some(hard_groups.as_slice()),
            ENTRY_WORK + 12,
            ENTRY_WORK + 29,
        ),
        (
            NormalMode::Smooth,
            Some(hard_groups.as_slice()),
            ENTRY_WORK + 13,
            ENTRY_WORK + 29,
        ),
        (
            NormalMode::Smooth,
            Some(hard_groups.as_slice()),
            ENTRY_WORK + 28,
            ENTRY_WORK + 29,
        ),
        (
            NormalMode::Smooth,
            Some(hard_groups.as_slice()),
            ENTRY_WORK + 29,
            ENTRY_WORK + 29,
        ),
    ] {
        for class in [CounterClass::Attempted, CounterClass::Consumed] {
            let polls = Arc::new(AtomicUsize::new(0));
            let (operation, (keys, failure)) = with_operation(
                &scene,
                PostProcessControl::default().with_cancellation_signal(StopAtPoll {
                    polls: polls.clone(),
                    stop: usize::MAX,
                    panic: false,
                }),
                |operation, keys| {
                    polls.store(0, Ordering::Relaxed);
                    let physical = live_storage(operation);
                    let mut returned_output = false;
                    let result = with_initial_work(operation, keys, |active| {
                        restrict_work(active, keys, class, allowed);
                        let generated = input::generate(
                            input::NormalInput::projected(
                                positions,
                                primitive.indices(),
                                groups,
                                3,
                                mode,
                                false,
                            ),
                            active,
                            keys,
                        )?;
                        let SceneVectorValues::F32(values) = generated.values() else {
                            panic!("F32 positions must keep F32 output");
                        };
                        assert_eq!(values, [[0.0, 0.0, 1.0]; 3].as_slice());
                        returned_output = true;
                        Ok::<_, input::InputError>(())
                    });
                    assert_eq!(returned_output, allowed == complete);
                    let failure = if allowed == complete {
                        result.unwrap();
                        None
                    } else {
                        assert_budget_rejection(result, keys, class, allowed);
                        Some(StorePreparationFailureClass::Ledger)
                    };
                    assert_eq!(live_storage(operation), physical);
                    (keys, failure)
                },
            );
            finish(
                operation,
                keys,
                failure,
                allowed + u64::from(failure.is_some()),
                allowed,
            );
            assert_eq!(scene.generation(), generation);
            assert!(import.matches_scene(&scene));
            assert_eq!(primitive.indices(), Some([0, 1, 2].as_slice()));
            assert_eq!(
                primitive.positions().unwrap().data(),
                AttributeData::DenseF32 {
                    lanes: 3,
                    values: &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                }
            );
            assert!(primitive.normals(AttributeDomain::Corner).is_none());
        }
    }
}

#[test]
fn real_runtime_kernel_output_rejection_preserves_the_written_prefix() {
    let scene = common::canonical_triangle_scene();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    // Without adapter scratch, one position chunk precedes three face/output chunks.
    // Inspect two full chunks and the one-face tail in real destination storage.
    let ids = [0, 1, 2].repeat(43);
    let generation = scene.generation();
    for (chunks, written) in [(0, 0), (1, 63), (2, 126), (3, 129)] {
        let (operation, (keys, failure, allowed)) =
            with_operation(&scene, PostProcessControl::default(), |operation, keys| {
                let physical = live_storage(operation);
                let allowed = ENTRY_WORK + 1 + chunks;
                let mut output = [[73.0; 3]; 129];
                let result = with_initial_work(operation, keys, |active| {
                    if chunks < 3 {
                        restrict_work(active, keys, CounterClass::Attempted, allowed);
                    }
                    kernel::generate_into(
                        kernel::Input {
                            positions: primitive.positions().unwrap(),
                            vertex_ids: kernel::VertexIds::Indexed(&ids),
                            smoothing_groups: None,
                        },
                        kernel::Mode::Flat,
                        kernel::Output::F32(&mut output),
                        kernel::Workspace {
                            corner_order: &mut [],
                            vertex_cursors: None,
                            face_crosses: None,
                        },
                        |event| match event {
                            kernel::WorkEvent::Begin(kind) => {
                                active.begin_action(kind.control_cost())
                            }
                            kernel::WorkEvent::Complete => active.complete_action(),
                            kernel::WorkEvent::Checkpoint => active.checkpoint(),
                        },
                    )
                    .map_err(input::InputError::Kernel)
                });
                assert!(
                    output[..written]
                        .iter()
                        .all(|value| *value == [0.0, 0.0, 1.0])
                );
                assert!(output[written..].iter().all(|value| *value == [73.0; 3]));
                assert_eq!(live_storage(operation), physical);
                if chunks < 3 {
                    assert_budget_rejection(result, keys, CounterClass::Attempted, allowed);
                    (keys, Some(StorePreparationFailureClass::Ledger), allowed)
                } else {
                    result.unwrap();
                    (keys, None, allowed)
                }
            });
        finish(
            operation,
            keys,
            failure,
            allowed + u64::from(failure.is_some()),
            allowed,
        );
        assert_eq!(scene.generation(), generation);
        assert!(primitive.normals(AttributeDomain::Corner).is_none());
    }
}

struct SparseTriangle;

impl baozi_import::Format for SparseTriangle {
    type Options = baozi_import::NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut baozi_import::RegistryBuildScope<'_>,
    ) -> Result<baozi_import::CompiledOptions<Self::Options>, baozi_import::OptionCompileError>
    {
        baozi_import::NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> baozi_import::FormatDescriptor {
        baozi_import::FormatDescriptor::builder(
            baozi_core::FormatId::new("dev.baozi.test.normal-runtime-sparse").unwrap(),
            "Sparse normal runtime triangle",
        )
        .encoding(baozi_import::FormatEncoding::Binary)
        .capabilities([(
            baozi_import::FormatCapability::Geometry,
            baozi_import::CapabilityStatus::Supported,
        )])
        .build()
        .unwrap()
    }

    fn detect(
        &self,
        _: &baozi_import::Probe<'_>,
        _: &baozi_import::ReadHint,
        _: &mut baozi_import::DetectionScope<'_, '_>,
    ) -> baozi_import::DetectionResult<baozi_import::DetectionOutcome> {
        Ok(baozi_import::DetectionOutcome::Match(
            baozi_import::ReadConfidence::Certain,
        ))
    }

    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut baozi_import::ParseContext<'_, '_>,
    ) -> baozi_import::ParseResult<()> {
        use baozi_import::authoring::{
            AttributeSemantic, AuthoringRange, GeometryAttributeAuthoring,
            GeometryLogicalMeshAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
            Presence, StaticSceneBuilder,
        };
        let positions = [GeometryAttributeAuthoring::sparse_f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            &[1, 2],
            &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            &[0.0; 3],
        )];
        let primitives = [GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Present(&[0, 1, 2]),
            baozi_core::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, 1),
        )];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
        context.submit(
            StaticSceneBuilder::new(Presence::Present(&[]), &[])
                .with_scene_space(&baozi_core::SceneSpace::STANDARD_TARGET)
                .with_geometry(&meshes, &primitives, &positions, &[]),
        )
    }
}

#[test]
fn projected_sparse_action_denial_keeps_logical_read_face_and_output_prefixes() {
    use baozi_import::{
        FormatSelection, ImportConfigOverlay, ImportOperationControl, ImportRequest,
        ImportRequestLayer, OptionCompileLimits, RegistryBuildLimits, RegistryBuilder,
    };
    let mut registry = RegistryBuilder::new();
    registry.register(SparseTriangle).unwrap();
    let registry = registry.freeze(RegistryBuildLimits::default()).unwrap();
    let request = registry
        .plan(
            &ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
                ImportConfigOverlay::default().with_format_selection(FormatSelection::Forced(
                    baozi_core::FormatId::new("dev.baozi.test.normal-runtime-sparse").unwrap(),
                )),
            )),
            OptionCompileLimits::default(),
        )
        .unwrap();
    let (scene, import) = request
        .read_bytes(
            baozi_io::AssetPath::new("normals.fixture").unwrap(),
            b"sparse",
            ImportOperationControl::default(),
        )
        .unwrap()
        .into_parts();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let positions = primitive.positions().unwrap();
    assert!(kernel::PositionSource::is_sparse(&positions));
    assert!(!kernel::PositionSource::is_f64(&positions));
    let generation = scene.generation();
    // Sparse comparisons are pure internal reads. The semantic sequence equals the dense
    // triangle: after startup, share2+init1, one position chunk and one face/output chunk.
    for allowed in [
        ENTRY_WORK + 2,
        ENTRY_WORK + 3,
        ENTRY_WORK + 4,
        ENTRY_WORK + 5,
    ] {
        for class in [CounterClass::Attempted, CounterClass::Consumed] {
            let polls = Arc::new(AtomicUsize::new(0));
            let (operation, (keys, failure)) = with_operation(
                &scene,
                PostProcessControl::default().with_cancellation_signal(StopAtPoll {
                    polls: polls.clone(),
                    stop: usize::MAX,
                    panic: false,
                }),
                |operation, keys| {
                    polls.store(0, Ordering::Relaxed);
                    let physical = live_storage(operation);
                    let mut returned_output = false;
                    let result = with_initial_work(operation, keys, |active| {
                        restrict_work(active, keys, class, allowed);
                        let generated = input::generate(
                            input::NormalInput::projected(
                                positions,
                                primitive.indices(),
                                None,
                                3,
                                NormalMode::Flat,
                                false,
                            ),
                            active,
                            keys,
                        )?;
                        let SceneVectorValues::F32(values) = generated.values() else {
                            panic!("sparse F32 positions must keep F32 output");
                        };
                        assert_eq!(values, [[0.0, 0.0, 1.0]; 3]);
                        returned_output = true;
                        Ok::<_, input::InputError>(())
                    });
                    assert_eq!(returned_output, allowed == ENTRY_WORK + 5);
                    let failure = if allowed == ENTRY_WORK + 5 {
                        result.unwrap();
                        None
                    } else {
                        assert_budget_rejection(result, keys, class, allowed);
                        Some(StorePreparationFailureClass::Ledger)
                    };
                    assert_eq!(live_storage(operation), physical);
                    (keys, failure)
                },
            );
            finish(
                operation,
                keys,
                failure,
                allowed + u64::from(failure.is_some()),
                allowed,
            );
            assert_eq!(scene.generation(), generation);
            assert!(import.matches_scene(&scene));
            assert_eq!(primitive.indices(), Some([0, 1, 2].as_slice()));
            assert_eq!(
                primitive.positions().unwrap().data(),
                AttributeData::SparseF32 {
                    lanes: 3,
                    logical_count: 3,
                    indices: &[1, 2],
                    values: &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                    default: &[0.0; 3],
                }
            );
            assert!(primitive.normals(AttributeDomain::Corner).is_none());
        }
    }
}
