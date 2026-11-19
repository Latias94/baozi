use crate::{FORMAT_ID, StlImporter};
use baozi_core::{
    AttributeData, AttributeDomain, AttributeSemanticRef, TopologyKind, ValidatedScene,
};
use baozi_import::{
    CauseOwner, ImportCause, ImportConfigOverlay, ImportDimension, ImportFailure,
    ImportOperationControl, ImportPhase, ImportPlan, ImportReport, ImportRequest,
    ImportRequestLayer, ImportTerminalCause, ImportTerminalFailureClass,
    MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, OptionCompileLimits, RegistryBuildLimits, RegistryBuilder,
    ResourceLimits, ResourceLimitsOverlay, ScopeAbortCause,
};
use baozi_io::AssetPath;
use baozi_operation::{CancellationOrigin, CancellationToken, ControlCause};
use std::cell::RefCell;
use std::fmt::Write;

const FACET_COUNT: usize = 1025;
const COLORED_FACET_COUNT: usize = 8193;

thread_local! {
    static FACET_SCAN_PROBE: RefCell<Option<(usize, CancellationToken)>> = const { RefCell::new(None) };
}

struct ScopedFacetScanProbe;

impl ScopedFacetScanProbe {
    fn install(token: CancellationToken) -> Self {
        FACET_SCAN_PROBE.with(|slot| {
            assert!(slot.borrow().is_none());
            *slot.borrow_mut() = Some((0, token));
        });
        Self
    }

    fn finish(self) -> usize {
        FACET_SCAN_PROBE.with(|slot| slot.borrow_mut().take().unwrap().0)
    }
}

impl Drop for ScopedFacetScanProbe {
    fn drop(&mut self) {
        FACET_SCAN_PROBE.with(|slot| *slot.borrow_mut() = None);
    }
}

pub(super) fn facet_scan_completed(faces: usize) {
    let token = FACET_SCAN_PROBE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let (scanned, token) = slot.as_mut()?;
        *scanned += faces;
        Some(token.clone())
    });
    if let Some(token) = token {
        token.cancel();
    }
}

#[derive(Clone, Copy, Debug)]
struct WrittenPrefix {
    rows: usize,
    positions: usize,
    normals: usize,
    last_position: Option<[f32; 3]>,
    last_normal: Option<[f32; 3]>,
}

struct Probe {
    target: usize,
    token: Option<CancellationToken>,
    cancelled_at: Option<WrittenPrefix>,
    last: Option<WrittenPrefix>,
    observations: usize,
    cancel_requests: usize,
    owned_fields: Vec<[usize; 2]>,
}

thread_local! {
    static WRITE_PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
}

struct ScopedProbe;

impl ScopedProbe {
    fn install(target: usize, token: CancellationToken) -> Self {
        WRITE_PROBE.with(|slot| {
            let mut slot = slot.borrow_mut();
            assert!(
                slot.is_none(),
                "a write probe must not replace an active probe"
            );
            *slot = Some(Probe {
                target,
                token: Some(token),
                cancelled_at: None,
                last: None,
                observations: 0,
                cancel_requests: 0,
                owned_fields: Vec::new(),
            });
        });
        Self
    }

    fn finish(self) -> Probe {
        WRITE_PROBE.with(|slot| slot.borrow_mut().take().expect("active write probe"))
    }
}

impl Drop for ScopedProbe {
    fn drop(&mut self) {
        let probe = WRITE_PROBE.with(|slot| slot.borrow_mut().take());
        drop(probe);
    }
}

pub(super) fn facet_written(facets: usize, positions: &[[f32; 3]], normals: &[[f32; 3]]) {
    record_write(WrittenPrefix {
        rows: facets,
        positions: positions.len(),
        normals: normals.len(),
        last_position: positions.last().copied(),
        last_normal: normals.last().copied(),
    });
}

pub(super) fn ascii_buffers_finished(positions: &[[f32; 3]], normals: &[[f32; 3]]) {
    WRITE_PROBE.with(|slot| {
        if let Some(probe) = slot.borrow_mut().as_mut() {
            probe.owned_fields.push([
                positions.as_ptr().cast::<f32>() as usize,
                normals.as_ptr().cast::<f32>() as usize,
            ]);
        }
    });
}

