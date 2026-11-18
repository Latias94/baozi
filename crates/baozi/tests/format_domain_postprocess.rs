#![cfg(all(feature = "format-ply", feature = "postprocess"))]

use baozi::postprocess::{
    GeometryFieldEffects, PostProcessCause, PostProcessControl, PostProcessOperation,
    PostProcessOutcome, PostProcessRunDisposition, PostProcessRunError, PrimitiveCorner,
    PrimitiveFace, list_vertices, triangulate_primitive,
};
use baozi::{
    AttributeData, AttributeDomain, AttributeElement, AttributeSemanticRef, ImportReport, Importer,
    MaterialAssignment, PrimitiveRef, TopologyKind,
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
