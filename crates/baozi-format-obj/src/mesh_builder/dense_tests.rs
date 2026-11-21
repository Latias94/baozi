use super::{BuiltGeometryStreams, dense};
use baozi_core::{
    AttributeData, AttributeDomain, AttributeElement, AttributeRef, AttributeSemanticRef,
    PrimitiveRef,
};
use baozi_import::{
    ImportCause, ImportConfigOverlay, ImportDimension, ImportFailure, ImportOperationControl,
    ImportReport, ImportRequest, ImportRequestLayer, ImportTerminalFailureClass, LedgerCause,
    OptionCompileLimits, ParseContext, ParseResult, RegistryBuildLimits, RegistryBuilder,
    ResourceLimits, ResourceLimitsOverlay, ScopeAbortCause,
};
use baozi_io::AssetPath;
use baozi_operation::{CancellationToken, ControlCause};
use baozi_postprocess::{
    ExistingNormals, NormalOptions, PostProcessBudgets, TrianglePreparationOptions,
    prepare_scene_triangles,
};
use std::{cell::RefCell, fmt::Write, marker::PhantomData, rc::Rc};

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
    let mut limits = ResourceLimits::default();
    if let Some(limit) = max_work {
        limits.max_work_units = limit;
    }
    read_with_limits(bytes, limits, token)
}