fn record_write(prefix: WrittenPrefix) {
    let token = WRITE_PROBE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let probe = slot.as_mut()?;
        probe.last = Some(prefix);
        probe.observations += 1;
        let complete_row = prefix.positions == 3 * prefix.rows && prefix.normals == prefix.rows;
        if complete_row && prefix.rows == probe.target && probe.cancelled_at.is_none() {
            probe.cancelled_at = Some(prefix);
            probe.cancel_requests += 1;
            probe.token.take()
        } else {
            None
        }
    });
    if let Some(token) = token {
        token.cancel();
    }
}

#[derive(Clone, Copy, Debug)]
struct SourcePrefix {
    start: usize,
    end: usize,
    last_scalar: f32,
}

struct SourceProbe {
    field: &'static str,
    target: usize,
    token: Option<CancellationToken>,
    observations: usize,
    cancelled_at: Option<SourcePrefix>,
    last: Option<SourcePrefix>,
}

thread_local! {
    static SOURCE_PROBE: RefCell<Option<SourceProbe>> = const { RefCell::new(None) };
}

struct ScopedSourceProbe;

impl ScopedSourceProbe {
    fn install(field: &'static str, target: usize, token: CancellationToken) -> Self {
        SOURCE_PROBE.with(|slot| {
            let mut slot = slot.borrow_mut();
            assert!(slot.is_none());
            *slot = Some(SourceProbe {
                field,
                target,
                token: Some(token),
                observations: 0,
                cancelled_at: None,
                last: None,
            });
        });
        Self
    }

    fn finish(self) -> SourceProbe {
        SOURCE_PROBE.with(|slot| slot.borrow_mut().take().unwrap())
    }
}

impl Drop for ScopedSourceProbe {
    fn drop(&mut self) {
        let probe = SOURCE_PROBE.with(|slot| slot.borrow_mut().take());
        drop(probe);
    }
}

pub(super) fn binary_values_read(field: &'static str, start: usize, values: &[f32]) {
    let token = SOURCE_PROBE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let probe = slot.as_mut()?;
        if probe.field != field || values.is_empty() {
            return None;
        }
        assert_eq!(start, probe.last.map_or(0, |last| last.end));
        let prefix = SourcePrefix {
            start,
            end: start + values.len(),
            last_scalar: *values.last().unwrap(),
        };
        probe.last = Some(prefix);
        probe.observations += 1;
        if probe.observations == probe.target {
            probe.cancelled_at = Some(prefix);
            probe.token.take()
        } else {
            None
        }
    });
    if let Some(token) = token {
        token.cancel();
    }
}

fn import_plan() -> ImportPlan {
    import_plan_with_limits(ResourceLimits::default())
}

fn import_plan_with_limits(limits: ResourceLimits) -> ImportPlan {
    let mut registry = RegistryBuilder::new();
    registry
        .register(StlImporter)
        .expect("real STL registration");
    registry
        .freeze(RegistryBuildLimits::default())
        .expect("STL registry freezes")
        .plan(
            &ImportRequest::from_layers(
                ImportRequestLayer::default(),
                ImportRequestLayer::new(
                    ImportConfigOverlay::default()
                        .with_resource_limits(ResourceLimitsOverlay::from_limits(limits)),
                ),
            ),
            OptionCompileLimits::default(),
        )
        .expect("STL plan compiles")
}

fn ascii_fixture() -> Vec<u8> {
    let mut document = String::from("solid p6\n");
    for face in 0..FACET_COUNT {
        writeln!(
            document,
            "facet normal 0 0 1\nouter loop\nvertex {face} 0 0\nvertex {} 0 0\nvertex {face} 1 0\nendloop\nendfacet",
            face + 1,
        )
        .expect("writing an in-memory STL fixture");
    }
    document.push_str("endsolid p6\n");
    assert!(document.len() > 8192);
    assert_eq!(document.lines().count(), 2 + 7 * FACET_COUNT);
    document.into_bytes()
}

