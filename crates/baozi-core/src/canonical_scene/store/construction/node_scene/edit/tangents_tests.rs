//! Tangent edits preserve actual owner remapping and shared source payloads.

use crate::ValidatedScene;
use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::construction::node_scene::edit::tests::publish_selected_edit;
use crate::canonical_scene::store::construction::node_scene::tests::{
    single_trs_batch, successful_parts, test_limits,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneSuccessParts, NodeSceneTestTransaction,
};
use crate::canonical_scene::store::production::*;
use crate::canonical_scene::store::typed_storage::edit::VectorValues;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::GeometryReplacementFixture as SceneGeometryReplacement;
use crate::extension::ExtensionValueRef;
use crate::identity::SceneGenerationId;
use crate::namespaced::NamespacedName;
use crate::provenance::{ResourceIdentity, SourceObjectKind, SourceObjectLocator};
use crate::scene_space::SceneSpace;
use crate::{FormatId, MetadataOwnerRef, MetadataValueRef, SceneValidationLimits};

const TANGENTS: [[f32; 4]; 6] = [[1.0, 0.0, 0.0, 1.0]; 6];
fn source_scene(had_tangent: bool) -> NodeSceneSuccessParts {
    let positions = [0.0; 12];
    let second_positions = [0.0; 9];
    let vertex_normals = [0.0, 0.0, 1.0].repeat(4);
    let corner_normals = [0.0, 0.0, 1.0].repeat(6);
    let old_tangents = [1.0, 0.0, 0.0, -1.0].repeat(4);
    let vertex_uvs = [0.0; 8];
    let corner_uvs = [0.0; 12];
    let mut attributes = vec![
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            &vertex_normals,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Corner,
            3,
            &corner_normals,
            Presence::Absent,
        ),
    ];
    if had_tangent {
        attributes.push(GeometryAttributeAuthoring::f32(
            AttributeSemantic::Tangent,
            AttributeDomain::Vertex,
            4,
            &old_tangents,
            Presence::Absent,
        ));
    }
    attributes.push(GeometryAttributeAuthoring::f32(
        AttributeSemantic::Texcoord(7),
        AttributeDomain::Vertex,
        2,
        &vertex_uvs,
        Presence::Absent,
    ));
    attributes.push(GeometryAttributeAuthoring::f32(
        AttributeSemantic::Texcoord(7),
        AttributeDomain::Corner,
        2,
        &corner_uvs,
        Presence::Absent,
    ));
    let second = attributes.len() as u32;
    attributes.push(GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &second_positions,
        Presence::Absent,
    ));
    let indices = [0, 1, 2, 0, 2, 3];
    let primitives = [
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Present(&indices),
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, second),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(second, 1),
        ),
    ];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
    let mut attributes: Vec<_> = attributes
        .into_iter()
        .enumerate()
        .map(|(index, attribute)| {
            if index == second as usize || had_tangent && index == 3 {
                attribute.with_source_origin(SourceIdentityLocalId::new(0))
            } else {
                attribute
            }
        })
        .collect();
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]);
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 2];
    let deformation =
        DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &primitive_deformations, &[]);
    let resource = ResourceIdentity::new("fixtures/tangents/dependencies").unwrap();
    let format = FormatId::new("org.baozi.fixture").unwrap();
    let locator = SourceObjectLocator::indexed(SourceObjectKind::Document, 0);
    let resources = [ObservedResourceAuthoring::session_opaque(
        &resource,
        SessionOpaqueReason::CallerLabel,
    )];
    let sources = [SourceIdentityAuthoring::new(
        ResourceIdentityLocalId::new(0),
        &format,
        &locator,
    )];
    let key = NamespacedName::new("test:retained").unwrap();
    let mut metadata = vec![MetadataAuthoringEntry::new(
        ProfileOwner::Attribute {
            primitive: 1,
            local: 0,
        },
        &key,
        ExtensionValueRef::String("other primitive"),
    )];
    if had_tangent {
        metadata.push(MetadataAuthoringEntry::new(
            ProfileOwner::Attribute {
                primitive: 0,
                local: 3,
            },
            &key,
            ExtensionValueRef::String("old tangent"),
        ));
    }
    let profile =
        ProfileAuthoringBatch::new(&resources, &sources, MetadataAuthoringBatch::new(&metadata));
    let input = SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        single_trs_batch(),
        AppearanceAuthoringBatch::empty(),
        geometry,
        deformation,
        AnimationAuthoringBatch::empty(),
        profile,
    );
    let draft =
        NodeSceneTestTransaction::try_new(test_limits(), input, SceneValidationLimits::default())
            .unwrap()
            .finish_draft()
            .unwrap();
    successful_parts(
        draft
            .complete_with_generation_source_for_test(SceneGenerationId::reserve)
            .unwrap(),
    )
}

#[test]
fn tangent_replacement_remaps_actual_origins_and_shares_metadata_payloads() {
    for had_tangent in [false, true] {
        let source = source_scene(had_tangent);
        let mut input = ValidatedScene::from_node_scene(source.scene);
        let mut replacement = SceneGeometryReplacement::new(
            input
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id(),
        );
        replacement.tangents = Some(VectorValues::F32(&TANGENTS));
        replacement.normal_domain = AttributeDomain::Vertex;
        replacement.uv_set = 7;
        replacement.uv_domain = AttributeDomain::Corner;
        let edits = [replacement];
        let original = &input.as_node_scene().tables.profile;
        let metadata_count = original.state.metadata_entries.len();
        let entries_before = original.state.metadata_entries.as_ptr();
        let sources_before = original.sources.sources.as_ptr();
        let metadata_before = original.metadata.bytes.as_ptr();
        let output = publish_selected_edit(&mut input, &edits);
        let profile = &input.as_node_scene().tables.profile;
        assert_eq!(profile.state.metadata_entries.len(), metadata_count);
        assert_eq!(profile.state.metadata_entries.as_ptr(), entries_before);
        assert_eq!(profile.sources.sources.as_ptr(), sources_before);
        assert_eq!(profile.metadata.bytes.as_ptr(), metadata_before);
        let tangent = input
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .attributes()
            .nth(3)
            .unwrap();
        assert_eq!(tangent.domain(), AttributeDomain::Corner);
        let tangent_entry = input
            .metadata_entries()
            .find(|entry| entry.owner() == MetadataOwnerRef::Entity(tangent.metadata_owner()));
        assert_eq!(tangent_entry.is_some(), had_tangent);
        if let Some(entry) = tangent_entry {
            assert_eq!(entry.key(), "test:retained");
            assert!(matches!(
                entry.value(),
                MetadataValueRef::String("old tangent")
            ));
        }
        assert!(
            input
                .source_origin(tangent.metadata_owner())
                .unwrap()
                .is_none()
        );
        assert!(profile.state.source_origins.is_empty());
        assert_eq!(
            input.as_node_scene().tables.geometry.primitives()[1].attributes()[0]
                .source_origin
                .map(|source| source.get() - 1),
            Some(0)
        );
        let crate::canonical_scene::store::typed_storage::StoredAttributePayload::DenseF32(values) =
            input.as_node_scene().tables.geometry.primitives()[0]
                .attributes()
                .get(3)
                .unwrap()
                .payload
                .as_ref()
        else {
            panic!("tangent width")
        };
        assert_eq!(&values[..], TANGENTS.as_flattened());
        assert_eq!(input.source_identity_count(), 1);
        assert!(profile.state.source_origins.is_empty());
        let generation = input.generation();
        drop(input);
        assert_eq!(output.evidence.output_generation(), generation);
        drop(output);
    }
}