#[allow(
    clippy::result_large_err,
    reason = "tests inspect the terminal failure"
)]
fn read_with_limits(
    bytes: &[u8],
    limits: ResourceLimits,
    token: CancellationToken,
) -> Result<ImportReport, ImportFailure> {
    let mut registry = RegistryBuilder::new();
    crate::register(&mut registry).unwrap();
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

const WIDTH_SPLIT_HEADER: &str = "v 1 0 0\nv 0 1 0\nv -0 0 0\nv -0 0 0\nv 0 0 1\n\
    vt -0 0.25\nvt -0 0.25 -0\n";

fn smoothing_vertices(primitive: PrimitiveRef<'_>) -> Option<&[[u32; 2]]> {
    let attribute = primitive.attribute(
        AttributeSemanticRef::SmoothingVertex,
        AttributeDomain::Vertex,
    )?;
    let AttributeData::DenseU32 { lanes: 2, values } = attribute.data() else {
        panic!("expected a two-lane dense U32 source vertex map");
    };
    assert_eq!(attribute.len(), primitive.vertex_count() as usize);
    Some(values.as_chunks::<2>().0)
}

#[test]
fn width_split_maps_preserve_source_ordinals_in_both_position_remaps() {
    let header = WIDTH_SPLIT_HEADER.replacen("v 1 0 0\n", "v 1 0 0 1 0 0\n", 1);
    for (unused_positions, relative_source, dense) in [
        ("", -3, true),
        ("v 7 0 0\nv 8 0 0\nv 9 0 0\nv 10 0 0\nv 11 0 0\n", -8, false),
    ] {
        let document = format!(
            "{header}{unused_positions}o earlier\np 1\no shared\ns 1\n\
             f 3/1 1/1 2/1\nf 4/1 5/1 1/1\nf 1/1 5/1 3/1\ng another\n\
             f 5/2 {relative_source}/2 1/2\nf 4/2 2/2 5/2\nf 1/2 5/2 3/2\n"
        );
        let token = CancellationToken::new();
        let guard = ProbeGuard::install("", None, token.clone());
        let report = read(document.as_bytes(), None, token).unwrap();
        assert_eq!(guard.finish().routes, [false, dense, dense]);
        assert!(report.diagnostics().is_empty());
        assert!(report.loss_evidence().is_empty());
        let mut primitives = report.scene().meshes().flat_map(|mesh| mesh.primitives());
        assert!(smoothing_vertices(primitives.next().unwrap()).is_none());
        for (lanes, uv, indices, source_ids) in [
            (
                2,
                &[-0.0, 0.25][..],
                [0, 1, 2, 3, 4, 1, 1, 4, 0],
                [2, 0, 1, 3, 4],
            ),
            (
                3,
                &[-0.0, 0.25, -0.0],
                [0, 1, 2, 3, 4, 0, 2, 0, 1],
                [4, 2, 0, 3, 1],
            ),
        ] {
            let primitive = primitives.next().unwrap();
            assert_eq!(primitive.indices(), Some(indices.as_slice()));
            assert_eq!(
                primitive
                    .attributes()
                    .map(|attribute| attribute.semantic())
                    .collect::<Vec<_>>(),
                [
                    AttributeSemanticRef::Position,
                    AttributeSemanticRef::Texcoord(0),
                    AttributeSemanticRef::Color(0),
                    AttributeSemanticRef::SmoothingGroup,
                    AttributeSemanticRef::Custom("obj:color_components"),
                    AttributeSemanticRef::SmoothingVertex,
                ],
            );
            assert_eq!(
                smoothing_vertices(primitive).unwrap(),
                source_ids.map(|source| [source, 0]),
            );
            assert_corner_f32(
                primitive.texcoords(0, AttributeDomain::Corner).unwrap(),
                lanes,
                &uv.repeat(9),
            );
        }
        assert!(primitives.next().is_none());
    }
}

#[test]
fn normal_presence_splits_keep_source_ordinals_and_corner_layouts() {
    for (texcoord, lanes, uv) in [(1, 2, &[-0.0, 0.25][..]), (2, 3, &[-0.0, 0.25, -0.0])] {
        let document = format!(
            "{WIDTH_SPLIT_HEADER}v -1 0 0\nvn -0 1 -0\ns 1\n\
             f 3/1 1/1 2/1\n\
             f 5/{texcoord}/1 1/{texcoord}/1 3/{texcoord}/1\n\
             f 5/{texcoord}/1 4/{texcoord}/1 6/{texcoord}/1\n"
        );
        let report = read(document.as_bytes(), None, CancellationToken::new()).unwrap();
        assert!(report.loss_evidence().is_empty());
        let mut primitives = report.scene().meshes().next().unwrap().primitives();
        assert_eq!(primitives.len(), 2);
        let without_normals = primitives.next().unwrap();
        let with_normals = primitives.next().unwrap();
        assert_eq!(without_normals.indices(), Some(&[0, 1, 2][..]));
        assert_eq!(with_normals.indices(), Some(&[0, 1, 2, 0, 3, 4][..]));
        assert_eq!(
            smoothing_vertices(without_normals).unwrap(),
            [[2, 0], [0, 0], [1, 0]],
        );
        assert_eq!(
            smoothing_vertices(with_normals).unwrap(),
            [[4, 0], [0, 0], [2, 0], [3, 0], [5, 0]],
        );
        assert!(without_normals.normals(AttributeDomain::Corner).is_none());
        assert_corner_f32(
            with_normals.normals(AttributeDomain::Corner).unwrap(),
            3,
            &[-0.0, 1.0, -0.0].repeat(6),
        );
        assert_corner_f32(
            without_normals
                .texcoords(0, AttributeDomain::Corner)
                .unwrap(),
            2,
            &[-0.0, 0.25].repeat(3),
        );
        assert_corner_f32(
            with_normals.texcoords(0, AttributeDomain::Corner).unwrap(),
            lanes,
            &uv.repeat(6),
        );
    }
}

#[test]
fn source_smoothing_passes_hard_and_material_partitions() {
    let document = format!(
        "{WIDTH_SPLIT_HEADER}s 1\nf 3/1 1/1 2/1\ns off\nf 3/2 5/2 1/2\n\
         s 1\nf 3/1 2/1 5/1\nusemtl other\nf 3/1 1/1 2/1\nf 3/2 5/2 1/2\n"
    );
    let report = read(document.as_bytes(), None, CancellationToken::new()).unwrap();
    let primitives = report.scene().meshes().next().unwrap().primitives();
    assert_eq!(primitives.len(), 5);
    let material = primitives
        .clone()
        .next_back()
        .unwrap()
        .authored_material()
        .unwrap()
        .id();
    for (index, primitive) in primitives.enumerate() {
        assert_eq!(
            primitive.authored_material().map(|material| material.id()),
            (index >= 3).then_some(material),
        );
        assert_eq!(smoothing_vertices(primitive).is_some(), index != 1);
    }
}

#[test]
fn smoothing_vertex_rows_require_positive_groups_in_multiple_width_partitions() {
    let cases = [
        "f 3/1 1/1 2/1\nf 3/2 5/2 1/2\n",
        "s 0\nf 3/1 1/1 2/1\nf 3/2 5/2 1/2\n",
        "s 1\nf 3/1 1/1 2/1\ns off\nf 3/2 5/2 1/2\n",
        "s 1\nf 3/1 1/1 2/1\nf 3/1 5/1 1/1\n",
        "s 1\no same\nf 3/1 1/1 2/1\no same\nf 3/2 5/2 1/2\n",
        "s 1\nf 3/1 1/1 2/1\ns 2\nf 3/2 1/2 2/2 5/2\n",
        "s 1\nf 3/1 1/1 2/1\ns 3\nf 3/1 1/1 2/1\ns 2\nf 3/2 1/2 2/2\n",
        "s 1\nl 3/1 1/1\nl 3/2 5/2\n",
    ];
    for faces in cases {
        let document = format!("{WIDTH_SPLIT_HEADER}{faces}");
        let report = read(document.as_bytes(), None, CancellationToken::new()).unwrap();
        assert!(
            report
                .scene()
                .meshes()
                .flat_map(|mesh| mesh.primitives())
                .all(|primitive| smoothing_vertices(primitive).is_none()),
            "unexpected source vertex map for {faces:?}",
        );
    }
}

#[test]
fn smoothing_vertex_rows_use_the_existing_attribute_budget() {
    let document = format!("{WIDTH_SPLIT_HEADER}s 1\nf 3/1 1/1 2/1\nf 3/2 5/2 1/2\n");
    let mut limits = ResourceLimits::default();
    limits.max_total_vertex_attribute_cells = 16;
    let report = read_with_limits(
        document.as_bytes(),
        limits.clone(),
        CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(report.scene().attribute_count(), 8);
    limits.max_total_vertex_attribute_cells = 15;
    let failure = read_with_limits(document.as_bytes(), limits, CancellationToken::new())
        .expect_err("the source vertex rows contribute to the aggregate cell budget");
    assert!(matches!(failure.cause(), ImportCause::Scope(abort)
    if matches!(abort.cause(), ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
        dimension: ImportDimension::AttributeCells,
        value: 16,
        limit: 15,
        ..
    }))));
}

