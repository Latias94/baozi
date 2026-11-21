#![cfg(all(feature = "format-ply", feature = "postprocess"))]

use baozi::postprocess::{
    GeometryFieldEffects, LengthRounding, PostProcessCause, PostProcessControl,
    PostProcessOperation, PostProcessOutcome, PostProcessRunDisposition, PostProcessRunError,
    PrimitiveCorner, PrimitiveFace, SpaceConversionOptions, convert_scene_space, list_vertices,
    prepare_scene_triangles, triangulate_primitive,
};
use baozi::{
    AttributeData, AttributeDomain, AttributeElement, AttributeSemanticRef, Axis, FrontFaceWinding,
    Handedness, ImportReport, Importer, MaterialAssignment, PrimitiveRef, TargetSpace,
    TopologyKind,
};

const PLY_PREFIX: &str = "\
ply
format ascii 1.0
comment joined Face and Corner domains
element vertex 5
property double x
property double y
property double z
property float nx
property float ny
property float nz
property float s
property float t
property double red
property double green
property double blue
property double alpha
property double Temperature
property uint vertex.ID
element face 2
property list uchar uint vertex_indices
property double nx
property double ny
property double nz
property double red
property double green
property double blue
property double alpha
property double Temperature
property double temperature
property float sample.ID
property int material_id
property uint flags
property list uchar double texcoord
end_header
-0 0 -0 -0 0 1 -0 0.25 -0 0.1 0.10000000000000002 1 16777217 4294967295
1 0 0 -0 0 1 1 0.25 -0 0.1 0.10000000000000002 1 -0 7
1 1 -0 -0 0 1 1 1 -0 0.1 0.10000000000000002 1 1e100 0
0 1 0 -0 0 1 0 1 -0 0.1 0.10000000000000002 1 1e-100 16777217
-1 1 -0 -0 0 1 0.5 1 -0 0.1 0.10000000000000002 1 -1e100 42
4 0 1 2 3 -0 0 2.0000000000000004 -0 0.1 0.10000000000000002 1 -0 16777217 -0 7 4294967295 8 -0 0 1 0 1 1 0 1
";
const TRIANGLE: &str =
    "3 0 3 4 0.25 -0 4 0.5 -0 1 -0 16777217 -1e100 0.25 9 16777217 6 9 8 7 6 5 4\n";
const CROSSED_QUAD: &str =
    "4 0 2 1 3 0.25 -0 4 0.5 -0 1 -0 16777217 -1e100 0.25 9 16777217 8 9 8 7 6 5 4 3 2\n";
const COLORS: [[f64; 4]; 2] = [
    [-0.0, 0.1, f64::from_bits(0.1_f64.to_bits() + 1), 1.0],
    [0.5, -0.0, 1.0, -0.0],
];
const NORMALS: [[f64; 3]; 2] = [
    [-0.0, 0.0, f64::from_bits(2.0_f64.to_bits() + 1)],
    [0.25, -0.0, 4.0],
];
const VERTEX_UVS: [[f32; 2]; 5] = [
    [-0.0, 0.25],
    [1.0, 0.25],
    [1.0, 1.0],
    [0.0, 1.0],
    [0.5, 1.0],
];
const SOURCE_INDICES: [u32; 7] = [0, 1, 2, 3, 0, 3, 4];
const CORNER_UVS: [[f64; 2]; 8] = [
    [-0.0, 0.0],
    [1.0, 0.0],
    [1.0, 1.0],
    [0.0, 1.0],
    [9.0, 8.0],
    [7.0, 6.0],
    [5.0, 4.0],
    [3.0, 2.0],
];

