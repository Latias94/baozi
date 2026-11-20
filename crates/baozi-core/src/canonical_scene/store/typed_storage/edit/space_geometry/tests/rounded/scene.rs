use super::*;
use crate::__scene_integration::integration::{
    SceneEditRejection, SceneEditTransaction, SceneSpaceConversionIssue,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneConstructionTerminal, NodeSceneDraftBuild, NodeSceneTestTransaction,
};
use crate::canonical_scene::store::construction::{
    SceneConstructionLimits, SceneConstructionPhase, SceneConstructionUnit,
};
use crate::canonical_scene::store::production::*;
use crate::{
    AttributeData, AttributeElement, AttributeSemantic, AttributeSemanticRef, MorphDeltaSemantic,
    SceneValidationLimits, ValidatedScene,
};

fn authored_scene(points: [[f32; 3]; 3]) -> ValidatedScene {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Present(&[0, 1, 2]),
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 4),
    )];
    let mut attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            points.as_flattened(),
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Face,
            3,
            &[0.0, 0.0, 1.0],
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Texcoord(0),
            AttributeDomain::Corner,
            2,
            &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            Presence::Absent,
        ),
    ];
    let definitions = [MorphTargetDefinitionAuthoring::new(
        MorphTargetIdentity::new(0),
        Presence::Absent,
    )];
    let morphs = [LogicalMorphAuthoring::new(
        AuthoringRange::new(0, 1),
        &[0.0],
    )];
    let deltas = [MorphDeltaAuthoring::new(
        MorphDeltaSemantic::Position,
        MorphDeltaPayloadAuthoring::Dense {
            values: &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        },
    )];
    let targets = [PrimitiveMorphTargetAuthoring::new(&deltas)];
    let deformation = [PrimitiveDeformationAuthoring::new(
        Presence::Absent,
        &targets,
    )];
    let input = SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::STANDARD_TARGET, &[], &[]),
        NodeAuthoringBatch::new(Presence::Present(&[]), &[]),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        DeformationAuthoringBatch::new(&[], &definitions, &morphs, &deformation, &[]),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::empty(),
    );
    publish_scene(input)
}

fn publish_scene(input: SceneAuthoringBatch<'_, '_, '_>) -> ValidatedScene {
    let draft = NodeSceneTestTransaction::try_new(
        SceneConstructionLimits {
            operation_live_bytes: 8 << 20,
            dimension_live_bytes: 8 << 20,
            attempted_work: 1 << 20,
            consumed_work: 1 << 20,
        },
        input,
        SceneValidationLimits::default(),
    )
    .unwrap()
    .finish_draft()
    .unwrap();
    if let NodeSceneDraftBuild::Failure {
        ref authoring_rejection,
        ref completed,
    } = draft
    {
        panic!(
            "conversion fixture rejected: {authoring_rejection:?}; {:?}",
            completed.terminal_cause
        );
    }
    let terminal = draft.complete_for_test().unwrap();
    let NodeSceneConstructionTerminal::Success(parts) = terminal else {
        panic!("valid conversion fixture must publish")
    };
    ValidatedScene::from_node_scene(parts.scene)
}

fn progress() -> baozi_operation::FinalProgress<SceneConstructionPhase, SceneConstructionUnit> {
    baozi_operation::FinalProgress::new(
        SceneConstructionPhase::Publication,
        SceneConstructionUnit::Scene,
        1,
    )
}

