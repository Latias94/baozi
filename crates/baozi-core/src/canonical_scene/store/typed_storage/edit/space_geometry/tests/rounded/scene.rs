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
    AttributeData, AttributeSemantic, AttributeSemanticRef, MorphDeltaSemantic,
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
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Polygons(&[5]),
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 1),
    )];
    let mut attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        points.as_flattened(),
        Presence::Absent,
    )];
    let terminal = NodeSceneTestTransaction::try_new(
        SceneConstructionLimits {
            operation_live_bytes: 8 << 20,
            dimension_live_bytes: 8 << 20,
            attempted_work: 1 << 20,
            consumed_work: 1 << 20,
        },
        SceneAuthoringBatch::new(
            SpatialAuthoringBatch::new(&SceneSpace::STANDARD_TARGET, &[], &[]),
            NodeAuthoringBatch::new(Presence::Present(&[]), &[]),
            AppearanceAuthoringBatch::empty(),
            GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
            DeformationAuthoringBatch::empty(),
            AnimationAuthoringBatch::empty(),
            ProfileAuthoringBatch::empty(),
        ),
        SceneValidationLimits::default(),
    )
    .unwrap()
    .finish_draft()
    .unwrap()
    .complete_for_test()
    .unwrap();
    let NodeSceneConstructionTerminal::Success(parts) = terminal else {
        panic!("valid concave polygon must publish")
    };
    let mut scene = ValidatedScene::from_node_scene(parts.scene);
    let generation = scene.generation();
    let target = conversion(Handedness::Right, 0.01, FrontFaceWinding::CounterClockwise).target();
    let mut operation = SceneEditTransaction::from_operation(&mut scene, fixture_operation());
    let candidate = operation
        .build_space(target, None, SceneValidationLimits::default())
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
    let error = match operation.build_space(target, None, SceneValidationLimits::default()) {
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
                .build_space(target, None, SceneValidationLimits::default())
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