#[test]
fn disconnected_obj_partitions_do_not_split_a_shared_edge() {
    let header = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nv 10 0 0\nv 11 0 0\nv 10 1 0\n\
                  vt 0 0\nvn 0 0 1\ns 1\n";
    let faces = ["f 1//1 2//1 3//1\n", "f 1 4 2\n", "f 5/1 6/1 7/1\n"];
    let options = TrianglePreparationOptions {
        normals: Some(NormalOptions {
            existing: ExistingNormals::Replace,
            ..Default::default()
        }),
        ..Default::default()
    };
    for (order, line) in [
        ([0, 1, 2], ""),
        ([2, 0, 1], ""),
        ([0, 2, 1], ""),
        ([0, 2, 1], "l 5 6\n"),
    ] {
        let document = format!(
            "{header}{}{line}{}{}",
            faces[order[0]], faces[order[1]], faces[order[2]]
        );
        let report = read(document.as_bytes(), None, CancellationToken::new()).unwrap();
        assert!(report.diagnostics().is_empty());
        assert!(report.loss_evidence().is_empty());
        let (mut scene, _) = report.into_parts();
        prepare_scene_triangles(&mut scene, options, Default::default()).unwrap();
        let mesh = scene.meshes().next().unwrap();
        assert_eq!(mesh.primitive_count(), 3 + usize::from(!line.is_empty()));
        let primitives = mesh
            .primitives()
            .filter(|primitive| primitive.topology() == baozi_core::TopologyKind::TriangleList);
        for (source, primitive) in order.into_iter().zip(primitives) {
            if source == 2 {
                assert!(smoothing_vertices(primitive).is_none());
                assert_eq!(
                    primitive
                        .texcoords(0, AttributeDomain::Corner)
                        .unwrap()
                        .lanes(),
                    2
                );
                continue;
            }
            let normals = primitive.normals(AttributeDomain::Corner).unwrap();
            for corner in if source == 0 { [0, 1] } else { [0, 2] } {
                let AttributeElement::F32(normal) = normals.element(corner).unwrap() else {
                    panic!("expected generated F32 normals");
                };
                let diagonal = std::f32::consts::FRAC_1_SQRT_2;
                assert_eq!(normal, [0.0, diagonal, diagonal], "face order {order:?}");
            }
        }
    }
}

#[test]
fn shared_smoothing_considers_each_group_at_a_source_vertex() {
    let header = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nvt 0 0\ns 1\nf 1 2 3\ns 2\nf 1 3 4\n";
    for (group, shares) in [(2, true), (3, false)] {
        let document = format!("{header}s {group}\nf 1/1 4/1 2/1\n");
        let report = read(document.as_bytes(), None, CancellationToken::new()).unwrap();
        let primitives = report.scene().meshes().next().unwrap().primitives();
        assert_eq!(primitives.len(), 2);
        for primitive in primitives {
            assert_eq!(smoothing_vertices(primitive).is_some(), shares);
        }
    }
}

