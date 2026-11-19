use super::{BuiltGeometryStreams, dense};
use baozi_core::{AttributeData, AttributeDomain, AttributeRef, AttributeSemanticRef};
use baozi_import::{
    ImportCause, ImportConfigOverlay, ImportFailure, ImportOperationControl, ImportReport,
    ImportRequest, ImportRequestLayer, ImportTerminalFailureClass, OptionCompileLimits,
    ParseContext, ParseResult, RegistryBuildLimits, RegistryBuilder, ResourceLimits,
    ResourceLimitsOverlay, ScopeAbortCause,
};
use baozi_io::AssetPath;
use baozi_operation::{CancellationToken, ControlCause};
use std::{cell::RefCell, marker::PhantomData, rc::Rc};

const PASSES: [&str; 5] = [
    "obj-dense-position-init-work",
    "obj-dense-position-discovery-work",
    "obj-dense-position-values-work",
    "obj-texcoord-corner-sources-work",
    "obj-normal-corner-sources-work",
];

#[derive(Debug)]
struct Captured {
    position_sources: Vec<usize>,
    texcoord_sources: Option<Vec<usize>>,
    normal_sources: Option<Vec<usize>>,
    positions: Vec<u32>,
    indices: Vec<u32>,
}

struct Probe {
    target: &'static str,
    cancel_after: Option<usize>,
    token: Option<CancellationToken>,
    started: bool,
    completed: usize,
    routes: Vec<bool>,
    captured: Vec<Captured>,
    position_pointers: Vec<usize>,
}

thread_local! {
    static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
}

struct ProbeGuard(PhantomData<Rc<()>>);

impl ProbeGuard {
    fn install(
        target: &'static str,
        cancel_after: Option<usize>,
        token: CancellationToken,
    ) -> Self {
        PROBE.with(|slot| {
            let mut slot = slot.borrow_mut();
            assert!(slot.is_none());
            *slot = Some(Probe {
                target,
                cancel_after,
                token: Some(token),
                started: false,
                completed: 0,
                routes: Vec::new(),
                captured: Vec::new(),
                position_pointers: Vec::new(),
            });
        });
        Self(PhantomData)
    }

    fn finish(self) -> Probe {
        PROBE.with(|slot| slot.borrow_mut().take().expect("active dense OBJ probe"))
    }
}

impl Drop for ProbeGuard {
    fn drop(&mut self) {
        let probe = PROBE.with(|slot| slot.borrow_mut().take());
        drop(probe);
    }
}

pub(super) fn before_rows(
    exec: &mut ParseContext<'_, '_>,
    resource: &'static str,
) -> ParseResult<()> {
    let token = PROBE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let probe = slot.as_mut()?;
        if probe.target != resource {
            return None;
        }
        probe.started = true;
        if probe.cancel_after == Some(0) {
            probe.token.take()
        } else {
            None
        }
    });
    if let Some(token) = token {
        token.cancel();
        exec.poll()?;
    }
    Ok(())
}

pub(super) fn row_completed(resource: &'static str) {
    let token = PROBE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let probe = slot.as_mut()?;
        if probe.target != resource {
            return None;
        }
        probe.completed += 1;
        if probe.cancel_after == Some(probe.completed) {
            probe.token.take()
        } else {
            None
        }
    });
    if let Some(token) = token {
        token.cancel();
    }
}

pub(super) fn general_segment() {
    PROBE.with(|slot| {
        if let Some(probe) = slot.borrow_mut().as_mut() {
            probe.routes.push(false);
        }
    });
}

pub(super) fn capture(positions: &[usize], built: &BuiltGeometryStreams<'_>) {
    PROBE.with(|slot| {
        if let Some(probe) = slot.borrow_mut().as_mut() {
            probe.routes.push(true);
            probe.captured.push(Captured {
                position_sources: positions.to_vec(),
                texcoord_sources: built
                    .corner_sources
                    .texcoords
                    .as_ref()
                    .map(|indices| indices.as_slice().to_vec()),
                normal_sources: built
                    .corner_sources
                    .normals
                    .as_ref()
                    .map(|indices| indices.as_slice().to_vec()),
                positions: bits(built.positions.as_slice()),
                indices: built.indices.as_slice().to_vec(),
            });
        }
    });
}