#[test]
fn concave_polygon_conversion_preserves_the_authored_face_instead_of_auxiliary_fan_signs() {
    let points = [
        REVERSING[0],
        [65537.0, 65536.0, 0.0],
        REVERSING[1],
        REVERSING[2],
        [65536.0, 65537.0, 0.0],
    ];
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        points.as_flattened(),
        Presence::Absent,
    )];
    let mut scene = geometry_scene(
        GeometryTopologyAuthoring::Polygons(&[5]),
        Presence::Absent,
        &mut attributes,
    );
    let generation = scene.generation();
    let target = conversion(Handedness::Right, 0.01, FrontFaceWinding::CounterClockwise).target();
    let mut operation = SceneEditTransaction::from_operation(&mut scene, fixture_operation());
    let candidate = operation
        .build_space(target, None, crate::LengthRounding::Allow)
        .unwrap()
        .unwrap();
    let completion = operation.complete_space(candidate, progress()).unwrap();
    assert!(completion.evidence.is_some());
    assert_ne!(scene.generation(), generation);
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.topology(), TopologyKind::Polygons);
    assert_eq!(primitive.polygon_face_sizes(), Some(&[5][..]));
    let AttributeData::DenseF32 { values, .. } = primitive.positions().unwrap().data() else {
        panic!("converted polygon keeps F32 positions")
    };
    let rounded = values.as_chunks::<3>().0;
    assert_eq!(
        rounded,
        &[
            [6553600.0, 6553600.0, 0.0],
            [6553700.0, 6553600.0, 0.0],
            [6553604.5, 6553604.0, 0.0],
            [6553607.0, 6553606.0, 0.0],
            [6553600.0, 6553700.0, 0.0],
        ]
    );
    let triangulation = [[0, 1, 2], [0, 2, 4], [2, 3, 4]];
    let source_areas =
        triangulation.map(|triangle| signed_xy(triangle.map(|v| points[v].map(f64::from))));
    let output_areas =
        triangulation.map(|triangle| signed_xy(triangle.map(|v| rounded[v].map(f64::from))));
    assert_eq!(
        source_areas,
        [640.0 / 16384.0, 768.0 / 16384.0, 387.0 / 16384.0]
    );
    assert_eq!(output_areas, [400.0, 450.0, 249.0]);
}

#[test]
fn rounded_destination_rejection_preserves_published_scene_generation_and_every_field() {
    let mut scene = authored_scene(REVERSING);
    let generation = scene.generation();
    let space = scene.space();
    let primitive = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let facts = geometry_facts(scene.as_node_scene().read_geometry());
    let target = conversion(Handedness::Right, 0.01, FrontFaceWinding::CounterClockwise).target();
    let mut operation = SceneEditTransaction::from_operation(&mut scene, fixture_operation());
    let error = match operation.build_space(target, None, crate::LengthRounding::Allow) {
        Err(error) => error,
        _ => panic!("a reversed rounded triangle must not produce a publication candidate"),
    };
    assert!(matches!(
        error,
        SceneEditRejection::Space(SceneSpaceConversionIssue::NumericGeometry {
            attribute: 0,
            source: NumericConversionError::RoundedFaceOrientation {
                primitive: 0,
                face: 0,
            },
        })
    ));
    let completion = operation
        .finish_without_output(Some(error.stable_code()), progress())
        .unwrap();
    assert!(completion.evidence.is_none());
    assert_eq!(scene.generation(), generation);
    assert_eq!(scene.space(), space);
    facts.assert_unchanged(scene.as_node_scene().read_geometry());
    let primitive = scene
        .primitive(primitive)
        .expect("original generation-qualified handle survives");
    let morph = primitive.morph_targets().next().unwrap();
    assert_eq!(morph.definition().stable_identity(), 0);
    for vertex in 0..3 {
        assert_eq!(
            morph
                .delta(MorphDeltaSemantic::Position)
                .unwrap()
                .data()
                .value(vertex),
            Some(crate::Vec3::new(1.0, 0.0, 0.0))
        );
    }
}