#[test]
fn nearly_collinear_convex_ply_ring_keeps_linear_preparation_after_rotation() {
    use std::fmt::Write as _;

    const REGULAR_CORNERS: usize = 4608;
    let mut positions: Vec<_> = (0..REGULAR_CORNERS)
        .map(|index| {
            let (sin, cos) =
                (std::f64::consts::TAU * index as f64 / REGULAR_CORNERS as f64).sin_cos();
            [cos, sin]
        })
        .collect();
    let edge = (positions[1][0] - positions[0][0]).hypot(positions[1][1] - positions[0][1]);
    let radial = [
        positions[0][0] + positions[1][0],
        positions[0][1] + positions[1][1],
    ];
    positions.insert(
        1,
        radial.map(|value| value * (0.5 + 7.7e-13 / (edge * radial[0].hypot(radial[1])))),
    );
    let corners = positions.len();
    let mut ply = format!(
        "ply\nformat ascii 1.0\nelement vertex {corners}\nproperty double x\n\
         property double y\nproperty double z\nelement face 1\n\
         property list uint uint vertex_indices\nend_header\n"
    );
    for [x, y] in &positions {
        writeln!(ply, "{x:.17e} {y:.17e} 0").unwrap();
    }
    let prefix = ply.len();
    let importer = Importer::new().unwrap();
    let mut work = [0; 2];
    for (round, start) in [0, 1 + REGULAR_CORNERS / 8].into_iter().enumerate() {
        ply.truncate(prefix);
        write!(ply, "{corners}").unwrap();
        for ordinal in 0..corners {
            write!(ply, " {}", (ordinal + start) % corners).unwrap();
        }
        ply.push('\n');
        let (mut scene, _) = importer
            .read_bytes("convex-ring.ply", ply.as_bytes())
            .unwrap()
            .into_parts();
        let report =
            prepare_scene_triangles(&mut scene, Default::default(), Default::default()).unwrap();
        let consumed = report.resources().consumed_work_actions();
        assert!(consumed < 100_000, "{start}: {consumed} actions");
        work[round] = consumed;
        let PostProcessOutcome::Geometry(geometry) = report.outcome() else {
            panic!("polygon preparation must publish a changed Scene");
        };
        let remap = geometry.remaps().next().unwrap();
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        let indices = primitive.indices().unwrap();
        assert_eq!(primitive.face_count() as usize, corners - 2);
        assert_eq!(indices.len(), 3 * (corners - 2));
        let mut covered = vec![false; corners];
        for (&vertex, &ordinal) in indices.iter().zip(remap.source_corner_origins()) {
            assert_eq!(vertex as usize, (ordinal as usize + start) % corners);
            covered[ordinal as usize] = true;
        }
        assert!(covered.into_iter().all(|used| used));
        for triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|vertex| positions[vertex as usize]);
            assert!((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) > 0.0);
        }
    }
    assert_eq!(work[0], work[1]);
}