pub(super) fn owned_positions(positions: &[f32]) {
    PROBE.with(|slot| {
        if let Some(probe) = slot.borrow_mut().as_mut() {
            probe.position_pointers.push(positions.as_ptr() as usize);
        }
    });
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

fn assert_corner_f32(attribute: AttributeRef<'_>, expected_lanes: u8, expected: &[f32]) {
    assert_eq!(attribute.domain(), AttributeDomain::Corner);
    assert_eq!(attribute.lanes(), expected_lanes);
    assert_eq!(
        attribute.len(),
        expected.len() / usize::from(expected_lanes)
    );
    match attribute.data() {
        AttributeData::DenseF32 { lanes, values } => {
            assert_eq!(lanes, expected_lanes);
            assert_eq!(bits(values), bits(expected));
        }
        payload => panic!("expected dense f32 corner attribute, got {payload:?}"),
    }
}

#[allow(
    clippy::result_large_err,
    reason = "the test inspects the complete terminal failure evidence"
)]
fn read(
    bytes: &[u8],
    max_work: Option<u64>,
    token: CancellationToken,
) -> Result<ImportReport, ImportFailure> {
    let mut registry = RegistryBuilder::new();
    crate::register(&mut registry).unwrap();
    let mut limits = ResourceLimits::default();
    if let Some(limit) = max_work {
        limits.max_work_units = limit;
    }
    let request = ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
        ImportConfigOverlay::default()
            .with_resource_limits(ResourceLimitsOverlay::from_limits(limits)),
    ));
    let plan = registry
        .freeze(RegistryBuildLimits::default())
        .unwrap()
        .plan(&request, OptionCompileLimits::default())
        .unwrap();
    plan.read_bytes(
        AssetPath::new("dense-remap.obj").unwrap(),
        bytes,
        ImportOperationControl::default().with_cancellation(token),
    )
    .map_err(|failure| {
        failure
            .into_operation_failure()
            .expect("ordinary OBJ operation failure")
    })
}

fn failed_pass(
    bytes: &[u8],
    target: &'static str,
    cancel_after: Option<usize>,
    max_work: Option<u64>,
) -> (ImportFailure, Probe) {
    let token = CancellationToken::new();
    let guard = ProbeGuard::install(target, cancel_after, token.clone());
    let failure = read(bytes, max_work, token).expect_err("selected dense pass must fail");
    let probe = guard.finish();
    assert!(probe.started, "did not reach {target}");
    (failure, probe)
}

fn counts(failure: &ImportFailure) -> (u64, u64) {
    let usage = failure.resource_usage();
    (usage.attempted_work(), usage.consumed_work())
}

fn assert_cancelled(failure: &ImportFailure) {
    assert!(matches!(failure.cause(), ImportCause::Scope(abort)
        if matches!(abort.cause(), ScopeAbortCause::Control(ControlCause::Cancelled { .. }))));
}

fn wide_document(count: usize) -> String {
    let mut document = String::new();
    for source in 0..count {
        document.push_str(&format!("v {source} 0 0\nvt {source} 0\nvn 0 0 1\n"));
    }
    document.push('f');
    for source in (1..=count).rev() {
        document.push_str(&format!(" {source}/{source}/{source}"));
    }
    document.push('\n');
    document
}

#[test]
fn dense_choice_accounts_for_position_storage_minimum_capacity_and_overflow() {
    assert!(!dense::eligible(9, 10));
    assert!(dense::eligible(1, 1));
    assert!(dense::eligible(9, 8));
    assert!(dense::eligible(6, 3));
    assert!(!dense::eligible(usize::MAX, usize::MAX));
    // This allocation-free decision must not impose an unrelated fixed byte ceiling.
    assert!(dense::eligible(1 << 20, 1 << 19));
}