fn binary_fixture(facets: usize, colored: bool) -> Vec<u8> {
    let mut bytes = vec![0; 80];
    bytes[..6].copy_from_slice(b"P6 STL");
    bytes.extend_from_slice(&u32::try_from(facets).unwrap().to_le_bytes());
    for face in 0..facets {
        let x = face as f32;
        for value in [0.0, 0.0, 1.0, x, 0.0, 0.0, x + 1.0, 0.0, 0.0, x, 1.0, 0.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let attribute: u16 = if colored {
            [0xfc00, 0x83e0, 0x801f][face % 3]
        } else {
            0
        };
        bytes.extend_from_slice(&attribute.to_le_bytes());
    }
    assert_eq!(bytes.len(), 84 + 50 * facets);
    bytes
}

fn facet_color(face: usize) -> [f32; 4] {
    match face % 3 {
        0 => [1.0, 0.0, 0.0, 1.0],
        1 => [0.0, 1.0, 0.0, 1.0],
        _ => [0.0, 0.0, 1.0, 1.0],
    }
}

fn assert_scene(scene: &ValidatedScene, facets: usize, colored: bool) {
    assert_eq!(scene.mesh_count(), 1);
    assert_eq!(scene.primitive_count(), 1);
    assert_eq!(scene.attribute_count(), if colored { 3 } else { 2 });
    let mesh = scene.meshes().next().expect("one retained STL mesh");
    assert_eq!(mesh.primitive_count(), 1);
    let primitive = mesh
        .primitives()
        .next()
        .expect("one retained STL primitive");
    assert_eq!(primitive.topology(), TopologyKind::TriangleList);
    assert_eq!(primitive.face_count() as usize, facets);
    assert_eq!(primitive.vertex_count() as usize, 3 * facets);
    assert_eq!(primitive.corner_count() as usize, 3 * facets);
    assert!(primitive.indices().is_none());
    let positions = primitive.positions().expect("retained STL positions");
    assert_eq!(positions.len(), 3 * facets);
    let AttributeData::DenseF32 { lanes: 3, values } = positions.data() else {
        panic!("STL positions must be dense XYZ");
    };
    assert_eq!(values.len(), 9 * facets);
    for (face, actual) in values.as_chunks::<9>().0.iter().enumerate() {
        let x = face as f32;
        assert_eq!(*actual, [x, 0.0, 0.0, x + 1.0, 0.0, 0.0, x, 1.0, 0.0]);
    }
    let normals = primitive
        .normals(AttributeDomain::Face)
        .expect("retained STL normals");
    assert_eq!(normals.len(), facets);
    let AttributeData::DenseF32 { lanes: 3, values } = normals.data() else {
        panic!("STL normals must be dense XYZ");
    };
    assert_eq!(values.len(), 3 * facets);
    for actual in values.as_chunks::<3>().0 {
        assert_eq!(*actual, [0.0, 0.0, 1.0]);
    }
    let colors = primitive.attribute(AttributeSemanticRef::Color(0), AttributeDomain::Face);
    assert_eq!(colors.is_some(), colored);
    if let Some(colors) = colors {
        assert_eq!(colors.len(), facets);
        let AttributeData::DenseF32 { lanes: 4, values } = colors.data() else {
            panic!("STL colors must be dense RGBA");
        };
        assert_eq!(values.len(), 4 * facets);
        for (face, actual) in values.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(*actual, facet_color(face));
        }
    }
}

fn retain_scene(report: ImportReport, facets: usize, colored: bool) -> ValidatedScene {
    assert_eq!(report.format().id().as_str(), FORMAT_ID);
    assert!(report.diagnostics().is_empty());
    assert!(report.loss_evidence().is_empty());
    let (scene, evidence) = report.into_parts();
    assert!(evidence.matches_scene(&scene));
    drop(evidence);
    assert_scene(&scene, facets, colored);
    scene
}

fn assert_signal_failure(failure: &ImportFailure, source: &AssetPath) {
    assert_eq!(failure.cause().owner(), CauseOwner::Operation);
    assert!(
        matches!(
            failure.cause(),
            ImportCause::Scope(abort) if matches!(
                abort.cause(),
                ScopeAbortCause::Control(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal,
                })
            )
        ),
        "expected the exact Signal control cause: {failure:?}"
    );
    assert_eq!(
        failure.selected_format().map(|format| format.as_str()),
        Some(FORMAT_ID)
    );
    assert_eq!(failure.source_identity(), source);
    assert!(failure.terminal_control_cause().is_none());
    assert_eq!(
        failure.last_completed().phase(),
        ImportPhase::SelectionCompleted
    );
    assert!(failure.diagnostics().is_empty());
    assert!(failure.loss_evidence().is_empty());
    let ImportTerminalCause::Failure(terminal) = failure.resource_usage().terminal_cause() else {
        panic!("cancelled STL must have terminal failure evidence");
    };
    assert_eq!(terminal.class(), ImportTerminalFailureClass::Control);
    // Terminal resource usage projects Cancelled to control code 1; the scope preserves its origin.
    assert_eq!(terminal.code(), 1);
    assert!(failure.resource_usage().consumed_work() <= failure.resource_usage().attempted_work());
}