#[cfg(feature = "format-obj")]
#[test]
fn nearly_collinear_convex_obj_ring_keeps_linear_preparation_after_rigid_rotation() {
    use baozi::postprocess::{PostProcessBudgets, TrianglePreparationOptions};
    use std::fmt::Write as _;

    const REGULAR_CORNERS: usize = 4608;
    let mut positions: Vec<_> = (0..REGULAR_CORNERS)
        .map(|index| {
            let (sin, cos) =
                (std::f64::consts::TAU * index as f64 / REGULAR_CORNERS as f64).sin_cos();
            [0.4 * (cos - 1.0), sin]
        })
        .collect();
    // The first endpoint is the origin. Displace the first midpoint before F32 rounding.
    let [dx, dy] = positions[1];
    let shift = 4.8e-13 / (dx * dx + dy * dy);
    positions.insert(1, [0.5 * dx + shift * dy, 0.5 * dy - shift * dx]);
    let corners = positions.len();
    let options = TrianglePreparationOptions {
        budgets: PostProcessBudgets {
            max_work_actions: 100_000,
            ..Default::default()
        },
        ..Default::default()
    };
    let importer = Importer::new().unwrap();
    let mut baseline_work = None;
    for rotated in [false, true] {
        let mut obj = String::new();
        for &point in &positions {
            let [x, y] = point.map(|value| value as f32);
            let [x, y] = if rotated { [y, -x] } else { [x, y] };
            writeln!(obj, "v {x:.17e} {y:.17e} 0").unwrap();
        }
        let prefix = obj.len();
        // Starting at one makes the inserted turn an emitted triangle.
        for start in [0, 1, 1 + REGULAR_CORNERS / 8] {
            obj.truncate(prefix);
            obj.push('f');
            for ordinal in 0..corners {
                write!(obj, " {}", 1 + (ordinal + start) % corners).unwrap();
            }
            obj.push('\n');
            let (mut scene, _) = importer
                .read_bytes("convex-ellipse.obj", obj.as_bytes())
                .unwrap()
                .into_parts();
            let source = scene.meshes().next().unwrap().primitives().next().unwrap();
            assert_eq!(source.topology(), TopologyKind::Polygons);
            let source_indices = source.indices().unwrap().to_vec();
            let report = prepare_scene_triangles(&mut scene, options, Default::default())
                .unwrap_or_else(|error| panic!("rotated={rotated}, start={start}: {error:?}"));
            let consumed = report.resources().consumed_work_actions();
            assert_eq!(consumed, *baseline_work.get_or_insert(consumed));
            let PostProcessOutcome::Geometry(geometry) = report.outcome() else {
                panic!("polygon preparation must publish a changed Scene");
            };
            let remap = geometry.remaps().next().unwrap();
            let primitive = scene.primitive(remap.output_target()).unwrap();
            let indices = primitive.indices().unwrap();
            let origins = remap.source_corner_origins();
            assert_eq!(primitive.topology(), TopologyKind::TriangleList);
            assert_eq!(primitive.face_count() as usize, corners - 2);
            assert_eq!(indices.len(), 3 * (corners - 2));
            assert_eq!(origins.len(), indices.len());
            let mut covered = vec![false; corners];
            for (&vertex, &ordinal) in indices.iter().zip(origins) {
                assert_eq!(vertex, source_indices[ordinal as usize]);
                covered[ordinal as usize] = true;
            }
            assert!(covered.into_iter().all(|used| used));

            let AttributeData::DenseF32 { lanes: 3, values } =
                primitive.positions().unwrap().data()
            else {
                panic!("OBJ positions must remain F32");
            };
            let positions = values.as_chunks::<3>().0;
            let mut doubled_area = 0.0;
            for triangle in indices.as_chunks::<3>().0 {
                let [[ax, ay, _], [bx, by, _], [cx, cy, _]] =
                    triangle.map(|vertex| positions[vertex as usize].map(f64::from));
                let turn = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
                assert!(turn > 0.0, "rotated={rotated}, start={start}");
                doubled_area += turn;
            }
            assert!((0.5 * doubled_area - 1.256_636_672_199_650_5).abs() < 1.0e-10);
        }
    }
}

fn import_ply(second_face: &str) -> ImportReport {
    let bytes = format!("{PLY_PREFIX}{second_face}");
    let report = Importer::new()
        .unwrap()
        .read_bytes("face-corner.ply", bytes)
        .expect("the real PLY must import without semantic loss permission");
    assert!(report.diagnostics().is_empty());
    assert!(report.loss_evidence().is_empty());
    assert_eq!(report.scene().materials().len(), 0);
    report
}

fn assert_f64(
    primitive: PrimitiveRef<'_>,
    semantic: AttributeSemanticRef<'_>,
    domain: AttributeDomain,
    lanes: u8,
    expected: &[f64],
) {
    let attribute = primitive.attribute(semantic, domain).unwrap();
    assert_eq!(attribute.semantic(), semantic);
    assert_eq!(attribute.domain(), domain);
    let AttributeData::DenseF64 {
        lanes: actual_lanes,
        values,
    } = attribute.data()
    else {
        panic!("{semantic:?} in {domain:?} must retain dense F64");
    };
    assert_eq!(actual_lanes, lanes);
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        expected
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()
    );
}