fn identity_document() -> String {
    let mut document = String::new();
    for source in 0..8 {
        let x = if source == 5 { 2 } else { source };
        if source == 7 {
            document.push_str("v -0 7 -0\nvt -0 0.75\nvn -0 1 -0\n");
        } else if source == 0 {
            document.push_str("v 0 0 0\nvt 99 99 99\nvn 0 0 1\n");
        } else {
            document.push_str(&format!("v {x} 0 0\nvt 0.5 -0\nvn 0 0 1\n"));
        }
    }
    document.push_str("o first\nf 8/8/8 3/3/3 8/8/8 6/6/6 3/3/3 6/6/6 8/8/8 3/3/3 6/6/6\n");
    document
}

#[test]
fn dense_staging_preserves_source_identity_order_and_signed_zero() {
    let token = CancellationToken::new();
    let guard = ProbeGuard::install("", None, token.clone());
    let report = read(identity_document().as_bytes(), None, token).unwrap();
    let probe = guard.finish();
    assert_eq!(probe.routes, [true]);
    let built = &probe.captured[0];
    assert_eq!(built.position_sources, [7, 2, 5]);
    for sources in [&built.texcoord_sources, &built.normal_sources] {
        assert_eq!(sources.as_deref(), Some(&[7, 2, 7, 5, 2, 5, 7, 2, 5][..]));
    }
    assert_eq!(built.indices, [0, 1, 0, 2, 1, 2, 0, 1, 2]);
    assert_eq!(
        built.positions,
        bits(&[-0.0, 7.0, -0.0, 2.0, 0.0, 0.0, 2.0, 0.0, 0.0]),
    );
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.vertex_count(), 3);
    assert_eq!(primitive.indices(), Some(built.indices.as_slice()));
    let positions = primitive.positions().unwrap();
    assert_eq!(positions.domain(), AttributeDomain::Vertex);
    let AttributeData::DenseF32 { lanes: 3, values } = positions.data() else {
        panic!("OBJ positions retain their completed F32 backing");
    };
    assert_eq!(probe.position_pointers.len(), 1);
    assert_eq!(values.as_ptr() as usize, probe.position_pointers[0]);
    assert_eq!(bits(values), built.positions);
    assert_corner_f32(
        primitive.texcoords(0, AttributeDomain::Corner).unwrap(),
        2,
        &[
            -0.0, 0.75, 0.5, -0.0, -0.0, 0.75, 0.5, -0.0, 0.5, -0.0, 0.5, -0.0, -0.0, 0.75, 0.5,
            -0.0, 0.5, -0.0,
        ],
    );
    assert_corner_f32(
        primitive.normals(AttributeDomain::Corner).unwrap(),
        3,
        &[
            -0.0, 1.0, -0.0, 0.0, 0.0, 1.0, -0.0, 1.0, -0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0,
            0.0, 1.0, -0.0, 1.0, -0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
        ],
    );
    let (scene, evidence) = report.into_parts();
    assert!(evidence.matches_scene(&scene));
}

#[test]
fn complete_source_coverage_preserves_corner_order_across_scalar_chunks() {
    let token = CancellationToken::new();
    let guard = ProbeGuard::install("", None, token.clone());
    let report = read(wide_document(130).as_bytes(), None, token).unwrap();
    let probe = guard.finish();
    let built = &probe.captured[0];
    let descending: Vec<usize> = (0..130).rev().collect();
    assert_eq!(built.position_sources, descending);
    for sources in [&built.texcoord_sources, &built.normal_sources] {
        assert_eq!(sources.as_deref(), Some(descending.as_slice()));
    }
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    let texcoords: Vec<f32> = (0..130)
        .rev()
        .flat_map(|source| [source as f32, 0.0])
        .collect();
    assert_corner_f32(
        primitive.texcoords(0, AttributeDomain::Corner).unwrap(),
        2,
        &texcoords,
    );
    assert_corner_f32(
        primitive.normals(AttributeDomain::Corner).unwrap(),
        3,
        &[0.0, 0.0, 1.0].repeat(130),
    );
    let (scene, evidence) = report.into_parts();
    assert!(evidence.matches_scene(&scene));
}