fn assert_probe(probe: &Probe, token: &CancellationToken, total_rows: usize) -> WrittenPrefix {
    assert!(token.is_cancelled());
    assert_eq!(probe.cancel_requests, 1);
    assert!(probe.token.is_none());
    let raised = probe
        .cancelled_at
        .expect("the requested physical prefix must be reached");
    assert_eq!(raised.rows, probe.target);
    let last = probe.last.expect("actual written geometry prefix");
    assert!(
        last.rows >= raised.rows && last.rows <= total_rows,
        "{last:?}"
    );
    assert_eq!(probe.observations, last.rows);
    assert_eq!(raised.positions, 3 * probe.target);
    assert_eq!(raised.normals, probe.target);
    assert_eq!(
        raised.last_position,
        Some([(probe.target - 1) as f32, 1.0, 0.0])
    );
    assert_eq!(
        last.last_position,
        Some([(last.positions / 3 - 1) as f32, 1.0, 0.0])
    );
    assert_eq!(last.last_normal, Some([0.0, 0.0, 1.0]));
    last
}

fn assert_geometry_bound(probe: &Probe) {
    let raised = probe.cancelled_at.unwrap();
    let last = probe.last.unwrap();
    let subsequent = last.rows - raised.rows;
    assert!(
        subsequent < MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS,
        "{subsequent} subsequent geometry rows after row {}, stopped at row {}; bound is one admitted batch",
        raised.rows,
        last.rows,
    );
}

#[test]
fn ascii_single_and_multiple_solids_move_both_finished_fields() {
    let plan = import_plan();
    for solid_count in [1, 2] {
        let mut document = String::new();
        for solid in 0..solid_count {
            writeln!(
                document,
                "solid part{solid}\nfacet normal 0 -0 {}\nouter loop\nvertex -0 {solid} -0\nvertex 1 {solid} 0\nvertex 0 {solid} 1\nendloop\nendfacet\nendsolid part{solid}",
                solid + 2,
            )
            .unwrap();
        }
        let probe = ScopedProbe::install(usize::MAX, CancellationToken::new());
        let report = plan
            .read_bytes(
                AssetPath::new("owned-ascii.stl").unwrap(),
                document.as_bytes(),
                ImportOperationControl::default(),
            )
            .expect("completed ASCII buffers transfer through the actual importer");
        let probe = probe.finish();
        assert_eq!(probe.owned_fields.len(), solid_count);
        assert!(report.diagnostics().is_empty());
        assert!(report.loss_evidence().is_empty());
        let (scene, evidence) = report.into_parts();
        assert!(evidence.matches_scene(&scene));
        drop(evidence);
        drop(document);
        assert_eq!(scene.mesh_count(), solid_count);
        assert_eq!(scene.attribute_count(), 2 * solid_count);
        for (solid, (mesh, pointers)) in scene.meshes().zip(probe.owned_fields).enumerate() {
            assert_eq!(mesh.name(), Some(format!("part{solid}").as_str()));
            let primitive = mesh.primitives().next().unwrap();
            assert_eq!(primitive.topology(), TopologyKind::TriangleList);
            assert!(primitive.indices().is_none());
            let positions = primitive.positions().unwrap();
            assert_eq!(positions.domain(), AttributeDomain::Vertex);
            assert_eq!(positions.len(), 3);
            let AttributeData::DenseF32 { lanes: 3, values } = positions.data() else {
                panic!("ASCII positions retain their completed F32 triples");
            };
            assert_eq!(values.as_ptr() as usize, pointers[0]);
            let y = solid as f32;
            assert_eq!(
                values
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>(),
                [-0.0_f32, y, -0.0, 1.0, y, 0.0, 0.0, y, 1.0].map(f32::to_bits),
            );
            let normals = primitive.normals(AttributeDomain::Face).unwrap();
            assert_eq!(normals.domain(), AttributeDomain::Face);
            assert_eq!(normals.len(), 1);
            let AttributeData::DenseF32 { lanes: 3, values } = normals.data() else {
                panic!("ASCII normals retain their completed F32 triples");
            };
            assert_eq!(values.as_ptr() as usize, pointers[1]);
            assert_eq!(
                values
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>(),
                [0.0_f32, -0.0, (solid + 2) as f32].map(f32::to_bits),
            );
        }
    }
}

