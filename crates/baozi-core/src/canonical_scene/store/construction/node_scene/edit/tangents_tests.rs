//! Tangent edits preserve actual owner remapping and shared source payloads.

use std::cell::Cell;

use crate::ValidatedScene;
use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::construction::final_progress;
use crate::canonical_scene::store::construction::node_scene::edit::tests::{
    DEFAULT_EDIT_WORK_LIMIT, EditOperation, direct_scene_edit_operation, direct_scene_edit_runtime,
    publish_selected_edit,
};
use crate::canonical_scene::store::construction::node_scene::tests::{
    single_trs_batch, successful_parts, test_limits,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneSuccessParts, NodeSceneTestTransaction,
};
use crate::canonical_scene::store::production::*;
use crate::canonical_scene::store::typed_storage::edit::VectorValues;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    GeometryReplacementFixture as SceneGeometryReplacement, capture_geometry_fixtures,
};
use crate::extension::ExtensionValueRef;
use crate::identity::SceneGenerationId;
use crate::namespaced::NamespacedName;
use crate::provenance::{ResourceIdentity, SourceObjectKind, SourceObjectLocator};
use crate::scene_space::SceneSpace;
use crate::{FormatId, MetadataOwnerRef, MetadataValueRef, SceneValidationLimits};

const TANGENTS: [[f32; 4]; 6] = [[1.0, 0.0, 0.0, 1.0]; 6];

std::thread_local! {
    pub(super) static METADATA_REMOVAL_ROWS: Cell<usize> = const { Cell::new(0) };
}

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

fn triangle_scene(
    primitive_count: usize,
    first_tangent: usize,
    entries: &[MetadataAuthoringEntry<'_>],
) -> ValidatedScene {
    let positions = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let texcoords = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let tangents = &TANGENTS[..3];
    let fields = [
        (AttributeSemantic::Position, 3, positions.as_slice()),
        (AttributeSemantic::Tangent, 4, tangents.as_flattened()),
        (AttributeSemantic::Texcoord(0), 2, texcoords.as_slice()),
    ];
    let mut attributes = Vec::new();
    let primitives: Vec<_> = (0..primitive_count)
        .map(|row| {
            let start = attributes.len() as u32;
            let fields = if row < first_tangent {
                &fields[..1]
            } else {
                &fields[..]
            };
            attributes.extend(fields.iter().map(|(semantic, lanes, values)| {
                GeometryAttributeAuthoring::f32(
                    semantic.clone(),
                    AttributeDomain::Vertex,
                    *lanes,
                    values,
                    Presence::Absent,
                )
            }));
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::TriangleList,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(start, fields.len() as u32),
            )
        })
        .collect();
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
        0,
        primitive_count as u32,
    ))];
    let authoring = SceneAuthoringBatch::new(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        single_trs_batch(),
        AppearanceAuthoringBatch::empty(),
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut attributes, &[]),
        DeformationAuthoringBatch::empty(),
        AnimationAuthoringBatch::empty(),
        ProfileAuthoringBatch::new(&[], &[], MetadataAuthoringBatch::new(entries)),
    );
    let source = successful_parts(
        NodeSceneTestTransaction::try_new(
            test_limits(),
            authoring,
            SceneValidationLimits::default(),
        )
        .unwrap()
        .finish_draft()
        .unwrap()
        .complete_for_test()
        .unwrap(),
    );
    ValidatedScene::from_node_scene(source.scene)
}

#[test]
fn dense_tangent_removals_admit_one_unrelated_metadata_entry() {
    use baozi_operation::{OperationControl, StoreTerminalCause};

    const PRIMITIVE_COUNT: usize = 4_096;
    let key = NamespacedName::new("test:retained").unwrap();
    let source_with_metadata = |local| {
        triangle_scene(
            PRIMITIVE_COUNT,
            0,
            &[MetadataAuthoringEntry::new(
                ProfileOwner::Attribute {
                    primitive: 0,
                    local,
                },
                &key,
                ExtensionValueRef::String("authored attribute"),
            )],
        )
    };
    let remove_tangents = |input: &mut ValidatedScene, work_limit| {
        let (runtime, policy) = direct_scene_edit_runtime(OperationControl::default(), work_limit);
        let mut operation = EditOperation::from_operation(input, runtime);
        let selection = operation
            .with_action_execution(|source, execution| {
                let edits = source
                    .meshes()
                    .next()
                    .unwrap()
                    .primitives()
                    .map(|primitive| SceneGeometryReplacement {
                        remove_tangents: true,
                        ..SceneGeometryReplacement::new(primitive.id())
                    });
                capture_geometry_fixtures(execution, policy.scratch_dimension, edits)
            })
            .unwrap();
        let completed = operation
            .edit_geometry(selection, final_progress())
            .unwrap();
        assert_eq!(
            completed.terminal_cause,
            StoreTerminalCause::Success,
            "{:?}",
            completed.rejection
        );
        completed
    };

    // A hit on the first selected Tangent supplies a work ceiling for the paired miss.
    let mut tangent_metadata = source_with_metadata(1);
    let control = remove_tangents(&mut tangent_metadata, DEFAULT_EDIT_WORK_LIMIT);
    assert_eq!(control.evidence.unwrap().removed_metadata_entries(), 1);
    assert_eq!(tangent_metadata.metadata_count(), 0);

    let work_limit = control.resources.consumed_work();
    let mut position_metadata = source_with_metadata(0);
    let output = remove_tangents(&mut position_metadata, work_limit);
    let evidence = output.evidence.unwrap();
    assert_eq!(evidence.field_effects().tangent_removals, PRIMITIVE_COUNT);
    assert_eq!(evidence.removed_metadata_entries(), 0);
    assert!(output.resources.consumed_work() <= work_limit);

    let mesh = position_metadata.meshes().next().unwrap();
    assert!(mesh.primitives().all(|primitive| {
        primitive
            .attribute(
                crate::AttributeSemanticRef::Tangent,
                AttributeDomain::Vertex,
            )
            .is_none()
    }));
    let position = mesh.primitives().next().unwrap().positions().unwrap();
    let mut entries = position_metadata.metadata_entries();
    let entry = entries.next().unwrap();
    assert_eq!(
        entry.owner(),
        MetadataOwnerRef::Entity(position.metadata_owner())
    );
    assert_eq!(entry.key(), "test:retained");
    assert!(matches!(
        entry.value(),
        MetadataValueRef::String("authored attribute")
    ));
    assert!(entries.next().is_none());
}