#[test]
fn dense_and_sparse_segments_choose_independently_and_do_not_alias() {
    let mut document = identity_document()
        .replacen("v -0 7 -0\n", "v -0 7 -0 0.25 0.5 0.75\n", 1)
        .replacen("o first\n", "o first\ns 7\ng first\n", 1);
    document.push_str("o sparse\nf 8/8/8 3/3/3 6/6/6\n");
    document.push_str("o last\nf 3/3/3 8/8/8 6/6/6 3/3/3 6/6/6 8/8/8 3/3/3 6/6/6 8/8/8\n");
    let token = CancellationToken::new();
    let guard = ProbeGuard::install("", None, token.clone());
    let report = read(document.as_bytes(), None, token).unwrap();
    let probe = guard.finish();
    assert_eq!(probe.routes, [true, false, true]);
    assert_eq!(probe.captured[0].position_sources, [7, 2, 5]);
    assert_eq!(probe.captured[1].position_sources, [2, 7, 5]);
    assert_eq!(probe.captured[1].indices, [0, 1, 2, 0, 2, 1, 0, 2, 1]);
    assert_eq!(probe.position_pointers.len(), 3);
    assert!(
        probe
            .position_pointers
            .windows(2)
            .all(|pair| pair[0] != pair[1])
    );
    assert_eq!(report.scene().mesh_count(), 3);
    let corner_sources: [&[usize]; 3] = [
        &[7, 2, 7, 5, 2, 5, 7, 2, 5],
        &[7, 2, 5],
        &[2, 7, 5, 2, 5, 7, 2, 5, 7],
    ];
    for (index, (mesh, sources)) in report.scene().meshes().zip(corner_sources).enumerate() {
        let primitive = mesh.primitives().next().unwrap();
        assert_eq!(
            primitive
                .attributes()
                .map(|attribute| (attribute.semantic(), attribute.domain()))
                .collect::<Vec<_>>(),
            [
                (AttributeSemanticRef::Position, AttributeDomain::Vertex),
                (AttributeSemanticRef::Normal, AttributeDomain::Corner),
                (AttributeSemanticRef::Texcoord(0), AttributeDomain::Corner),
                (AttributeSemanticRef::Color(0), AttributeDomain::Vertex),
                (AttributeSemanticRef::SmoothingGroup, AttributeDomain::Face),
                (
                    AttributeSemanticRef::Custom("obj:color_components"),
                    AttributeDomain::Vertex,
                ),
            ],
        );
        let positions = primitive.positions().unwrap();
        assert_eq!(positions.domain(), AttributeDomain::Vertex);
        assert_eq!(positions.len(), 3);
        let AttributeData::DenseF32 { lanes: 3, values } = positions.data() else {
            panic!("both OBJ materialization routes transfer dense F32 positions");
        };
        assert_eq!(values.as_ptr() as usize, probe.position_pointers[index]);
        let expected = if index == 2 {
            [2.0, 0.0, 0.0, -0.0, 7.0, -0.0, 2.0, 0.0, 0.0]
        } else {
            [-0.0, 7.0, -0.0, 2.0, 0.0, 0.0, 2.0, 0.0, 0.0]
        };
        assert_eq!(bits(values), bits(&expected));
        assert_eq!(
            primitive
                .attribute(
                    AttributeSemanticRef::Custom("obj:color_components"),
                    AttributeDomain::Vertex,
                )
                .unwrap()
                .data(),
            AttributeData::DenseU32 {
                lanes: 1,
                values: if index == 2 { &[0, 3, 0] } else { &[3, 0, 0] },
            },
        );
        assert_eq!(
            primitive
                .attribute(AttributeSemanticRef::SmoothingGroup, AttributeDomain::Face)
                .unwrap()
                .data(),
            AttributeData::DenseU32 {
                lanes: 1,
                values: &[7],
            },
        );
        let texcoords: Vec<f32> = sources
            .iter()
            .flat_map(|source| {
                if *source == 7 {
                    [-0.0, 0.75]
                } else {
                    [0.5, -0.0]
                }
            })
            .collect();
        let normals: Vec<f32> = sources
            .iter()
            .flat_map(|source| {
                if *source == 7 {
                    [-0.0, 1.0, -0.0]
                } else {
                    [0.0, 0.0, 1.0]
                }
            })
            .collect();
        assert_corner_f32(
            primitive.texcoords(0, AttributeDomain::Corner).unwrap(),
            2,
            &texcoords,
        );
        assert_corner_f32(
            primitive.normals(AttributeDomain::Corner).unwrap(),
            3,
            &normals,
        );
    }
}