#[test]
fn shared_boundary_grid_fits_import_work_budget() {
    const SIDE: usize = 128;
    const WIDTH: usize = SIDE + 1;
    const HALF: usize = SIDE / 2;
    let mut document = String::from("vt 0 0\nvn 0 0 1\ns 1\n");
    for row in 0..WIDTH {
        for column in 0..WIDTH {
            writeln!(document, "v {column} {row} 0").unwrap();
        }
    }
    for (columns, channel) in [(0..HALF, "//1"), (HALF..SIDE, "/1/1")] {
        for row in 0..SIDE {
            for column in columns.clone() {
                let first = 1 + row * WIDTH + column;
                let right = first + 1;
                let above = first + WIDTH;
                let diagonal = above + 1;
                writeln!(
                    document,
                    "f {first}{channel} {right}{channel} {diagonal}{channel}\nf {first}{channel} {diagonal}{channel} {above}{channel}"
                )
                .unwrap();
            }
        }
    }

    let report = read(
        document.as_bytes(),
        Some(8_000_000),
        CancellationToken::new(),
    )
    .unwrap();
    let primitives = report.scene().meshes().next().unwrap().primitives();
    assert_eq!(primitives.len(), 2);
    for (partition, primitive) in primitives.enumerate() {
        let sources = smoothing_vertices(primitive).unwrap();
        let indices = primitive.indices().unwrap();
        assert_eq!(sources.len(), WIDTH * (HALF + 1));
        assert_eq!(indices.len(), SIDE * HALF * 6);
        assert_eq!(&indices[..6], &[0, 1, 2, 0, 2, 3]);
        for (cell, corners) in indices.as_chunks::<6>().0.iter().enumerate() {
            let first = (cell / HALF * WIDTH + partition * HALF + cell % HALF) as u32;
            let above = first + WIDTH as u32;
            let source_indices = corners.map(|index| sources[index as usize]);
            assert_eq!(
                source_indices,
                [first, first + 1, above + 1, first, above + 1, above].map(|source| [source, 0])
            );
        }
        let normals = primitive.normals(AttributeDomain::Corner).unwrap();
        assert_eq!(normals.len(), indices.len());
        let uv = primitive.texcoords(0, AttributeDomain::Corner);
        assert_eq!(
            uv.map(|attribute| attribute.len()),
            (partition == 1).then_some(indices.len())
        );
    }
}

#[test]
fn disjoint_positive_grids_fit_independent_attribute_and_preparation_budgets() {
    const SIDE: usize = 32;
    const WIDTH: usize = SIDE + 1;
    const GRID_VERTICES: usize = WIDTH * WIDTH;
    let options = TrianglePreparationOptions {
        normals: Some(NormalOptions {
            existing: ExistingNormals::Replace,
            ..Default::default()
        }),
        budgets: PostProcessBudgets {
            max_work_actions: 4096,
            ..Default::default()
        },
        ..Default::default()
    };
    let [contiguous, interleaved] = [false, true].map(|interleaved| {
        let mut document = String::from("vn 0 0 1\ns 1\n");
        for index in 0..2 * GRID_VERTICES {
            let (grid, vertex) = if interleaved {
                (index % 2, index / 2)
            } else {
                (index / GRID_VERTICES, index % GRID_VERTICES)
            };
            let row = vertex / WIDTH;
            let column = vertex % WIDTH;
            writeln!(document, "v {} {row} 0", column + grid * 100).unwrap();
        }
        let (stride, grid_offset) = if interleaved {
            (2, 1)
        } else {
            (1, GRID_VERTICES)
        };
        for grid in 0..2 {
            let normal = if grid == 0 { "" } else { "//1" };
            for row in 0..SIDE {
                for column in 0..SIDE {
                    let first = 1 + grid * grid_offset + (row * WIDTH + column) * stride;
                    let right = first + stride;
                    let above = first + WIDTH * stride;
                    let diagonal = above + stride;
                    writeln!(
                        document,
                        "f {first}{normal} {right}{normal} {diagonal}{normal}\nf {first}{normal} {diagonal}{normal} {above}{normal}"
                    )
                    .unwrap();
                }
            }
        }
        let mut limits = ResourceLimits::default();
        limits.max_vertex_attribute_streams_per_mesh = 3;
        let report = read_with_limits(document.as_bytes(), limits, CancellationToken::new())
            .unwrap_or_else(|error| panic!("grid import with interleaved={interleaved}: {error:?}"));
        assert_eq!(report.scene().attribute_count(), 5);
        let (mut scene, _) = report.into_parts();
        let prepared = prepare_scene_triangles(&mut scene, options, Default::default())
            .unwrap_or_else(|error| {
                panic!("grid preparation with interleaved={interleaved}: {error:?}")
            });
        assert!(prepared.resources().peak_staging_bytes() < 256 * 1024);
        let primitives = scene.meshes().next().unwrap().primitives();
        assert_eq!(primitives.len(), 2);
        let mut normal_bits = Vec::new();
        for primitive in primitives {
            assert!(smoothing_vertices(primitive).is_none());
            let normals = primitive.normals(AttributeDomain::Vertex).unwrap();
            assert_eq!(normals.len(), GRID_VERTICES);
            let AttributeData::DenseF32 { lanes: 3, values } = normals.data() else {
                panic!("expected generated Vertex normals");
            };
            for normal in values.as_chunks::<3>().0 {
                assert_eq!(*normal, [0.0, 0.0, 1.0]);
                normal_bits.push(normal.map(f32::to_bits));
            }
        }
        normal_bits
    });
    assert_eq!(contiguous, interleaved);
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