fn assert_f32(
    primitive: PrimitiveRef<'_>,
    semantic: AttributeSemanticRef<'_>,
    domain: AttributeDomain,
    lanes: u8,
    expected: &[f32],
) {
    let attribute = primitive.attribute(semantic, domain).unwrap();
    assert_eq!(attribute.semantic(), semantic);
    assert_eq!(attribute.domain(), domain);
    let AttributeData::DenseF32 {
        lanes: actual_lanes,
        values,
    } = attribute.data()
    else {
        panic!("{semantic:?} in {domain:?} must retain dense F32");
    };
    assert_eq!(actual_lanes, lanes);
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        expected
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()
    );
}

fn assert_vertex_fields(primitive: PrimitiveRef<'_>) {
    assert_eq!(primitive.vertex_count(), 5);
    assert_f64(
        primitive,
        AttributeSemanticRef::Position,
        AttributeDomain::Vertex,
        3,
        &[
            -0.0, 0.0, -0.0, 1.0, 0.0, 0.0, 1.0, 1.0, -0.0, 0.0, 1.0, 0.0, -1.0, 1.0, -0.0,
        ],
    );
    assert_f32(
        primitive,
        AttributeSemanticRef::Normal,
        AttributeDomain::Vertex,
        3,
        [[-0.0, 0.0, 1.0]; 5].as_flattened(),
    );
    assert_f32(
        primitive,
        AttributeSemanticRef::Texcoord(0),
        AttributeDomain::Vertex,
        2,
        VERTEX_UVS.as_flattened(),
    );
    assert_f64(
        primitive,
        AttributeSemanticRef::Color(0),
        AttributeDomain::Vertex,
        4,
        [COLORS[0]; 5].as_flattened(),
    );
    assert_f64(
        primitive,
        AttributeSemanticRef::Custom("ply:Temperature"),
        AttributeDomain::Vertex,
        1,
        &[16_777_217.0, -0.0, 1e100, 1e-100, -1e100],
    );
    assert_eq!(
        primitive
            .attribute(
                AttributeSemanticRef::Custom("ply:vertex.ID"),
                AttributeDomain::Vertex,
            )
            .unwrap()
            .data(),
        AttributeData::DenseU32 {
            lanes: 1,
            values: &[u32::MAX, 7, 0, 16_777_217, 42],
        }
    );
}

fn assert_face_fields(primitive: PrimitiveRef<'_>, origins: &[usize]) {
    assert_eq!(primitive.face_count(), origins.len() as u32);
    assert!(matches!(
        primitive.material_assignment(),
        MaterialAssignment::Unspecified
    ));
    for (semantic, lanes, values) in [
        (AttributeSemanticRef::Normal, 3, NORMALS.as_flattened()),
        (AttributeSemanticRef::Color(0), 4, COLORS.as_flattened()),
        (
            AttributeSemanticRef::Custom("ply:Temperature"),
            1,
            &[-0.0, 16_777_217.0][..],
        ),
        (
            AttributeSemanticRef::Custom("ply:temperature"),
            1,
            &[16_777_217.0, -1e100][..],
        ),
    ] {
        let width = usize::from(lanes);
        let expected = origins
            .iter()
            .flat_map(|&origin| &values[origin * width..(origin + 1) * width])
            .copied()
            .collect::<Vec<_>>();
        assert_f64(primitive, semantic, AttributeDomain::Face, lanes, &expected);
    }
    assert_f32(
        primitive,
        AttributeSemanticRef::Custom("ply:sample.ID"),
        AttributeDomain::Face,
        1,
        &origins
            .iter()
            .map(|&origin| [-0.0, 0.25][origin])
            .collect::<Vec<_>>(),
    );
    for (name, expected) in [
        (
            "ply:material_id",
            AttributeData::DenseI32 {
                lanes: 1,
                values: &origins
                    .iter()
                    .map(|&origin| [7, 9][origin])
                    .collect::<Vec<_>>(),
            },
        ),
        (
            "ply:flags",
            AttributeData::DenseU32 {
                lanes: 1,
                values: &origins
                    .iter()
                    .map(|&origin| [u32::MAX, 16_777_217][origin])
                    .collect::<Vec<_>>(),
            },
        ),
    ] {
        assert_eq!(
            primitive
                .attribute(AttributeSemanticRef::Custom(name), AttributeDomain::Face)
                .unwrap()
                .data(),
            expected
        );
    }
}