#[test]
fn ascii_facet_257_cancellation_retains_prefix_and_scene() {
    let plan = import_plan();
    let source = AssetPath::new("p6-ascii.stl").unwrap();
    let bytes = ascii_fixture();
    let baseline = plan
        .read_bytes(source.clone(), &bytes, ImportOperationControl::default())
        .expect("valid ASCII baseline");
    let retained = retain_scene(baseline, FACET_COUNT, false);
    let token = CancellationToken::new();
    let probe = ScopedProbe::install(257, token.clone());
    let result = plan.read_bytes(
        source.clone(),
        &bytes,
        ImportOperationControl::default().with_cancellation(token.clone()),
    );
    let probe = probe.finish();
    let failure = result
        .expect_err("ASCII facet cancellation")
        .into_operation_failure()
        .expect("operation failure");
    assert_signal_failure(&failure, &source);
    assert_probe(&probe, &token, FACET_COUNT);
    assert_scene(&retained, FACET_COUNT, false);
    let report = plan
        .clone()
        .read_bytes(
            source,
            &bytes,
            ImportOperationControl::default().with_cancellation(CancellationToken::new()),
        )
        .expect("fresh ASCII control reuses the same plan");
    let reused = retain_scene(report, FACET_COUNT, false);
    drop(plan);
    drop(bytes);
    assert_scene(&retained, FACET_COUNT, false);
    assert_scene(&reused, FACET_COUNT, false);
    assert_geometry_bound(&probe);
}

fn assert_binary_source_cancellation(field: &'static str, facets: usize, colored: bool) {
    let plan = import_plan();
    let source = AssetPath::new("binary-source-cancellation.stl").unwrap();
    let bytes = binary_fixture(facets, colored);
    let baseline = plan
        .read_bytes(source.clone(), &bytes, ImportOperationControl::default())
        .expect("valid binary baseline");
    let retained = retain_scene(baseline, facets, colored);
    let token = CancellationToken::new();
    let probe = ScopedSourceProbe::install(field, 1, token.clone());
    let result = plan.read_bytes(
        source.clone(),
        &bytes,
        ImportOperationControl::default().with_cancellation(token.clone()),
    );
    let probe = probe.finish();
    let failure = result
        .expect_err("a real binary source read must arm cancellation")
        .into_operation_failure()
        .expect("operation failure");
    assert_signal_failure(&failure, &source);
    assert!(token.is_cancelled());
    assert!(probe.token.is_none());
    let raised = probe.cancelled_at.unwrap();
    let last = probe.last.unwrap();
    assert_eq!(raised.start, 0);
    assert!(raised.end > 0);
    assert!(last.end >= raised.end);
    assert!(last.end - raised.end < MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS);
    let source_scalars = facets
        * match field {
            "positions" => 9,
            "normals" => 3,
            "colors" => 4,
            _ => panic!("unknown fixture field"),
        };
    assert!(last.end <= source_scalars);
    let expected_scalar = |scalar: usize| match field {
        "positions" => {
            let face = (scalar / 9) as f32;
            [face, 0.0, 0.0, face + 1.0, 0.0, 0.0, face, 1.0, 0.0][scalar % 9]
        }
        "normals" => [0.0, 0.0, 1.0][scalar % 3],
        "colors" => facet_color(scalar / 4)[scalar % 4],
        _ => unreachable!(),
    };
    for prefix in [raised, last] {
        assert_eq!(
            prefix.last_scalar.to_bits(),
            expected_scalar(prefix.end - 1).to_bits()
        );
    }
    assert_scene(&retained, facets, colored);
    let report = plan
        .clone()
        .read_bytes(
            source,
            &bytes,
            ImportOperationControl::default().with_cancellation(CancellationToken::new()),
        )
        .expect("fresh binary control reuses the same plan");
    let reused = retain_scene(report, facets, colored);
    drop(plan);
    drop(bytes);
    assert_scene(&retained, facets, colored);
    assert_scene(&reused, facets, colored);
}

#[test]
fn binary_position_and_normal_source_cancellation_retains_original_scene() {
    for field in ["positions", "normals"] {
        assert_binary_source_cancellation(field, FACET_COUNT, false);
    }
}