#[test]
fn every_retained_pass_cancels_at_a_physical_prefix_and_preserves_short_tails() {
    let document = wide_document(130);
    for target in PASSES {
        let (before, probe) = failed_pass(document.as_bytes(), target, Some(0), None);
        assert_cancelled(&before);
        assert_eq!(probe.completed, 0);
        let (attempted, consumed) = counts(&before);
        for (cancel_after, expected) in [(3, 32), (129, 130)] {
            let (failure, probe) =
                failed_pass(document.as_bytes(), target, Some(cancel_after), None);
            assert_cancelled(&failure);
            assert_eq!(probe.completed, expected, "{target}");
            assert!(probe.completed - cancel_after <= 31, "{target}");
            let prefix = attempted + expected as u64;
            assert_eq!(counts(&failure), (prefix, consumed), "{target}");
        }
    }
}

#[test]
fn denied_retained_pass_admission_never_mutates_or_consumes_the_next_rows() {
    let document = wide_document(130);
    for target in PASSES {
        let (before, _) = failed_pass(document.as_bytes(), target, Some(0), None);
        let (attempted, consumed) = counts(&before);
        let (failure, probe) = failed_pass(document.as_bytes(), target, None, Some(attempted));
        match failure.cause() {
            ImportCause::Scope(abort) => {
                assert!(matches!(abort.cause(), ScopeAbortCause::Ledger(_)));
            }
            ImportCause::OperationTerminal(terminal) => {
                assert_eq!(terminal.class(), ImportTerminalFailureClass::Ledger);
            }
            cause => panic!("expected dense admission rejection, got {cause:?}"),
        }
        assert_eq!(probe.completed, 0, "{target}");
        assert_eq!(counts(&failure), (attempted + 32, consumed), "{target}");
    }
}

#[test]
fn singleton_sources_do_not_alias_zero_or_consume_a_full_work_chunk() {
    let document = b"v -0 0 -0\nvt -0 0 0\nvn -0 0 1\nf 1/1/1 1/1/1 1/1/1 1/1/1 1/1/1 1/1/1 1/1/1 1/1/1 1/1/1\n";
    let token = CancellationToken::new();
    let guard = ProbeGuard::install("", None, token.clone());
    let report = read(document, None, token).unwrap();
    let probe = guard.finish();
    let built = &probe.captured[0];
    assert_eq!(built.position_sources, [0]);
    assert_eq!(built.texcoord_sources.as_deref(), Some(&[0; 9][..]));
    assert_eq!(built.normal_sources.as_deref(), Some(&[0; 9][..]));
    assert_eq!(built.indices, [0; 9]);
    assert_eq!(built.positions, bits(&[-0.0, 0.0, -0.0]));
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.vertex_count(), 1);
    assert_corner_f32(
        primitive.texcoords(0, AttributeDomain::Corner).unwrap(),
        3,
        &[-0.0, 0.0, 0.0].repeat(9),
    );
    assert_corner_f32(
        primitive.normals(AttributeDomain::Corner).unwrap(),
        3,
        &[-0.0, 0.0, 1.0].repeat(9),
    );
    for target in PASSES {
        let (before, _) = failed_pass(document, target, Some(0), None);
        let (attempted, consumed) = counts(&before);
        let (failure, probe) = failed_pass(document, target, Some(1), None);
        assert_cancelled(&failure);
        let expected = if target.contains("discovery") || target.contains("corner-sources") {
            9
        } else {
            1
        };
        assert_eq!(probe.completed, expected, "{target}");
        assert_eq!(
            counts(&failure),
            (attempted + expected as u64, consumed),
            "{target}"
        );
    }
}