#[test]
fn ply_triangulation_duplicates_face_fields_and_maps_corner_seams_without_changing_vertices() {
    let (mut scene, import_evidence) = import_ply(TRIANGLE).into_parts();
    let source = scene.meshes().next().unwrap().primitives().next().unwrap();
    let target = source.id();
    assert_eq!(source.topology(), TopologyKind::Polygons);
    assert_eq!(source.polygon_face_sizes(), Some(&[4, 3][..]));
    assert_vertex_fields(source);
    assert_face_fields(source, &[0, 1]);
    assert_f64(
        source,
        AttributeSemanticRef::Texcoord(0),
        AttributeDomain::Corner,
        2,
        CORNER_UVS[..7].as_flattened(),
    );

    let report = triangulate_primitive(&mut scene, target, PostProcessControl::default())
        .expect("the quad and adjacent triangle must triangulate together");
    assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
    assert!(report.matches_scene(&scene));
    assert!(!import_evidence.matches_scene(&scene));
    let PostProcessOutcome::Geometry(geometry) = report.outcome() else {
        panic!("changed triangulation must report geometry");
    };
    assert_eq!(geometry.selected_target_count(), 1);
    assert_eq!(geometry.field_effects(), GeometryFieldEffects::default());
    assert_eq!(geometry.remaps().len(), 1);
    let remap = geometry.remaps().next().unwrap();
    assert_eq!(remap.input_target(), target);
    assert_eq!(remap.source_face_triangle_offsets(), &[0, 2, 3]);
    let primitive = geometry.resolve_primitive(&scene, target).unwrap();
    assert_eq!(primitive.id(), remap.output_target());
    assert_eq!(primitive.topology(), TopologyKind::TriangleList);
    assert_eq!(primitive.corner_count(), 9);
    assert_vertex_fields(primitive);
    assert_face_fields(primitive, &[0, 0, 1]);

    let origins = remap.source_corner_origins();
    assert_eq!(origins.len(), 9);
    assert!(origins[..6].iter().all(|&origin| origin < 4));
    let triangle_origins: [u32; 3] = origins[6..].try_into().unwrap();
    assert!([[4, 5, 6], [5, 6, 4], [6, 4, 5]].contains(&triangle_origins));
    assert_eq!(
        primitive.indices().unwrap(),
        origins
            .iter()
            .map(|&origin| SOURCE_INDICES[origin as usize])
            .collect::<Vec<_>>()
    );
    assert_f64(
        primitive,
        AttributeSemanticRef::Texcoord(0),
        AttributeDomain::Corner,
        2,
        &origins
            .iter()
            .flat_map(|&origin| CORNER_UVS[origin as usize])
            .collect::<Vec<_>>(),
    );
    for (face, source_face) in [0, 0, 1].into_iter().enumerate() {
        assert_eq!(
            remap
                .face_origin(PrimitiveFace {
                    primitive: primitive.id(),
                    index: face as u32
                })
                .unwrap(),
            PrimitiveFace {
                primitive: target,
                index: source_face
            }
        );
    }
    let draw = list_vertices(primitive).unwrap();
    assert_eq!(draw.len(), 9);
    for (corner, &origin) in origins.iter().enumerate() {
        assert_eq!(
            remap
                .corner_origin(PrimitiveCorner {
                    primitive: primitive.id(),
                    index: corner as u32
                })
                .unwrap(),
            PrimitiveCorner {
                primitive: target,
                index: origin
            }
        );
        let face = usize::from(corner >= 6);
        for (semantic, domain, expected) in [
            (
                AttributeSemanticRef::Normal,
                AttributeDomain::Face,
                &NORMALS[face][..],
            ),
            (
                AttributeSemanticRef::Color(0),
                AttributeDomain::Face,
                &COLORS[face][..],
            ),
            (
                AttributeSemanticRef::Color(0),
                AttributeDomain::Vertex,
                &COLORS[0][..],
            ),
            (
                AttributeSemanticRef::Texcoord(0),
                AttributeDomain::Corner,
                &CORNER_UVS[origin as usize][..],
            ),
        ] {
            let Some(AttributeElement::F64(values)) =
                draw.attribute(semantic, domain).unwrap().element(corner)
            else {
                panic!("draw samples must preserve the source F64 domain");
            };
            assert_eq!(
                values
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>(),
                expected
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>()
            );
        }
        let Some(AttributeElement::F32(values)) = draw
            .attribute(AttributeSemanticRef::Texcoord(0), AttributeDomain::Vertex)
            .unwrap()
            .element(corner)
        else {
            panic!("Vertex UV sampling must keep F32 independently of the Corner F64 seam");
        };
        assert_eq!(
            values
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
            VERTEX_UVS[SOURCE_INDICES[origin as usize] as usize].map(f32::to_bits)
        );
    }
}