#[test]
fn binary_color_source_cancellation_respects_the_actual_read_bound() {
    assert_binary_source_cancellation("colors", COLORED_FACET_COUNT, true);
}

#[test]
fn binary_two_facets_cancel_before_publication_of_the_admitted_batch() {
    assert_binary_source_cancellation("positions", 2, false);
}

#[test]
fn binary_facet_scan_cancellation_stops_before_the_next_physical_batch() {
    let plan = import_plan();
    let source = AssetPath::new("facet-scan-cancellation.stl").unwrap();
    let bytes = binary_fixture(FACET_COUNT, false);
    let token = CancellationToken::new();
    let probe = ScopedFacetScanProbe::install(token.clone());
    let failure = plan
        .read_bytes(
            source.clone(),
            &bytes,
            ImportOperationControl::default().with_cancellation(token.clone()),
        )
        .expect_err("the first completed facet scan must arm cancellation")
        .into_operation_failure()
        .unwrap();
    let scanned = probe.finish();
    assert!(token.is_cancelled());
    assert_eq!(scanned, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS);
    assert_signal_failure(&failure, &source);
}

#[test]
fn binary_color_field_admission_precedes_all_numerical_source_reads() {
    let mut limits = ResourceLimits::default();
    limits.max_total_vertex_attribute_cells = 5 * COLORED_FACET_COUNT - 1;
    let plan = import_plan_with_limits(limits);
    let bytes = binary_fixture(COLORED_FACET_COUNT, true);
    let token = CancellationToken::new();
    let probe = ScopedSourceProbe::install("positions", usize::MAX, token);
    let failure = plan
        .read_bytes(
            AssetPath::new("color-field-admission.stl").unwrap(),
            &bytes,
            ImportOperationControl::default(),
        )
        .expect_err("the complete color field exceeds the cell budget")
        .into_operation_failure()
        .unwrap();
    let probe = probe.finish();
    assert_eq!(probe.observations, 0);
    assert!(probe.last.is_none());
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort) if matches!(
            abort.cause(),
            ScopeAbortCause::Ledger(baozi_import::LedgerCause::LimitExceeded {
                dimension: ImportDimension::AttributeCells,
                value,
                limit,
                ..
            }) if *value == 5 * COLORED_FACET_COUNT as u64
                && *limit == 5 * COLORED_FACET_COUNT as u64 - 1
        )
    ));
}

#[test]
fn binary_geometry_budget_denial_precedes_all_numerical_source_reads() {
    let batch = MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS;
    let mut faces = ResourceLimits::default();
    faces.max_faces = batch;
    let mut vertices = ResourceLimits::default();
    vertices.max_vertices = 3 * batch;
    let mut attributes = ResourceLimits::default();
    attributes.max_total_vertex_attribute_cells = 4 * batch;
    let mut records = ResourceLimits::default();
    records.max_records = batch;

    for (dimension, limit, next_row, limits) in [
        (ImportDimension::Faces, batch, 1, faces),
        (ImportDimension::Vertices, 3 * batch, 3, vertices),
        (ImportDimension::AttributeCells, 4 * batch, 4, attributes),
        (ImportDimension::Records, batch, 1, records),
    ] {
        let plan = import_plan_with_limits(limits);
        let source = AssetPath::new("binary-budget-prefix.stl").unwrap();
        let bytes = binary_fixture(batch + 1, false);
        let token = CancellationToken::new();
        let probe = ScopedSourceProbe::install("positions", usize::MAX, token.clone());
        let failure = plan
            .read_bytes(source, &bytes, ImportOperationControl::default())
            .expect_err("the next facet exceeds its configured dimension")
            .into_operation_failure()
            .unwrap();
        let probe = probe.finish();

        assert!(!token.is_cancelled());
        assert_eq!(probe.observations, 0, "{dimension:?}");
        assert!(probe.last.is_none());
        assert!(probe.cancelled_at.is_none());
        assert!(
            matches!(
                failure.cause(),
                ImportCause::Scope(abort) if matches!(
                    abort.cause(),
                    ScopeAbortCause::Ledger(baozi_import::LedgerCause::LimitExceeded {
                        dimension: actual,
                        limit: actual_limit,
                        value,
                        ..
                    }) if *actual == dimension && *actual_limit == limit as u64
                        && *value == (limit + next_row) as u64
                )
            ),
            "{failure:?}"
        );
    }
}