#[test]
fn representable_conversion_keeps_declared_winding_face_normals_corners_and_relative_morphs() {
    for handedness in [Handedness::Right, Handedness::Left] {
        for winding in [
            FrontFaceWinding::CounterClockwise,
            FrontFaceWinding::Clockwise,
        ] {
            let mut scene = authored_scene([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
            let old_generation = scene.generation();
            let target = conversion(handedness, 0.01, winding).target();
            let mut operation =
                SceneEditTransaction::from_operation(&mut scene, fixture_operation());
            let candidate = operation
                .build_space(target, None, crate::LengthRounding::Allow)
                .unwrap()
                .unwrap();
            let completion = operation.complete_space(candidate, progress()).unwrap();
            assert!(completion.evidence.is_some());
            assert_ne!(scene.generation(), old_generation);
            assert_eq!(scene.space().handedness, handedness);
            assert_eq!(scene.space().front_face_winding, winding);
            assert_eq!(scene.space().unit_scale_to_meters, Some(0.01));
            let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
            let flip = (handedness == Handedness::Left) ^ (winding == FrontFaceWinding::Clockwise);
            assert_eq!(
                primitive.indices(),
                Some(if flip { &[0, 2, 1][..] } else { &[0, 1, 2][..] })
            );
            for domain in [AttributeDomain::Vertex, AttributeDomain::Face] {
                let AttributeData::DenseF32 { values, .. } =
                    primitive.normals(domain).unwrap().data()
                else {
                    panic!("normal domains and scalar width survive")
                };
                assert!(
                    values
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .all(|&n| n == [0.0, 0.0, 1.0])
                );
            }
            let AttributeData::DenseF32 { values, .. } = primitive
                .attribute(AttributeSemanticRef::Texcoord(0), AttributeDomain::Corner)
                .unwrap()
                .data()
            else {
                panic!("corner UV storage survives")
            };
            assert_eq!(
                values,
                if flip {
                    &[0.0, 0.0, 0.0, 1.0, 1.0, 0.0][..]
                } else {
                    &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0][..]
                }
            );
            let AttributeData::DenseF32 { values, .. } = primitive.positions().unwrap().data()
            else {
                panic!("position scalar width survives")
            };
            let x = if handedness == Handedness::Left {
                -100.0
            } else {
                100.0
            };
            assert_eq!(values, &[0.0, 0.0, 0.0, x, 0.0, 0.0, 0.0, 100.0, 0.0]);
            let oriented: [[f64; 3]; 3] = std::array::from_fn(|corner| {
                let vertex = primitive.indices().unwrap()[corner] as usize;
                std::array::from_fn(|axis| f64::from(values[vertex * 3 + axis]))
            });
            assert_eq!(
                signed_xy(oriented),
                if winding == FrontFaceWinding::Clockwise {
                    -10000.0
                } else {
                    10000.0
                }
            );
            let morph = primitive.morph_targets().next().unwrap();
            assert_eq!(morph.definition().stable_identity(), 0);
            for vertex in 0..3 {
                assert_eq!(
                    morph
                        .delta(MorphDeltaSemantic::Position)
                        .unwrap()
                        .data()
                        .value(vertex),
                    Some(crate::Vec3::new(x, 0.0, 0.0))
                );
            }
        }
    }
}

fn geometry_scene<'a>(
    topology: GeometryTopologyAuthoring<'a>,
    indices: Presence<&'a [u32]>,
    attributes: &mut [GeometryAttributeAuthoring<'a>],
) -> ValidatedScene {
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        topology,
        indices,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, attributes.len() as u32),
    )];
    publish_scene(SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::STANDARD_TARGET, &[], &[]),
        NodeAuthoringBatch::new(Presence::Present(&[]), &[]),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::new(&meshes, &primitives, attributes, &[]),
        DeformationAuthoringBatch::empty(),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::empty(),
    ))
}

fn f64_triangle_scene(points: [[f64; 3]; 3], sparse: bool) -> ValidatedScene {
    let positions = if sparse {
        GeometryAttributeAuthoring::sparse_f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            3,
            &[1, 2],
            points[1..].as_flattened(),
            &points[0],
        )
    } else {
        GeometryAttributeAuthoring::f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            points.as_flattened(),
        )
    };
    let mut attributes = [
        positions,
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            Presence::Absent,
        ),
    ];
    geometry_scene(
        GeometryTopologyAuthoring::TriangleList,
        Presence::Present(&[0, 1, 2]),
        &mut attributes,
    )
}

