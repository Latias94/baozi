//! Tangent owner remapping and exact dependency ancestry against a retained source Scene.

use super::*;
use crate::ValidatedScene;
use crate::attribute::AttributeSemantic;
use crate::canonical_scene::store::construction::TestDimension;
use crate::canonical_scene::store::construction::node_scene::edit::plan::BoundPendingNodeSceneEdit;
use crate::canonical_scene::store::construction::node_scene::edit::tests::publish_selected_edit;
use crate::canonical_scene::store::construction::node_scene::edit::transaction::{
    SceneGeometryPlanScratch, SceneGeometryReplacement,
};
use crate::canonical_scene::store::construction::node_scene::tests::{
    single_trs_batch, successful_parts, test_account, test_factory, test_limits,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneSuccessParts, NodeSceneTestTransaction,
};
use crate::canonical_scene::store::production::*;
use crate::canonical_scene::store::typed_storage::edit::VectorValues;
use crate::canonical_scene::store::typed_storage::edit::selected::GeometrySelectionPlan;
use crate::extension::ExtensionValueRef;
use crate::identity::SceneGenerationId;
use crate::namespaced::NamespacedName;
use crate::provenance::{OptionsDigest, ResourceIdentity, SourceObjectKind, SourceObjectLocator};
use crate::scene_space::SceneSpace;
use crate::{FormatId, SceneValidationLimits};
use baozi_operation::PhysicalStorageAccount;
use std::convert::Infallible;

const TANGENTS: [[f32; 4]; 6] = [[1.0, 0.0, 0.0, 1.0]; 6];
#[derive(Default)]
struct Control(u64);

impl TypedStorageBuildControl for Control {
    type Error = Infallible;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.0 += 1;
        Ok(action())
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.run_unit(action)
    }
}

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
    let mut owners = vec![
        ProfileOwner::Scene,
        ProfileOwner::SyntheticRoot,
        ProfileOwner::Node(NodeLocalId::new(0)),
        ProfileOwner::LogicalMesh(0),
        ProfileOwner::Primitive(0),
        ProfileOwner::Primitive(1),
    ];
    owners.extend((0..attributes.len() as u32).map(ProfileOwner::Attribute));
    let references: Vec<_> = (0..owners.len() as u32)
        .map(|index| [ProvenanceLocalId::new(index)])
        .collect();
    let attachments: Vec<_> = owners
        .iter()
        .copied()
        .zip(&references)
        .map(|(owner, refs)| OwnerProvenanceAuthoring::new(owner, refs))
        .collect();
    let provenance: Vec<_> = owners
        .iter()
        .map(|_| ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(0)))
        .collect();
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
    let profile = ProfileAuthoringBatch::new(
        LineageAuthoringBatch::new(&resources, &sources, &provenance, &attachments),
        MetadataAuthoringBatch::new(&metadata),
    );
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
fn retained_tangent_ancestry_uses_only_the_selected_domains_and_maps_all_owners() {
    for had_tangent in [false, true] {
        let factory = test_factory();
        let account = test_account(&factory, 1_024);
        let source = source_scene(account, had_tangent);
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
        let mut mappings = Vec::with_capacity(1);
        let geometry = GeometrySelectionPlan::try_new(
            input.as_node_scene().read_geometry(),
            &edits,
            SceneGeometryPlanScratch::for_test(&mut mappings),
            &mut Control::default(),
        )
        .unwrap();
        let options = OptionsDigest::sha256([73; 32]);
        let pending = BoundPendingNodeSceneEdit::try_selected_geometry::<TestDimension>(
            input.as_node_scene(),
            geometry,
            options,
            &mut || Ok(()),
        )
        .unwrap();
        let plan = pending.profile;
        assert_eq!(plan.target_count.as_u32(), 2);
        assert!(!plan.metadata.rewrites_payloads());
        let targets = ProfileEditTargets::Selection(geometry);
        let mut dependency_owners = vec![
            CanonicalProfileOwner::Primitive(0),
            CanonicalProfileOwner::Attribute(0),
            CanonicalProfileOwner::Attribute(1),
            CanonicalProfileOwner::Attribute(4 + u32::from(had_tangent)),
        ];
        if had_tangent {
            dependency_owners.push(CanonicalProfileOwner::Attribute(3));
        }
        let mut expected = Vec::new();
        let state = input.as_node_scene().tables.profile.state.as_ref();
        for owner in dependency_owners {
            let row = profile_owner(state, plan.source_layout, owner).unwrap();
            expected.extend_from_slice(row.attachments.get(&state.attachments).unwrap());
        }
        expected.sort_unstable_by_key(|reference| (reference.segment(), reference.local()));
        expected.dedup();
        let parents = owner_parents(
            input.as_node_scene(),
            plan.source_layout,
            targets,
            CanonicalProfileOwner::Attribute(3),
        )
        .unwrap();
        assert_eq!(parents.iter().collect::<Vec<_>>(), expected);
        assert_eq!(expected.len(), 4 + usize::from(had_tangent));
        let mut control = Control::default();
        let (lineage, _, _) = plan
            .build_lineage(
                input.as_node_scene(),
                &pending.operation,
                issue_profile_segment_nonce().unwrap(),
                &mut control,
            )
            .unwrap();
        assert_eq!(control.0, plan.lineage_work().unwrap());
        assert_eq!(
            lineage.provenance[1].parents.get(&lineage.parents),
            Some(expected.as_slice())
        );
        assert_eq!(lineage.operations.len(), 2);
        for ordinal in 0..plan.source_layout.owner_count() {
            let source_owner = plan.source_layout.owner_at(ordinal).unwrap();
            let output_owner = targets.output_owner(source_owner).unwrap();
            assert_eq!(targets.source_owner(output_owner), Some(source_owner));
        }
        assert_eq!(
            targets.source_owner(CanonicalProfileOwner::Attribute(3)),
            had_tangent.then_some(CanonicalProfileOwner::Attribute(3))
        );
        let output = publish_selected_edit(&input, &edits, options);
        let source_state = input.as_node_scene().tables.profile.state.as_ref();
        let output_state = output.output().profile.state.as_ref();
        assert_eq!(
            output_state.owners.len(),
            source_state.owners.len() + usize::from(!had_tangent)
        );
        assert_eq!(
            output_state.metadata_entries.len(),
            source_state.metadata_entries.len()
        );
        let output_lineage = output
            .output()
            .profile
            .state
            .as_ref()
            .segments
            .last()
            .unwrap()
            .lineage
            .as_ref();
        assert_eq!(
            output_lineage.provenance[1]
                .parents
                .get(&output_lineage.parents),
            Some(expected.as_slice())
        );
        assert_eq!(output_lineage.operations[1].options, options);
        assert!(std::ptr::eq(
            input.as_node_scene().tables.profile.metadata.as_ref(),
            output.output().profile.metadata.as_ref()
        ));
        assert!(
            !input
                .as_node_scene()
                .lineage()
                .account()
                .snapshot()
                .poisoned()
        );
        drop(input);
        drop(source.report);
        for parent in expected {
            assert!(output.output().profile.resolve(parent).is_some());
        }
        drop(output);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}
