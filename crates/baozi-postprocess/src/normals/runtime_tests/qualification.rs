#![allow(
    clippy::result_large_err,
    reason = "qualification retains the real inline normal adapter failure vocabulary"
)]

use std::convert::Infallible;

use baozi_core::__scene_integration::integration::{SceneEditDirectCompletion, SceneVectorValues};
use baozi_core::{AttributeData, AttributeDomain, ValidatedScene};
use baozi_operation::{
    CancellationOrigin, ControlCause, CounterClass, DimensionPolicy, LedgerCause,
    StorePreparationFailureClass, StoreRuntimeError, StoreTerminalCause,
};

use super::{Arc, AtomicUsize, Ordering, StopAtPoll, common};
use crate::normals::{NormalMode, input, kernel};
use crate::operation::runtime;
use crate::{PostProcessControl, PostProcessDimension};

fn with_operation<T>(
    scene: &mut ValidatedScene,
    control: PostProcessControl,
    body: impl FnOnce(&mut runtime::DirectEditTransaction<'_>) -> T,
) -> (
    SceneEditDirectCompletion<PostProcessDimension, Infallible>,
    T,
) {
    runtime::with_test_operation(scene, control, body)
}

fn with_initial_work<R, E: From<StoreRuntimeError<PostProcessDimension>>>(
    operation: &mut runtime::DirectEditTransaction<'_>,
    body: impl FnOnce(&ValidatedScene, &mut runtime::ActiveRuntime<'_>) -> Result<R, E>,
) -> Result<R, E> {
    operation.with_action_execution(|source, active| {
        assert_eq!(
            active
                .work_counters(PostProcessDimension::Work as usize)
                .unwrap(),
            (0, 0)
        );
        active.tighten_dimension_policy(
            PostProcessDimension::SceneOutput as usize,
            DimensionPolicy::reservable_bytes(0, 0, 0),
        )?;
        body(source, active)
    })
}

fn finish(
    operation: SceneEditDirectCompletion<PostProcessDimension, Infallible>,
    failure: Option<StorePreparationFailureClass>,
    attempted: u64,
    consumed: u64,
) {
    assert!(operation.evidence.is_none());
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
    assert_eq!(
        (
            operation.resources.attempted_work(),
            operation.resources.consumed_work(),
        ),
        (attempted, consumed)
    );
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

fn assert_budget_rejection<Output: std::fmt::Debug>(
    result: Result<Output, input::InputError>,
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
    assert_eq!(dimension, PostProcessDimension::Work);
    assert_eq!(actual, class);
    assert_eq!((value, limit), (allowed + 1, allowed));
}

fn restrict_work(active: &mut runtime::ActiveRuntime<'_>, class: CounterClass, allowed: u64) {
    let attempted = if class == CounterClass::Attempted {
        allowed
    } else {
        runtime::MAX_WORK
    };
    active
        .tighten_dimension_policy(
            PostProcessDimension::Work as usize,
            DimensionPolicy::counter(attempted, allowed),
        )
        .unwrap();
}

#[test]
fn projected_flat_cancellation_keeps_periodic_and_final_short_region_prefixes() {
    // 66 Face output rows form three initialization chunks. F32 proceeds to the face phase.
    // Each face chunk combines evaluation and output for at most25 faces (250 credits).
    // The next chunk polls before its reads, including the final sixteen-face tail.
    const FACES: usize = 66;
    const CORNERS: u64 = 198;
    const BEFORE_FACES: u64 = 3;
    const COMPLETE: u64 = BEFORE_FACES + 3;
    let mut obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\n".to_vec();
    for _ in 0..FACES {
        obj.extend_from_slice(b"f 1 2 3\n");
    }
    let (mut scene, import) = common::import_obj(&obj).into_parts();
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

    // Region entry, allocation, kernel entry, before-face checkpoint, 2 weighted frontiers,
    // kernel final and execution final. Prefixes are literal action outcomes, not cost credits.
    for (stop, completed) in [
        (0, 0),
        (1, 0),
        (2, BEFORE_FACES),
        (3, BEFORE_FACES),
        (4, BEFORE_FACES + 1),
        (5, BEFORE_FACES + 2),
        (6, COMPLETE),
        (7, COMPLETE),
        (usize::MAX, COMPLETE),
    ] {
        let polls = Arc::new(AtomicUsize::new(0));
        let (operation, failure) = with_operation(
            &mut scene,
            PostProcessControl::default().with_cancellation_signal(StopAtPoll {
                polls: polls.clone(),
                stop,
                panic: false,
            }),
            |operation| {
                polls.store(0, Ordering::Relaxed);
                let mut returned_output = false;
                let result = with_initial_work(operation, |source, active| {
                    let primitive = source.primitive(target).unwrap();
                    let positions = primitive.positions().unwrap();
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
                    )?;
                    let SceneVectorValues::F32(values) = generated.values() else {
                        panic!("F32 positions must keep F32 normal output");
                    };
                    assert_eq!(generated.domain(), AttributeDomain::Face);
                    assert_eq!(values.len(), FACES);
                    assert!(values.iter().all(|value| *value == [0.0, 0.0, 1.0]));
                    returned_output = true;
                    Ok::<_, input::InputError>(())
                });
                assert_eq!(returned_output, stop >= 7);
                assert_eq!(
                    polls.load(Ordering::Relaxed),
                    if stop == usize::MAX { 8 } else { stop + 1 }
                );
                if stop == usize::MAX {
                    result.unwrap();
                    None
                } else {
                    assert_cancelled(result);
                    Some(StorePreparationFailureClass::Control)
                }
            },
        );
        finish(operation, failure, completed, completed);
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
        assert!(original.normals(AttributeDomain::Face).is_none());
        assert!(original.normals(AttributeDomain::Corner).is_none());
    }
}

#[test]
fn projected_smooth_cancellation_keeps_fused_face_and_vertex_prefixes() {
    const FACES: usize = 90;
    const CORNERS: u64 = 3 * FACES as u64;
    const BEFORE_FACES: u64 = 3 + 1 + 1;
    const COMPLETE: u64 = BEFORE_FACES + 10 + 1;
    let mut obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\ns 1\n".to_vec();
    for _ in 0..FACES {
        obj.extend_from_slice(b"f 1 2 3\n");
    }
    let (mut scene, import) = common::import_obj(&obj).into_parts();
    let generation = scene.generation();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let target = primitive.id();
    let positions = primitive.positions().unwrap();
    let groups = [1_u32; FACES];
    assert_eq!(positions.len(), 3);
    assert_eq!(primitive.indices().unwrap().len(), CORNERS as usize);

    for (stop, completed) in [
        (0, 0),
        (1, 0),
        (2, 3),
        (3, 4),
        (4, BEFORE_FACES),
        (5, BEFORE_FACES),
        (6, BEFORE_FACES + 1),
        (7, BEFORE_FACES + 2),
        (8, BEFORE_FACES + 3),
        (9, BEFORE_FACES + 4),
        (10, BEFORE_FACES + 5),
        (11, BEFORE_FACES + 6),
        (12, BEFORE_FACES + 7),
        (13, BEFORE_FACES + 8),
        (14, BEFORE_FACES + 9),
        (15, BEFORE_FACES + 10),
        (16, COMPLETE),
        (17, COMPLETE),
        (usize::MAX, COMPLETE),
    ] {
        let polls = Arc::new(AtomicUsize::new(0));
        let (operation, failure) = with_operation(
            &mut scene,
            PostProcessControl::default().with_cancellation_signal(StopAtPoll {
                polls: polls.clone(),
                stop,
                panic: false,
            }),
            |operation| {
                polls.store(0, Ordering::Relaxed);
                let mut returned_output = false;
                let result = with_initial_work(operation, |source, active| {
                    let primitive = source.primitive(target).unwrap();
                    let positions = primitive.positions().unwrap();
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
                    )?;
                    let SceneVectorValues::F32(values) = generated.values() else {
                        panic!("F32 positions must keep F32 normal output");
                    };
                    assert_eq!(generated.domain(), AttributeDomain::Vertex);
                    assert_eq!(values.len(), 3);
                    assert!(values.iter().all(|value| *value == [0.0, 0.0, 1.0]));
                    returned_output = true;
                    Ok::<_, input::InputError>(())
                });
                assert_eq!(returned_output, stop >= 17);
                assert_eq!(
                    polls.load(Ordering::Relaxed),
                    if stop == usize::MAX { 18 } else { stop + 1 }
                );
                if stop == usize::MAX {
                    result.unwrap();
                    None
                } else {
                    assert_cancelled(result);
                    Some(StorePreparationFailureClass::Control)
                }
            },
        );
        finish(operation, failure, completed, completed);
        assert_eq!(scene.generation(), generation);
        assert!(import.matches_scene(&scene));
        assert!(
            scene
                .primitive(target)
                .unwrap()
                .normals(AttributeDomain::Corner)
                .is_none()
        );
    }
}

#[test]
fn direct_accumulator_admission_rejects_without_retrying_the_general_algorithm() {
    let (mut scene, import) = common::canonical_triangle_import().into_parts();
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let generation = scene.generation();
    let ids = [0_u32, 1, 2, 0, 1, 2];
    let workspace_limit = 8 * std::mem::size_of::<[f32; 3]>() as u64;
    let startup_scratch = runtime::test_startup_scratch_bytes(&mut scene);
    let (operation, completed) =
        with_operation(&mut scene, PostProcessControl::default(), |operation| {
            let limit = startup_scratch + workspace_limit;
            let mut returned_output = false;
            let result: Result<(), input::InputError> =
                with_initial_work(operation, |source, active| {
                    let positions = source.primitive(target).unwrap().positions().unwrap();
                    active
                        .tighten_dimension_policy(
                            PostProcessDimension::ScratchBytes as usize,
                            DimensionPolicy::reservable_bytes(0, 0, limit),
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
                panic!("expected the direct state admission error, got {result:?}");
            };
            assert_eq!(dimension, PostProcessDimension::ScratchBytes);
            assert_eq!(class, CounterClass::Live);
            assert_eq!(actual_limit, limit);
            assert!(value > limit);
            0
        });
    finish(
        operation,
        Some(StorePreparationFailureClass::Ledger),
        completed,
        completed,
    );
    assert_eq!(scene.generation(), generation);
    assert!(import.matches_scene(&scene));
    assert!(
        scene
            .primitive(target)
            .unwrap()
            .normals(AttributeDomain::Corner)
            .is_none()
    );
}

#[test]
fn projected_dense_action_denial_keeps_initialization_and_face_output_prefixes() {
    let (mut scene, import) = common::canonical_triangle_import().into_parts();
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let generation = scene.generation();
    // Flat and nonshared Smooth initialize NormalValues, then evaluate and emit the face.
    // A single indexed face and non-indexed corners need no ordering or cross storage,
    // regardless of whether the smoothing group is absent, hard, or nonzero.
    let hard_groups = [0_u32];
    let smooth_groups = [1_u32];
    for (mode, indexed, groups) in [
        (NormalMode::Flat, true, None),
        (NormalMode::Flat, false, None),
        (NormalMode::Smooth, true, None),
        (NormalMode::Smooth, true, Some(hard_groups.as_slice())),
        (NormalMode::Smooth, true, Some(smooth_groups.as_slice())),
        (NormalMode::Smooth, false, None),
        (NormalMode::Smooth, false, Some(hard_groups.as_slice())),
        (NormalMode::Smooth, false, Some(smooth_groups.as_slice())),
    ] {
        for (class, allowed) in [
            (CounterClass::Attempted, 0),
            (CounterClass::Consumed, 0),
            (CounterClass::Attempted, 1),
            (CounterClass::Consumed, 1),
            (CounterClass::Attempted, 2),
            (CounterClass::Consumed, 2),
        ] {
            let polls = Arc::new(AtomicUsize::new(0));
            let (operation, failure) = with_operation(
                &mut scene,
                PostProcessControl::default().with_cancellation_signal(StopAtPoll {
                    polls: polls.clone(),
                    stop: usize::MAX,
                    panic: false,
                }),
                |operation| {
                    polls.store(0, Ordering::Relaxed);
                    let mut returned_output = false;
                    let result = with_initial_work(operation, |source, active| {
                        let primitive = source.primitive(target).unwrap();
                        let positions = primitive.positions().unwrap();
                        let indices = indexed.then(|| primitive.indices().unwrap());
                        restrict_work(active, class, allowed);
                        let generated = input::generate(
                            input::NormalInput::projected(
                                positions, indices, groups, 3, mode, false,
                            ),
                            active,
                        )?;
                        let SceneVectorValues::F32(values) = generated.values() else {
                            panic!("F32 positions must keep F32 output");
                        };
                        assert_eq!(generated.domain(), AttributeDomain::Face);
                        assert_eq!(values, [[0.0, 0.0, 1.0]].as_slice());
                        returned_output = true;
                        Ok::<_, input::InputError>(())
                    });
                    assert_eq!(returned_output, allowed == 2);
                    if allowed == 2 {
                        result.unwrap();
                        None
                    } else {
                        assert_budget_rejection(result, class, allowed);
                        Some(StorePreparationFailureClass::Ledger)
                    }
                },
            );
            finish(
                operation,
                failure,
                allowed + u64::from(failure.is_some()),
                allowed,
            );
            assert_eq!(scene.generation(), generation);
            assert!(import.matches_scene(&scene));
            let primitive = scene.primitive(target).unwrap();
            assert_eq!(primitive.indices(), Some([0, 1, 2].as_slice()));
            assert_eq!(
                primitive.positions().unwrap().data(),
                AttributeData::DenseF32 {
                    lanes: 3,
                    values: &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                }
            );
            assert!(primitive.normals(AttributeDomain::Face).is_none());
            assert!(primitive.normals(AttributeDomain::Corner).is_none());
        }
    }
}

#[test]
fn real_runtime_kernel_output_rejection_preserves_the_written_prefix() {
    let mut scene = common::canonical_triangle_scene();
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    // Without adapter scratch, F32 executes only the three face/output chunks.
    // Inspect two full chunks and the one-face tail in real destination storage.
    let ids = [0, 1, 2].repeat(51);
    let generation = scene.generation();
    for (chunks, written) in [(0, 0), (1, 25), (2, 50), (3, 51)] {
        let (operation, (failure, allowed)) =
            with_operation(&mut scene, PostProcessControl::default(), |operation| {
                let allowed = chunks;
                let mut output = [[73.0; 3]; 51];
                let result = with_initial_work(operation, |source, active| {
                    let primitive = source.primitive(target).unwrap();
                    if chunks < 3 {
                        restrict_work(active, CounterClass::Attempted, allowed);
                    }
                    kernel::generate_into(
                        kernel::Input {
                            positions: kernel::BoundPositions::new(primitive.positions().unwrap()),
                            vertex_ids: kernel::VertexIds::Indexed(&ids),
                            smoothing_groups: None,
                        },
                        kernel::Mode::Flat,
                        kernel::Output::F32(&mut output),
                        kernel::Workspace {
                            corner_order: &mut [],
                            vertex_cursors: None,
                            face_crosses: &mut [],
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
                if chunks < 3 {
                    assert_budget_rejection(result, CounterClass::Attempted, allowed);
                    (Some(StorePreparationFailureClass::Ledger), allowed)
                } else {
                    result.unwrap();
                    (None, allowed)
                }
            });
        finish(
            operation,
            failure,
            allowed + u64::from(failure.is_some()),
            allowed,
        );
        assert_eq!(scene.generation(), generation);
        assert!(
            scene
                .primitive(target)
                .unwrap()
                .normals(AttributeDomain::Face)
                .is_none()
        );
        assert!(
            scene
                .primitive(target)
                .unwrap()
                .normals(AttributeDomain::Corner)
                .is_none()
        );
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
            Presence, SceneAuthoringBatch,
        };
        let mut positions = [GeometryAttributeAuthoring::sparse_f32(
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
            SceneAuthoringBatch::from_nodes(Presence::Present(&[]), &[])
                .with_scene_space(&baozi_core::SceneSpace::STANDARD_TARGET)
                .with_geometry(&meshes, &primitives, &mut positions, &[]),
        )
    }
}

#[test]
fn projected_sparse_action_denial_keeps_initialization_and_face_output_prefixes() {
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
    let (mut scene, import) = request
        .read_bytes(
            baozi_io::AssetPath::new("normals.fixture").unwrap(),
            b"sparse",
            ImportOperationControl::default(),
        )
        .unwrap()
        .into_parts();
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    let target = primitive.id();
    let positions = primitive.positions().unwrap();
    let bound = kernel::BoundPositions::new(positions);
    assert!(kernel::PositionSource::is_sparse(&bound));
    assert!(!kernel::PositionSource::is_f64(&bound));
    let generation = scene.generation();
    // Sparse comparisons are pure internal reads. Flat and nonshared Smooth each execute
    // one NormalValues initialization chunk and one face/output chunk.
    let hard_groups = [0_u32];
    let smooth_groups = [1_u32];
    for (mode, indexed, groups) in [
        (NormalMode::Flat, true, None),
        (NormalMode::Flat, false, None),
        (NormalMode::Smooth, true, None),
        (NormalMode::Smooth, true, Some(hard_groups.as_slice())),
        (NormalMode::Smooth, true, Some(smooth_groups.as_slice())),
        (NormalMode::Smooth, false, None),
        (NormalMode::Smooth, false, Some(hard_groups.as_slice())),
        (NormalMode::Smooth, false, Some(smooth_groups.as_slice())),
    ] {
        for (class, allowed) in [
            (CounterClass::Attempted, 0),
            (CounterClass::Consumed, 0),
            (CounterClass::Attempted, 1),
            (CounterClass::Consumed, 1),
            (CounterClass::Attempted, 2),
            (CounterClass::Consumed, 2),
        ] {
            let polls = Arc::new(AtomicUsize::new(0));
            let (operation, failure) = with_operation(
                &mut scene,
                PostProcessControl::default().with_cancellation_signal(StopAtPoll {
                    polls: polls.clone(),
                    stop: usize::MAX,
                    panic: false,
                }),
                |operation| {
                    polls.store(0, Ordering::Relaxed);
                    let mut returned_output = false;
                    let result = with_initial_work(operation, |source, active| {
                        let primitive = source.primitive(target).unwrap();
                        let positions = primitive.positions().unwrap();
                        let indices = indexed.then(|| primitive.indices().unwrap());
                        restrict_work(active, class, allowed);
                        let generated = input::generate(
                            input::NormalInput::projected(
                                positions, indices, groups, 3, mode, false,
                            ),
                            active,
                        )?;
                        let SceneVectorValues::F32(values) = generated.values() else {
                            panic!("sparse F32 positions must keep F32 output");
                        };
                        assert_eq!(generated.domain(), AttributeDomain::Face);
                        assert_eq!(values, [[0.0, 0.0, 1.0]]);
                        returned_output = true;
                        Ok::<_, input::InputError>(())
                    });
                    assert_eq!(returned_output, allowed == 2);
                    if allowed == 2 {
                        result.unwrap();
                        None
                    } else {
                        assert_budget_rejection(result, class, allowed);
                        Some(StorePreparationFailureClass::Ledger)
                    }
                },
            );
            finish(
                operation,
                failure,
                allowed + u64::from(failure.is_some()),
                allowed,
            );
            assert_eq!(scene.generation(), generation);
            assert!(import.matches_scene(&scene));
            let primitive = scene.primitive(target).unwrap();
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
            assert!(primitive.normals(AttributeDomain::Face).is_none());
            assert!(primitive.normals(AttributeDomain::Corner).is_none());
        }
    }
}