#[test]
fn mixed_selected_edit_bounds_cancellation_during_metadata_removal_scan() {
    use baozi_operation::{
        CancellationOrigin, CancellationSignal, ControlCause, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS,
        OperationControl,
    };

    use crate::SceneSnapshotLimits;

    struct CancelOnRow(usize);
    impl CancellationSignal for CancelOnRow {
        fn is_cancelled(&self) -> bool {
            METADATA_REMOVAL_ROWS.get() >= self.0
        }
    }

    const PRIMITIVE_COUNT: usize = 4_096;
    const REMOVE_FLAG_START: usize = 1_024;
    const TANGENT_REPLACEMENT_START: usize = 2_048;
    const REMOVAL_ROW: usize = PRIMITIVE_COUNT - 1;
    let key = NamespacedName::new("test:retained").unwrap();
    // Keep the selection smaller than the metadata directory to exercise the selection scan.
    let mut entries: Vec<_> = (0..PRIMITIVE_COUNT)
        .map(|row| {
            MetadataAuthoringEntry::new(
                ProfileOwner::Primitive(row as u32),
                &key,
                ExtensionValueRef::Bool(true),
            )
        })
        .collect();
    entries.push(MetadataAuthoringEntry::new(
        ProfileOwner::Attribute {
            primitive: REMOVAL_ROW as u32,
            local: 1,
        },
        &key,
        ExtensionValueRef::String("authored tangent"),
    ));
    let mut input = triangle_scene(PRIMITIVE_COUNT, TANGENT_REPLACEMENT_START, &entries);
    let generation = input.generation();
    let limits = SceneSnapshotLimits::try_new(16_384, 8, 8_000_000).unwrap();
    let digest = input.capture_snapshot(limits).unwrap().digest();
    let profile = &input.as_node_scene().tables.profile;
    let original_entries = profile.state.metadata_entries.as_ptr();
    let original_text = profile.metadata.text.as_ptr();
    let normals = [[0.0, 0.0, 1.0]; 3];
    let tangents = &TANGENTS[..3];
    let edits: Vec<_> = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .enumerate()
        .map(|(row, primitive)| SceneGeometryReplacement {
            normals: Some(VectorValues::F32(&normals)),
            tangents: (TANGENT_REPLACEMENT_START..REMOVAL_ROW)
                .contains(&row)
                .then_some(VectorValues::F32(tangents)),
            remove_tangents: row >= REMOVE_FLAG_START,
            ..SceneGeometryReplacement::new(primitive.id())
        })
        .collect();

    // Request cancellation during normal-only edits, removals of absent tangents, and
    // tangent replacements. Only the last row removes an authored tangent.
    for cancel_at in [1, REMOVE_FLAG_START + 1, TANGENT_REPLACEMENT_START + 1] {
        METADATA_REMOVAL_ROWS.set(0);
        let control = OperationControl::default().with_cancellation(CancelOnRow(cancel_at));
        let (mut operation, policy) = direct_scene_edit_operation(&mut input, control);
        let mappings = operation
            .with_action_execution(|_, execution| {
                capture_geometry_fixtures(
                    execution,
                    policy.scratch_dimension,
                    edits.iter().copied(),
                )
            })
            .unwrap();
        let completed = operation.edit_geometry(mappings, final_progress()).unwrap();
        let rows = METADATA_REMOVAL_ROWS.replace(0);
        assert!(matches!(
            completed.control_cause,
            Some(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal
            })
        ));
        assert!(completed.evidence.is_none());
        assert_eq!(input.generation(), generation);
        assert_eq!(input.capture_snapshot(limits).unwrap().digest(), digest);
        let profile = &input.as_node_scene().tables.profile;
        assert_eq!(profile.state.metadata_entries.as_ptr(), original_entries);
        assert_eq!(profile.metadata.text.as_ptr(), original_text);
        assert!(
            (cancel_at..cancel_at + MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS).contains(&rows),
            "cancellation requested at row {cancel_at}, but the scan examined {rows} rows"
        );
    }
}