#[test]
fn ply_rejection_on_the_second_polygon_recovers_the_original_scene_and_all_domains() {
    let (mut scene, import_evidence) = import_ply(CROSSED_QUAD).into_parts();
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let generation = scene.generation();
    let error = triangulate_primitive(&mut scene, target, PostProcessControl::default())
        .expect_err("a crossed second ring must reject the entire edit");
    assert_eq!(scene.generation(), generation);
    assert!(import_evidence.matches_scene(&scene));
    let primitive = scene
        .primitive(target)
        .expect("the original primitive ID must remain valid");
    assert_eq!(primitive.topology(), TopologyKind::Polygons);
    assert_eq!(primitive.polygon_face_sizes(), Some(&[4, 4][..]));
    assert_eq!(primitive.indices(), Some(&[0, 1, 2, 3, 0, 2, 1, 3][..]));
    assert_vertex_fields(primitive);
    assert_face_fields(primitive, &[0, 1]);
    assert_f64(
        primitive,
        AttributeSemanticRef::Texcoord(0),
        AttributeDomain::Corner,
        2,
        CORNER_UVS.as_flattened(),
    );
    assert_eq!(
        error.operation(),
        PostProcessOperation::Triangulate { target }
    );
    let PostProcessRunError::Rejected {
        cause: PostProcessCause::Polygon { face: 1, .. },
        resources,
        ..
    } = error
    else {
        panic!("the rejection must retain the cause from the second polygon: {error:?}");
    };
    assert!(resources.consumed_work_actions() > 0);
}