fn assert_f64_triangle(scene: &ValidatedScene, points: [[f64; 3]; 3], sparse: bool) {
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    assert_eq!(primitive.indices(), Some(&[0, 1, 2][..]));
    let positions = primitive.positions().unwrap();
    match (sparse, positions.data()) {
        (false, AttributeData::DenseF64 { lanes: 3, .. }) => {}
        (
            true,
            AttributeData::SparseF64 {
                lanes: 3,
                indices,
                logical_count: 3,
                ..
            },
        ) => assert_eq!(indices, &[1, 2]),
        (_, data) => panic!("unexpected Position storage: {data:?}"),
    }
    for (vertex, expected) in points.into_iter().enumerate() {
        let Some(AttributeElement::F64(point)) = positions.element(vertex) else {
            panic!("F64 Position must be readable");
        };
        assert_eq!(
            <[f64; 3]>::try_from(point).unwrap().map(f64::to_bits),
            expected.map(f64::to_bits)
        );
    }
    let AttributeData::DenseF32 { lanes: 3, values } =
        primitive.normals(AttributeDomain::Vertex).unwrap().data()
    else {
        panic!("authored vertex normals must be retained");
    };
    assert_eq!(values, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
}

fn convert(scene: &mut ValidatedScene, conversion: SpaceConversion) {
    let generation = scene.generation();
    let mut operation = SceneEditTransaction::from_operation(scene, fixture_operation());
    let candidate = operation
        .build_space(conversion.target(), None, crate::LengthRounding::Allow)
        .unwrap()
        .unwrap();
    let completion = operation.complete_space(candidate, progress()).unwrap();
    assert!(completion.evidence.is_some());
    assert_ne!(scene.generation(), generation);
}

#[test]
fn rounded_f64_triangle_rejects_reversal_and_retains_dense_and_sparse_scenes() {
    let u = f64::EPSILON;
    let points = [
        [1.0, 1.0, 0.0],
        [1.0 + 6.0 * u, 1.0 + 5.0 * u, 0.0],
        [1.0 + 9.0 * u, 1.0 + 8.0 * u, 0.0],
    ];
    let cm = conversion(Handedness::Right, 0.01, FrontFaceWinding::CounterClockwise);
    let half = conversion(Handedness::Right, 0.5, FrontFaceWinding::CounterClockwise);
    assert_eq!(signed_xy(points), 3.0 * 2.0_f64.powi(-104));
    assert_eq!(
        signed_xy(points.map(|point| cm.point_f64(point).unwrap())),
        -2.0_f64.powi(-90)
    );

    for sparse in [false, true] {
        let mut scene = f64_triangle_scene(points, sparse);
        let generation = scene.generation();
        let space = scene.space();
        let facts = geometry_facts(scene.as_node_scene().read_geometry());
        let mut operation = SceneEditTransaction::from_operation(&mut scene, fixture_operation());
        let error = match operation.build_space(cm.target(), None, crate::LengthRounding::Allow) {
            Err(error) => error,
            _ => panic!("rounded F64 triangle reverses its winding, sparse={sparse}"),
        };
        assert!(matches!(
            error,
            SceneEditRejection::Space(SceneSpaceConversionIssue::NumericGeometry {
                attribute: 0,
                source: NumericConversionError::RoundedFaceOrientation {
                    primitive: 0,
                    face: 0,
                },
            })
        ));
        let completion = operation
            .finish_without_output(Some(error.stable_code()), progress())
            .unwrap();
        assert!(completion.evidence.is_none());
        assert_eq!(scene.generation(), generation);
        assert_eq!(scene.space(), space);
        facts.assert_unchanged(scene.as_node_scene().read_geometry());
        assert_f64_triangle(&scene, points, sparse);

        convert(&mut scene, half);
        let doubled = points.map(|point| point.map(|component| component * 2.0));
        assert_eq!(signed_xy(doubled), 3.0 * 2.0_f64.powi(-102));
        assert_f64_triangle(&scene, doubled, sparse);

        let unit = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let mut scene = f64_triangle_scene(unit, sparse);
        convert(&mut scene, cm);
        assert_f64_triangle(
            &scene,
            [[0.0; 3], [100.0, 0.0, 0.0], [0.0, 100.0, 0.0]],
            sparse,
        );

        let wide = [
            [1.0e300_f64, 0.0, 0.0],
            [1.0e300_f64.next_up(), 0.0, 0.0],
            [1.0e300_f64, 1.0e-300, 0.0],
        ];
        let mut scene = f64_triangle_scene(wide, sparse);
        convert(&mut scene, half);
        assert_f64_triangle(
            &scene,
            wide.map(|point| point.map(|component| component * 2.0)),
            sparse,
        );

        let collinear = [[2.0, 3.0, 0.0], [3.0, 5.0, 0.0], [4.0, 7.0, 0.0]];
        let mut scene = f64_triangle_scene(collinear, sparse);
        convert(&mut scene, cm);
        assert_f64_triangle(
            &scene,
            collinear.map(|point| point.map(|component| component * 100.0)),
            sparse,
        );
    }
}

#[test]
fn rounded_f32_polygon_rejects_new_adjacent_and_closing_edge_collapse() {
    let cm = conversion(Handedness::Right, 0.01, FrontFaceWinding::CounterClockwise);
    let half = conversion(Handedness::Right, 0.5, FrontFaceWinding::CounterClockwise);
    let points = [
        [f32::from_bits(1.5_f32.to_bits() + 2), 0.0, 0.0],
        [f32::from_bits(1.5_f32.to_bits() + 3), 0.0, 0.0],
        [2.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    let rounded = points.map(|point| cm.point(point).unwrap());
    assert_ne!(points[0], points[1]);
    assert_eq!(rounded[0], rounded[1]);
    assert!(signed_xy([rounded[0], rounded[2], rounded[3]].map(|p| p.map(f64::from))) > 0.0);

    let make_scene = |points: [[f32; 3]; 4]| {
        let mut attributes = [GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            points.as_flattened(),
            Presence::Absent,
        )];
        geometry_scene(
            GeometryTopologyAuthoring::Polygons(&[4]),
            Presence::Absent,
            &mut attributes,
        )
    };
    for (points, edge) in [
        (points, 0),
        ([points[1], points[2], points[3], points[0]], 3),
    ] {
        let mut scene = make_scene(points);
        let generation = scene.generation();
        let space = scene.space();
        let facts = geometry_facts(scene.as_node_scene().read_geometry());
        let mut operation = SceneEditTransaction::from_operation(&mut scene, fixture_operation());
        let error = match operation.build_space(cm.target(), None, crate::LengthRounding::Allow) {
            Err(error) => error,
            _ => panic!("rounded ring collapses edge {edge} despite retaining positive area"),
        };
        assert!(matches!(
            error,
            SceneEditRejection::Space(SceneSpaceConversionIssue::NumericGeometry {
                attribute: 0,
                source: NumericConversionError::RoundedPolygonEdgeCollapse {
                    primitive: 0,
                    face: 0,
                    edge: actual,
                },
            }) if actual == edge
        ));
        let completion = operation
            .finish_without_output(Some(error.stable_code()), progress())
            .unwrap();
        assert!(completion.evidence.is_none());
        assert_eq!(scene.generation(), generation);
        assert_eq!(scene.space(), space);
        facts.assert_unchanged(scene.as_node_scene().read_geometry());

        convert(&mut scene, half);
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        assert_eq!(primitive.polygon_face_sizes(), Some(&[4][..]));
        let AttributeData::DenseF32 { values, .. } = primitive.positions().unwrap().data() else {
            panic!("successful conversion must retain F32 Position");
        };
        assert_eq!(
            values.as_chunks::<3>().0,
            &points.map(|p| p.map(|v| v * 2.0))
        );
    }

    let mut authored_duplicate = make_scene([points[0], points[0], points[2], points[3]]);
    convert(&mut authored_duplicate, cm);
}
