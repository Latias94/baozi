//! Tangent edits preserve actual owner remapping and shared source payloads.

use crate::ValidatedScene;
use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::construction::node_scene::edit::tests::publish_selected_edit;
use crate::canonical_scene::store::construction::node_scene::edit::transaction::SceneGeometryReplacement;
use crate::canonical_scene::store::construction::node_scene::tests::{
    single_trs_batch, successful_parts, test_account, test_factory, test_limits,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneSuccessParts, NodeSceneTestTransaction,
};
use crate::canonical_scene::store::production::*;
use crate::canonical_scene::store::typed_storage::edit::VectorValues;
use crate::extension::ExtensionValueRef;
use crate::identity::SceneGenerationId;
use crate::namespaced::NamespacedName;
use crate::provenance::{ResourceIdentity, SourceObjectKind, SourceObjectLocator};
use crate::scene_space::SceneSpace;
use crate::{FormatId, SceneValidationLimits};
use baozi_operation::PhysicalStorageAccount;

const TANGENTS: [[f32; 4]; 6] = [[1.0, 0.0, 0.0, 1.0]; 6];
fn source_scene(account: PhysicalStorageAccount, had_tangent: bool) -> NodeSceneSuccessParts {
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
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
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
        ProfileOwner::Attribute(second),
        &key,
        ExtensionValueRef::String("other primitive"),
    )];
    if had_tangent {
        metadata.push(MetadataAuthoringEntry::new(
            ProfileOwner::Attribute(3),
            &key,
            ExtensionValueRef::String("old tangent"),
        ));
    }
    let mut origins = vec![SourceOriginAuthoring::new(
        ProfileOwner::Attribute(second),
        SourceIdentityLocalId::new(0),
    )];
    if had_tangent {
        origins.push(SourceOriginAuthoring::new(
            ProfileOwner::Attribute(3),
            SourceIdentityLocalId::new(0),
        ));
    }
    let profile =
        ProfileAuthoringBatch::new(&resources, &sources, MetadataAuthoringBatch::new(&metadata))
            .with_source_origins(&origins);
    let input = SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        single_trs_batch(),
        AppearanceAuthoringBatch::empty(),
        geometry,
        deformation,
        AnimationAuthoringBatch::empty(),
        profile,
    );
    let draft = NodeSceneTestTransaction::with_account(
        account,
        test_limits(),
        input,
        SceneValidationLimits::default(),
    )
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
        let factory = test_factory();
        let source = source_scene(test_account(&factory, 1024), had_tangent);
        let input = ValidatedScene::from_node_scene(source.scene);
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
        let output = publish_selected_edit(&input, &edits);
        let profile = &output.output().profile;
        let original = &input.as_node_scene().tables.profile;
        assert_eq!(
            profile.state.as_ref().metadata_entries.len(),
            original.state.as_ref().metadata_entries.len()
        );
        assert!(std::ptr::eq(
            profile.sources.as_ref(),
            original.sources.as_ref()
        ));
        assert!(std::ptr::eq(
            profile.metadata.as_ref(),
            original.metadata.as_ref()
        ));
        let tangent = output
            .scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .attributes()
            .nth(3)
            .unwrap();
        assert!(
            output
                .scene
                .source_origin(tangent.metadata_owner())
                .unwrap()
                .is_none()
        );
        let other = output.output().geometry.as_ref().primitives[1]
            .attributes
            .start() as u32;
        assert_eq!(profile.state.as_ref().source_origins.len(), 1);
        assert_eq!(
            profile.state.as_ref().source_origins[0].owner,
            CanonicalProfileOwner::Attribute(other)
        );
        assert_eq!(profile.state.as_ref().source_origins[0].source, 0);
        let crate::canonical_scene::store::typed_storage::StoredAttributePayload::DenseF32(values) =
            output.output().geometry.as_ref().attributes[3]
                .payload
                .as_ref()
        else {
            panic!("tangent width")
        };
        assert_eq!(&values[..], TANGENTS.as_flattened());
        drop(input);
        drop(source.report);
        assert_eq!(output.scene.source_identity_count(), 1);
        assert_eq!(profile.state.as_ref().source_origins.len(), 1);
        drop(output);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}