#[test]
fn ply_numeric_space_conversion_preserves_case_sensitive_custom_domains_types_and_bits() {
    let (mut scene, import_evidence) = import_ply(TRIANGLE).into_parts();
    let source = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_vertex_fields(source);
    assert_face_fields(source, &[0, 1]);
    let input_generation = scene.generation();
    let options = SpaceConversionOptions {
        target: TargetSpace::try_new(
            Handedness::Left,
            Axis::PositiveY,
            Axis::NegativeZ,
            0.01,
            FrontFaceWinding::Clockwise,
        )
        .unwrap(),
        source_assumptions: Some(TargetSpace::STANDARD),
        length_rounding: LengthRounding::Allow,
    };
    let report = convert_scene_space(&mut scene, options, PostProcessControl::default())
        .expect("numeric PLY conversion must preserve nonspatial custom fields");
    assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
    assert_ne!(scene.generation(), input_generation);
    assert!(report.matches_scene(&scene));
    assert!(!import_evidence.matches_scene(&scene));
    let PostProcessOutcome::SpaceConversion(space) = report.outcome() else {
        panic!("numeric conversion must report space effects");
    };
    assert_eq!(space.input_generation(), input_generation);
    assert_eq!(space.output_generation(), scene.generation());
    assert_eq!(space.source(), TargetSpace::STANDARD);
    assert_eq!(space.target(), options.target);
    assert!(!space.reverses_triangle_winding());
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.topology(), TopologyKind::Polygons);
    assert_eq!(primitive.polygon_face_sizes(), Some(&[4, 3][..]));
    assert_eq!(primitive.indices(), Some(SOURCE_INDICES.as_slice()));
    assert_f64(
        primitive,
        AttributeSemanticRef::Position,
        AttributeDomain::Vertex,
        3,
        &[
            0.0, 0.0, -0.0, -100.0, 0.0, 0.0, -100.0, 100.0, -0.0, -0.0, 100.0, 0.0, 100.0, 100.0,
            -0.0,
        ],
    );
    for (name, domain, expected) in [
        (
            "ply:Temperature",
            AttributeDomain::Vertex,
            &[16_777_217.0, -0.0, 1e100, 1e-100, -1e100][..],
        ),
        (
            "ply:Temperature",
            AttributeDomain::Face,
            &[-0.0, 16_777_217.0][..],
        ),
        (
            "ply:temperature",
            AttributeDomain::Face,
            &[16_777_217.0, -1e100][..],
        ),
    ] {
        assert_f64(
            primitive,
            AttributeSemanticRef::Custom(name),
            domain,
            1,
            expected,
        );
    }
    assert_f32(
        primitive,
        AttributeSemanticRef::Custom("ply:sample.ID"),
        AttributeDomain::Face,
        1,
        &[-0.0, 0.25],
    );
    for (name, domain, expected) in [
        (
            "ply:vertex.ID",
            AttributeDomain::Vertex,
            AttributeData::DenseU32 {
                lanes: 1,
                values: &[u32::MAX, 7, 0, 16_777_217, 42],
            },
        ),
        (
            "ply:material_id",
            AttributeDomain::Face,
            AttributeData::DenseI32 {
                lanes: 1,
                values: &[7, 9],
            },
        ),
        (
            "ply:flags",
            AttributeDomain::Face,
            AttributeData::DenseU32 {
                lanes: 1,
                values: &[u32::MAX, 16_777_217],
            },
        ),
    ] {
        let semantic = AttributeSemanticRef::Custom(name);
        let attribute = primitive.attribute(semantic, domain).unwrap();
        assert_eq!(attribute.semantic(), semantic);
        assert_eq!(attribute.domain(), domain);
        assert_eq!(attribute.data(), expected);
    }
}

