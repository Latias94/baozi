use super::*;

#[test]
fn source_bad_index_preserves_nonzero_primitive_and_corner_in_the_public_error() {
    for index in [3, u32::MAX] {
        let factory = test_factory();
        let account = test_account(&factory, 256);
        let positions = [0.0_f32; 9];
        let attributes = [
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions,
                Presence::Absent,
            ),
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions,
                Presence::Absent,
            ),
        ];
        let valid = [0; 300];
        let mut invalid = valid;
        invalid[257] = index;
        let primitives = [
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Present(&valid),
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, 1),
            ),
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Present(&invalid),
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(1, 1),
            ),
        ];
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
        let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
        let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 2];
        let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
        let nodes = NodeAuthoringBatch::new(Presence::Present(&[]), &[]);
        let appearance = AppearanceAuthoringBatch::empty();
        let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
        let deformation =
            DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &primitive_deformations, &[]);
        let animation = AnimationAuthoringBatch::empty();
        let profile = profile_fixture(spatial, nodes, appearance, geometry, deformation, animation);
        let input = SceneAuthoringBatch::new(
            spatial,
            nodes,
            appearance,
            geometry,
            deformation,
            animation,
            profile.batch(),
        );
        let mut host = SceneCanonicalInvocationHost::new();
        let failure = {
            let draft = NodeSceneTestTransaction::with_account(
                &mut host,
                &account,
                test_limits(),
                input,
                SceneValidationLimits::default(),
            )
            .expect("bad-index test operation")
            .finish_draft()
            .expect("typed authoring rejection");
            let NodeSceneDraftBuild::Failure {
                authoring_rejection: Some(rejection),
                prepared,
            } = draft
            else {
                panic!("an invalid source index must never produce a candidate Scene");
            };
            let rejection = super::super::materialization::NodeSceneLaneRejection::from(rejection);
            assert_eq!(
                rejection.scene_validation_error(),
                Some(crate::SceneValidationError::VertexIndexOutOfRange {
                    primitive: 1,
                    corner: 257,
                    index,
                    vertex_count: 3,
                })
            );
            rich_failure(
                NodeSceneDraftBuild::Failure {
                    authoring_rejection: Some(rejection.into_inner()),
                    prepared,
                }
                .publish_with_generation_source_for_test(|| {
                    panic!("a bad index must not reserve a Scene generation");
                })
                .expect("rich bad-index failure"),
            )
        };
        drop(host);
        assert_released(failure, &account);
    }
}