#[cfg(feature = "format-gltf")]
#[test]
fn gltf_numeric_space_conversion_preserves_case_sensitive_custom_vectors_and_integers() {
    use baozi::{AssetPath, MemoryAssetIo};
    use std::sync::Arc;

    let positions = [1.0_f32, 2.0, 3.0, -4.0, 5.0, -6.0, 7.0, -8.0, 9.0];
    let temperature = [
        -0.0_f32,
        f32::from_bits(0x3f80_0001),
        3.0,
        4.0,
        -5.0,
        6.0,
        7.0,
        8.0,
        -9.0,
    ];
    let lowercase_temperature = [
        0.0_f32,
        f32::from_bits(0x3f80_0002),
        -3.0,
        -4.0,
        5.0,
        -6.0,
        -7.0,
        -8.0,
        9.0,
    ];
    let mut binary = positions
        .into_iter()
        .chain(temperature)
        .chain(lowercase_temperature)
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    binary.extend(
        [0_u16, u16::MAX, 32_769, 42, 1, 60_000]
            .into_iter()
            .flat_map(u16::to_le_bytes),
    );
    let document = br#"{
        "asset": {"version": "2.0"},
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {
            "POSITION": 0, "_TEMPERATURE": 1, "_temperature": 2, "_ID": 3
        }}]}],
        "buffers": [{"uri": "custom-space.bin", "byteLength": 120}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 36},
            {"buffer": 0, "byteOffset": 72, "byteLength": 36},
            {"buffer": 0, "byteOffset": 108, "byteLength": 12, "byteStride": 4}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
             "min": [-4, -8, -6], "max": [7, 5, 9]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 3, "componentType": 5123, "count": 3, "type": "VEC2"}
        ]
    }"#;
    let io = MemoryAssetIo::new();
    io.try_insert(
        AssetPath::new("custom-space.gltf").unwrap(),
        Arc::from(document.as_slice()),
    )
    .unwrap();
    io.try_insert(
        AssetPath::new("custom-space.bin").unwrap(),
        Arc::from(binary),
    )
    .unwrap();
    let imported = Importer::new()
        .unwrap()
        .read_asset(&io, AssetPath::new("custom-space.gltf").unwrap())
        .expect("the real glTF must import custom vectors and unnormalized U16 values");
    assert!(imported.diagnostics().is_empty());
    assert!(imported.loss_evidence().is_empty());
    drop(io);
    let (mut scene, import_evidence) = imported.into_parts();
    let source = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_f32(
        source,
        AttributeSemanticRef::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
    );
    let input_generation = scene.generation();
    let options = SpaceConversionOptions {
        target: TargetSpace::try_new(
            Handedness::Left,
            Axis::PositiveY,
            Axis::PositiveZ,
            0.01,
            FrontFaceWinding::Clockwise,
        )
        .unwrap(),
        source_assumptions: None,
        length_rounding: LengthRounding::Allow,
    };
    let report = convert_scene_space(&mut scene, options, PostProcessControl::default())
        .expect("numeric glTF conversion must preserve nonspatial custom fields");
    assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
    assert_ne!(scene.generation(), input_generation);
    assert!(report.matches_scene(&scene));
    assert!(!import_evidence.matches_scene(&scene));
    let PostProcessOutcome::SpaceConversion(space) = report.outcome() else {
        panic!("numeric conversion must report space effects");
    };
    assert_eq!(space.input_generation(), input_generation);
    assert_eq!(space.output_generation(), scene.generation());
    assert_eq!(space.target(), options.target);
    assert!(!space.reverses_triangle_winding());
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_f32(
        primitive,
        AttributeSemanticRef::Position,
        AttributeDomain::Vertex,
        3,
        &[
            -100.0, 200.0, 300.0, 400.0, 500.0, -600.0, -700.0, -800.0, 900.0,
        ],
    );
    for (name, expected) in [
        ("gltf:_TEMPERATURE", temperature.as_slice()),
        ("gltf:_temperature", lowercase_temperature.as_slice()),
    ] {
        assert_f32(
            primitive,
            AttributeSemanticRef::Custom(name),
            AttributeDomain::Vertex,
            3,
            expected,
        );
    }
    let semantic = AttributeSemanticRef::Custom("gltf:_ID");
    let attribute = primitive
        .attribute(semantic, AttributeDomain::Vertex)
        .unwrap();
    assert_eq!(attribute.semantic(), semantic);
    assert_eq!(attribute.domain(), AttributeDomain::Vertex);
    assert_eq!(
        attribute.data(),
        AttributeData::DenseU32 {
            lanes: 2,
            values: &[0, 65_535, 32_769, 42, 1, 60_000],
        }
    );
}
