//! Regression coverage for typed edits against an actual retained, centrally validated source.

use crate::canonical_scene::store::production::CanonicalMetadataOwner;

#[path = "appearance_tests.rs"]
mod appearance_tests;
#[path = "normals_tests/source_metadata_tests.rs"]
mod source_metadata_tests;

use std::convert::Infallible;
use std::sync::atomic::AtomicU64;

use baozi_operation::{OperationControl, PhysicalStorageAccount, StoreRuntimeError};

use crate::attribute::{AttributeDomain, AttributeSemantic, CustomAttributeSemantic};
use crate::canonical_scene::store::construction::node_scene::edit::graph::construct_scene_edit;
use crate::canonical_scene::store::construction::node_scene::edit::plan::BoundPendingNodeSceneEdit;
use crate::canonical_scene::store::construction::node_scene::tests::{
    single_trs_batch, successful_parts, test_account, test_factory, test_limits,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneSuccessParts, NodeSceneTestTransaction, SceneDirectCompletion, SceneStorage,
};
use crate::canonical_scene::store::construction::{
    SceneConstructionPhase, SceneConstructionUnit, SceneDirectOperation, TestDimension,
};
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AuthoringRange, CanonicalProfileOwner,
    DeformationAuthoringBatch, GeometryAttributeAuthoring, GeometryAuthoringBatch,
    GeometryLogicalMeshAuthoring, GeometryPrimitiveAuthoring, GeometryTopologyAuthoring,
    LogicalMorphAuthoring, MetadataAuthoringBatch, MetadataAuthoringEntry, NodeLocalId,
    ObservedResourceAuthoring, Presence, PrimitiveDeformationAuthoring, ProfileAuthoringBatch,
    ProfileOwner, ResourceIdentityLocalId, SceneAuthoringBatch, SessionOpaqueReason,
    SourceIdentityAuthoring, SourceIdentityLocalId, SpatialAuthoringBatch,
};

use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildControl;
use crate::canonical_scene::store::typed_storage::edit::VectorValues;
use crate::canonical_scene::store::typed_storage::profile::{
    ProfileStorage, StoredMetadataEntry, StoredMetadataValue,
};
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::canonical_scene::store::typed_storage::{SceneTables, StoredAttributePayload};
use crate::extension::{ExtensionArrayRef, ExtensionMediaType, ExtensionValueRef};
use crate::identity::SceneGenerationId;
use crate::namespaced::NamespacedName;
use crate::provenance::{ResourceIdentity, SourceObjectKind, SourceObjectLocator};
use crate::scene_space::SceneSpace;
use crate::{FormatId, SceneValidationLimits};

use super::super::tests::{publish_selected_edit, publish_space_edit};
use super::super::transaction::{SceneGeometryPlanScratch, SceneGeometryReplacement};
use super::NodeSceneEditProfilePlan;
use crate::ValidatedScene;
use crate::canonical_scene::store::typed_storage::edit::selected::{
    GeometrySelectionPlan, LocalMapping,
};

const GENERATED_NORMALS: [[f32; 3]; 6] = [[0.0, 0.0, 1.0]; 6];
const SECOND_PAYLOAD: [u8; 3] = [0x41, 0x42, 0x43];
const METADATA_SCALARS: [f64; 2] = [-0.0, f64::from_bits(0x3ff0_0000_0000_0001)];

#[derive(Default)]
struct Control(u64);

impl TypedStorageBuildControl for Control {
    type Error = Infallible;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        let result = action();
        self.0 += 1;
        Ok(result)
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        TypedStorageBuildControl::run_unit(self, action)
    }
}

impl TypedStorageValidationControl for Control {
    type Error = Infallible;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        TypedStorageBuildControl::run_unit(self, action).map(Some)
    }
}

fn source_scene(
    account: PhysicalStorageAccount,
    generation: &AtomicU64,
    normal: bool,
    tangent: bool,
) -> NodeSceneSuccessParts {
    source_scene_with_reservation(account, normal, tangent, || {
        SceneGenerationId::reserve_from(generation)
    })
}

fn source_scene_with_reservation(
    account: PhysicalStorageAccount,
    normal: bool,
    tangent: bool,
    reserve: impl FnOnce() -> Result<
        crate::identity::ReservedSceneGeneration,
        crate::identity::SceneGenerationError,
    >,
) -> NodeSceneSuccessParts {
    let positions = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0];
    let old_normals = [0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0];
    let tangents = [
        1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0,
    ];
    let texcoords = [0.0, -0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let groups = [7, 7];
    let custom = [1.0_f64, -0.0, f64::from_bits(0x3ff0_0000_0000_0001), 4.0];
    let second_positions = [0.0, 0.0, 2.0, 1.0, 0.0, 2.0, 0.0, 1.0, 2.0];
    let second_custom = [9.0_f64, -0.0, 11.0];
    let indices = [0, 1, 2, 0, 2, 3];
    let semantic = CustomAttributeSemantic::new("test:precision").expect("custom semantic");
    let mut attributes = vec![GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
        Presence::Absent,
    )];
    let normal_index = normal.then(|| {
        let index = attributes.len() as u32;
        attributes.push(GeometryAttributeAuthoring::f32(
            AttributeSemantic::Normal,
            AttributeDomain::Vertex,
            3,
            &old_normals,
            Presence::Absent,
        ));
        index
    });
    let tangent_index = tangent.then(|| {
        let index = attributes.len() as u32;
        attributes.push(GeometryAttributeAuthoring::f32(
            AttributeSemantic::Tangent,
            AttributeDomain::Vertex,
            4,
            &tangents,
            Presence::Absent,
        ));
        index
    });
    let texcoord_index = attributes.len() as u32;
    attributes.push(GeometryAttributeAuthoring::f32(
        AttributeSemantic::Texcoord(0),
        AttributeDomain::Corner,
        2,
        &texcoords,
        Presence::Absent,
    ));
    attributes.push(GeometryAttributeAuthoring::u32(
        AttributeSemantic::SmoothingGroup,
        AttributeDomain::Face,
        1,
        &groups,
    ));
    attributes.push(GeometryAttributeAuthoring::f64(
        AttributeSemantic::Custom(semantic.clone()),
        AttributeDomain::Vertex,
        1,
        &custom,
    ));
    let second_start = attributes.len() as u32;
    attributes.push(GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &second_positions,
        Presence::Absent,
    ));
    attributes.push(GeometryAttributeAuthoring::f64(
        AttributeSemantic::Custom(semantic),
        AttributeDomain::Vertex,
        1,
        &second_custom,
    ));
    let primitives = [
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Present(&indices),
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(0, second_start),
        ),
        GeometryPrimitiveAuthoring::new(
            GeometryTopologyAuthoring::TriangleList,
            Presence::Absent,
            crate::MaterialAssignment::Unspecified,
            AuthoringRange::new(second_start, 2),
        ),
    ];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2))];
    let origin_attributes = [
        Some(texcoord_index),
        Some(second_start + 1),
        normal_index,
        tangent_index,
    ];
    let attributes: Vec<_> = attributes
        .into_iter()
        .enumerate()
        .map(|(index, attribute)| {
            if origin_attributes.contains(&Some(index as u32)) {
                attribute.with_source_origin(SourceIdentityLocalId::new(0))
            } else {
                attribute
            }
        })
        .collect();
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 2];
    let deformation =
        DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &primitive_deformations, &[]);

    let resource = ResourceIdentity::new("fixtures/normals/two-primitives").expect("resource");
    let format = FormatId::new("org.baozi.fixture").expect("format");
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

    let keys = ["test:normal", "test:tangent", "test:uv", "test:second"]
        .map(|key| NamespacedName::new(key).expect("metadata key"));
    let media_type = ExtensionMediaType::new("application/octet-stream").expect("media type");
    let removed_payload = [0xde, 0xad, 0xbe, 0xef];
    let mut metadata = Vec::new();
    if let Some(index) = normal_index {
        metadata.push(MetadataAuthoringEntry::new(
            ProfileOwner::Attribute(index),
            &keys[0],
            ExtensionValueRef::String("normal α"),
        ));
    }
    if let Some(index) = tangent_index {
        metadata.push(MetadataAuthoringEntry::new(
            ProfileOwner::Attribute(index),
            &keys[1],
            ExtensionValueRef::Bytes {
                media_type: &media_type,
                payload: &removed_payload,
            },
        ));
    }
    metadata.push(MetadataAuthoringEntry::new(
        ProfileOwner::Attribute(texcoord_index),
        &keys[2],
        ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&METADATA_SCALARS)),
    ));
    metadata.push(MetadataAuthoringEntry::new(
        ProfileOwner::Attribute(second_start + 1),
        &keys[3],
        ExtensionValueRef::Bytes {
            media_type: &media_type,
            payload: &SECOND_PAYLOAD,
        },
    ));
    metadata.reverse();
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
    let draft = NodeSceneTestTransaction::with_account(
        account,
        test_limits(),
        input,
        SceneValidationLimits::default(),
    )
    .expect("normals source admission")
    .finish_draft()
    .expect("normals source construction");
    successful_parts(
        draft
            .complete_with_generation_source_for_test(reserve)
            .expect("normals source publication"),
    )
}

fn selected_profile_plan<'a>(
    input: &'a SceneStorage,
    edits: &'a [SceneGeometryReplacement<'a>],
    mappings: &'a mut Vec<LocalMapping>,
) -> NodeSceneEditProfilePlan<'a> {
    let geometry = GeometrySelectionPlan::try_new(
        input.read_geometry(),
        edits,
        SceneGeometryPlanScratch::for_test(mappings),
        &mut Control::default(),
    )
    .unwrap();
    BoundPendingNodeSceneEdit::try_selected_geometry::<TestDimension>(input, geometry, &mut || {
        Ok(())
    })
    .unwrap()
    .profile
}

/// Owns the actual direct completion and its original construction rejection, if any.
struct RetainedEdit {
    completed: SceneDirectCompletion,
    rejection: Option<StoreRuntimeError<TestDimension>>,
}
impl RetainedEdit {
    fn output(&self) -> &SceneTables {
        &self
            .completed
            .scene
            .as_ref()
            .expect("accepted direct edit")
            .as_node_scene()
            .tables
    }
}

/// Exercises the production graph/profile builders and actual-table validator on one source.
fn retain_edit(pending: BoundPendingNodeSceneEdit<'_>) -> RetainedEdit {
    let result = retain_controlled_edit(
        pending,
        OperationControl::default(),
        || {},
        SceneGenerationId::reserve,
    );
    assert!(
        result.completed.scene.is_some(),
        "valid direct edit: {:?}",
        result.rejection
    );
    result
}

fn retain_controlled_edit(
    pending: BoundPendingNodeSceneEdit<'_>,
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
    before_retention: impl Fn(),
    reserve: impl FnOnce() -> Result<
        crate::identity::ReservedSceneGeneration,
        crate::identity::SceneGenerationError,
    >,
) -> RetainedEdit {
    use crate::canonical_scene::store::construction::final_progress;
    use crate::canonical_scene::store::construction::node_scene::SceneCandidate;
    use crate::canonical_scene::store::construction::node_scene::edit::transaction::SceneEditRejection;
    use baozi_operation::__retained_store_integration::authority::StoreExecutionPolicy;
    use baozi_operation::{DimensionPolicy, LedgerLimits};

    let dimension: usize = 0;
    let limits = test_limits();
    let ledger = LedgerLimits::new(
        limits.operation_live_bytes,
        [(
            TestDimension::SceneOutput,
            DimensionPolicy::reservable_bytes(
                limits.attempted_work,
                limits.consumed_work,
                limits.dimension_live_bytes,
            ),
        )]
        .into_iter(),
    )
    .unwrap();
    let policy = StoreExecutionPolicy {
        work_dimension: dimension,
        scratch_dimension: dimension,
        retained_dimension: dimension,
        semantic_bytes_dimension: None,
    };
    let mut operation =
        SceneDirectOperation::try_new_derived(control, ledger, pending.input.lineage(), policy)
            .expect("source-bound direct edit startup");
    let built = operation.with_output_execution_from(pending.input.lineage(), |execution| {
        before_retention();
        let work_started = execution.consumed_work()?;
        let candidate = construct_scene_edit(
            execution,
            &pending,
            SceneValidationLimits::default(),
            work_started,
        )
        .map_err(|cause| match cause {
            SceneEditRejection::Runtime(cause) => cause,
            _ => StoreRuntimeError::ConstructionInvariantUnverified,
        })?;
        Ok::<_, StoreRuntimeError<TestDimension>>(SceneCandidate {
            candidate,
            origin: execution.origin(),
        })
    });
    match built {
        Ok(candidate) => {
            let completed = candidate
                .complete_direct_with_generation_source(operation, final_progress(), reserve)
                .expect("direct edit terminal capture");
            if let Some(scene) = &completed.scene {
                assert!(
                    pending
                        .input
                        .lineage()
                        .account()
                        .is_same_account(scene.as_node_scene().lineage().account())
                );
                assert!(
                    !pending
                        .input
                        .lineage()
                        .is_same_publication(scene.as_node_scene().lineage())
                );
            }
            RetainedEdit {
                completed,
                rejection: None,
            }
        }
        Err(cause) => {
            let completed = operation
                .finish_without_output(Some(0x4e4f_5201), final_progress())
                .expect("rejected direct edit terminal capture");
            RetainedEdit {
                completed: SceneDirectCompletion {
                    scene: None,
                    snapshot: completed.snapshot,
                    terminal_cause: completed.terminal_cause,
                    control_cause: completed.control_cause,
                },
                rejection: Some(cause),
            }
        }
    }
}

fn assert_cancelled_edit(result: &RetainedEdit) {
    use baozi_operation::{
        CancellationOrigin, ControlCause, StorePreparationFailureClass, StoreTerminalCause,
    };
    assert!(result.completed.scene.is_none());
    assert!(
        matches!(result.completed.terminal_cause, StoreTerminalCause::Failure(cause)
        if cause.class() == StorePreparationFailureClass::Control)
    );
    assert!(matches!(
        result.completed.control_cause,
        Some(ControlCause::Cancelled {
            origin: CancellationOrigin::Signal
        })
    ));
    if let Some(cause) = &result.rejection {
        assert!(matches!(
            cause,
            StoreRuntimeError::Control(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal,
            })
        ));
    }
    assert!(
        result
            .completed
            .snapshot
            .as_ref()
            .dimension(0)
            .is_some_and(|dimension| {
                // Entry cancellation can precede the first semantic action; owner cloning
                // contributes no synthetic work to that genuine zero-length prefix.
                dimension.attempted() >= dimension.consumed()
            })
    );
}

#[derive(Clone, Copy)]
struct ProfileValidationFacts {
    output_layout: crate::canonical_scene::store::production::ProfileOwnerLayout,
}
impl From<NodeSceneEditProfilePlan<'_>> for ProfileValidationFacts {
    fn from(plan: NodeSceneEditProfilePlan<'_>) -> Self {
        Self {
            output_layout: plan.output_layout,
        }
    }
}
fn assert_valid_profile(tables: &SceneTables, plan: impl Into<ProfileValidationFacts>) {
    let layout = super::SceneEvidenceCounts::from_tables(tables)
        .unwrap()
        .profile_owner_layout()
        .unwrap();
    assert_eq!(layout, plan.into().output_layout);
    let mut control = Control::default();
    assert_eq!(
        tables
            .profile
            .validate_metadata_relations(&mut control, layout),
        Ok(Ok(true))
    );
    assert_eq!(
        control.0,
        u64::try_from(tables.profile.state.as_ref().metadata_entries.len()).unwrap()
    );
}

fn origin(tables: &SceneTables, owner: CanonicalProfileOwner) -> Option<u32> {
    if let CanonicalProfileOwner::Attribute(index) = owner {
        return tables.geometry.attributes()[index as usize]
            .source_origin
            .map(|source| source.get() - 1);
    }
    tables
        .profile
        .state
        .as_ref()
        .source_origins
        .iter()
        .find(|row| row.owner == owner)
        .map(|row| row.source)
}

fn metadata<'a>(profile: &'a ProfileStorage, key: &str) -> &'a StoredMetadataEntry {
    let pools = profile.metadata.as_ref();
    profile
        .state
        .as_ref()
        .metadata_entries
        .iter()
        .find(|entry| entry.key.get_str(&pools.text) == Some(key))
        .expect("retained metadata entry")
}

fn assert_metadata(profile: &ProfileStorage, normal: bool, uv_owner: u32, second_owner: u32) {
    let pools = profile.metadata.as_ref();
    assert!(
        !profile
            .state
            .as_ref()
            .metadata_entries
            .iter()
            .any(|entry| { entry.key.get_str(&pools.text) == Some("test:tangent") })
    );
    let uv = metadata(profile, "test:uv");
    assert_eq!(
        uv.owner,
        CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute(uv_owner))
    );
    let StoredMetadataValue::F64Array(range) = uv.value else {
        panic!("F64 metadata type");
    };
    let values = range.get(&pools.f64s).expect("F64 metadata range");
    assert_eq!(
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        METADATA_SCALARS.map(f64::to_bits)
    );
    let second = metadata(profile, "test:second");
    assert_eq!(
        second.owner,
        CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute(second_owner))
    );
    let StoredMetadataValue::Bytes {
        media_type,
        payload,
    } = second.value
    else {
        panic!("second primitive bytes metadata");
    };
    assert_eq!(
        media_type.get_str(&pools.text),
        Some("application/octet-stream")
    );
    assert_eq!(payload.get(&pools.bytes), Some(SECOND_PAYLOAD.as_slice()));
    if normal {
        let entry = metadata(profile, "test:normal");
        assert_eq!(
            entry.owner,
            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute(1))
        );
        let StoredMetadataValue::String(value) = entry.value else {
            panic!("normal metadata type");
        };
        assert_eq!(value.get_str(&pools.text), Some("normal α"));
    }
}

#[test]
fn smooth_replacement_clears_generated_origins_and_compacts_removed_tangent_metadata() {
    let factory = test_factory();
    let account = test_account(&factory, 512);
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene_with_reservation(account, true, true, SceneGenerationId::reserve);
    let input = ValidatedScene::from_node_scene(scene);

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
    replacement.normals = Some(VectorValues::F32(&GENERATED_NORMALS));
    replacement.remove_tangents = true;
    replacement.smooth = true;
    let edits = [replacement];
    let mut mappings = Vec::with_capacity(1);
    let plan = selected_profile_plan(input.as_node_scene(), &edits, &mut mappings);

    assert!(plan.rewrite.unwrap().metadata.rewrites_payloads());
    let output = publish_selected_edit(&input, &edits);
    let profile = &output.output().profile;

    assert!(!std::ptr::eq(
        input.as_node_scene().tables.profile.state.as_ref(),
        profile.state.as_ref()
    ));
    assert_eq!(profile.state.as_ref().metadata_entries.len(), 3);

    assert_valid_profile(output.output(), plan);
    assert_metadata(profile, true, 2, 6);
    assert_eq!(
        origin(output.output(), CanonicalProfileOwner::Attribute(1)),
        None
    );
    assert_eq!(
        origin(output.output(), CanonicalProfileOwner::Attribute(2)),
        Some(0)
    );
    assert_eq!(
        origin(output.output(), CanonicalProfileOwner::Attribute(6)),
        Some(0)
    );
    assert_eq!(profile.metadata.as_ref().bytes, SECOND_PAYLOAD);
    assert!(!std::ptr::eq(
        input.as_node_scene().tables.profile.metadata.as_ref(),
        profile.metadata.as_ref()
    ));

    let output_geometry = &output.output().geometry;
    let StoredAttributePayload::DenseF32(values) = output_geometry.attributes()[1].payload.as_ref()
    else {
        panic!("generated normals retain F32 width")
    };
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        GENERATED_NORMALS
            .as_flattened()
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
    );

    let validation_facts = ProfileValidationFacts::from(plan);
    drop(input);
    drop(source_report);
    assert_valid_profile(output.output(), validation_facts);
    assert_metadata(&output.output().profile, true, 2, 6);
    drop(output);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn adding_smooth_normals_reindexes_following_owners_without_copying_metadata_payloads() {
    let factory = test_factory();
    let account = test_account(&factory, 512);
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene_with_reservation(account, false, false, SceneGenerationId::reserve);
    let input = ValidatedScene::from_node_scene(scene);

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
    replacement.normals = Some(VectorValues::F32(&GENERATED_NORMALS));
    replacement.remove_tangents = false;
    replacement.smooth = true;
    let edits = [replacement];
    let mut mappings = Vec::with_capacity(1);
    let plan = selected_profile_plan(input.as_node_scene(), &edits, &mut mappings);

    assert!(!plan.rewrite.unwrap().metadata.rewrites_payloads());
    let output = publish_selected_edit(&input, &edits);
    let profile = &output.output().profile;

    assert!(!std::ptr::eq(
        input.as_node_scene().tables.profile.state.as_ref(),
        profile.state.as_ref()
    ));
    assert_eq!(profile.state.as_ref().metadata_entries.len(), 2);

    assert_valid_profile(output.output(), plan);
    assert_metadata(profile, false, 2, 6);
    assert_eq!(
        origin(output.output(), CanonicalProfileOwner::Attribute(1)),
        None
    );
    assert_eq!(
        origin(output.output(), CanonicalProfileOwner::Attribute(2)),
        Some(0)
    );
    assert_eq!(
        origin(output.output(), CanonicalProfileOwner::Attribute(6)),
        Some(0)
    );
    assert!(std::ptr::eq(
        input.as_node_scene().tables.profile.metadata.as_ref(),
        profile.metadata.as_ref()
    ));

    assert_eq!(
        output.output().geometry.primitives()[1].attributes.start(),
        5
    );
    let output_geometry = &output.output().geometry;
    let StoredAttributePayload::DenseF32(values) = output_geometry.attributes()[1].payload.as_ref()
    else {
        panic!("generated normals retain F32 width")
    };
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        GENERATED_NORMALS
            .as_flattened()
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
    );

    let validation_facts = ProfileValidationFacts::from(plan);
    drop(input);
    drop(source_report);
    assert_valid_profile(output.output(), validation_facts);
    assert_metadata(&output.output().profile, false, 2, 6);
    drop(output);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn flat_replacement_preserves_unrelated_declarations_and_metadata() {
    let factory = test_factory();
    let account = test_account(&factory, 512);
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene_with_reservation(account, true, false, SceneGenerationId::reserve);
    let input = ValidatedScene::from_node_scene(scene);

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
    replacement.normals = Some(VectorValues::F32(&GENERATED_NORMALS));
    replacement.remove_tangents = false;
    replacement.smooth = false;
    let edits = [replacement];
    let mut mappings = Vec::with_capacity(1);
    let plan = selected_profile_plan(input.as_node_scene(), &edits, &mut mappings);

    let output = publish_selected_edit(&input, &edits);
    let profile = &output.output().profile;

    assert_valid_profile(output.output(), plan);
    assert_metadata(profile, true, 2, 6);
    assert_eq!(
        origin(output.output(), CanonicalProfileOwner::Attribute(1)),
        None
    );
    assert_eq!(
        origin(output.output(), CanonicalProfileOwner::Attribute(2)),
        Some(0)
    );
    assert_eq!(
        origin(output.output(), CanonicalProfileOwner::Attribute(6)),
        Some(0)
    );

    assert!(std::ptr::eq(
        input.as_node_scene().tables.profile.metadata.as_ref(),
        profile.metadata.as_ref()
    ));
    let output_geometry = &output.output().geometry;
    let StoredAttributePayload::DenseF32(values) = output_geometry.attributes()[1].payload.as_ref()
    else {
        panic!("generated normals retain F32 width")
    };
    assert_eq!(
        values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        GENERATED_NORMALS
            .as_flattened()
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
    );

    let validation_facts = ProfileValidationFacts::from(plan);
    drop(input);
    drop(source_report);
    assert_valid_profile(output.output(), validation_facts);
    assert_metadata(&output.output().profile, true, 2, 6);
    drop(output);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn winding_conversion_keeps_direct_declarations_and_owner_indices() {
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::scene_space::{Axis, FrontFaceWinding, Handedness};
    use crate::space_conversion::{SpaceConversion, TargetSpace};
    let factory = test_factory();
    let account = test_account(&factory, 1_024);
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene_with_reservation(account, false, false, SceneGenerationId::reserve);
    let input = ValidatedScene::from_node_scene(scene);
    let target = TargetSpace::try_new(
        Handedness::Right,
        Axis::PositiveY,
        Axis::NegativeZ,
        1.0,
        FrontFaceWinding::Clockwise,
    )
    .unwrap();
    let conversion =
        SpaceConversion::try_new(&SceneSpace::UNKNOWN, target, Some(TargetSpace::STANDARD))
            .unwrap();
    let space = SceneSpacePlan::try_new(
        &input.as_node_scene().tables,
        conversion,
        &mut Control::default(),
    )
    .unwrap();

    let pending = BoundPendingNodeSceneEdit::try_space_conversion::<TestDimension>(
        input.as_node_scene(),
        space,
        &mut || Ok(()),
    )
    .unwrap();
    let plan = pending.profile;
    let output = publish_space_edit(&input, conversion.target(), Some(conversion.source()));
    let profile = &output.output().profile;
    assert!(std::ptr::eq(
        output.output().nodes.as_ref(),
        input.as_node_scene().tables.nodes.as_ref()
    ));

    assert!(std::ptr::eq(
        profile.metadata.as_ref(),
        input.as_node_scene().tables.profile.metadata.as_ref()
    ));
    assert!(std::ptr::eq(
        profile.state.as_ref(),
        input.as_node_scene().tables.profile.state.as_ref()
    ));
    assert_metadata(profile, false, 1, 5);
    assert_valid_profile(output.output(), plan);
    let geometry = &output.output().geometry;
    assert_eq!(
        geometry.primitives()[0].indices(),
        Some(&[0, 2, 1, 0, 3, 2][..])
    );
    assert_eq!(geometry.primitives()[1].indices(), Some(&[0, 2, 1][..]));
    for (source, actual) in input
        .as_node_scene()
        .read_geometry()
        .attributes()
        .iter()
        .zip(geometry.attributes())
    {
        assert_eq!(source.semantic, actual.semantic);
        assert_eq!(source.domain, actual.domain);
        assert_eq!(source.source_origin, actual.source_origin);
    }
    drop(output);
    drop(input);
    drop(source_report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn declaration_only_conversion_shares_node_geometry_and_metadata_owners() {
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::space_conversion::{SpaceConversion, TargetSpace};
    let factory = test_factory();
    let account = test_account(&factory, 1_024);
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene_with_reservation(account, false, false, SceneGenerationId::reserve);
    let input = ValidatedScene::from_node_scene(scene);
    let conversion = SpaceConversion::try_new(
        &SceneSpace::UNKNOWN,
        TargetSpace::STANDARD,
        Some(TargetSpace::STANDARD),
    )
    .unwrap();
    let space = SceneSpacePlan::try_new(
        &input.as_node_scene().tables,
        conversion,
        &mut Control::default(),
    )
    .unwrap();
    let pending = BoundPendingNodeSceneEdit::try_space_conversion::<TestDimension>(
        input.as_node_scene(),
        space,
        &mut || Ok(()),
    )
    .unwrap();
    let plan = pending.profile;

    let output = publish_space_edit(&input, conversion.target(), Some(conversion.source()));
    let tables = output.output();
    assert!(std::ptr::eq(
        tables.nodes.as_ref(),
        input.as_node_scene().tables.nodes.as_ref()
    ));
    assert!(std::ptr::eq(
        tables.geometry.directory.as_ref(),
        input.as_node_scene().tables.geometry.directory.as_ref()
    ));
    assert!(std::ptr::eq(
        tables.geometry.fields.as_ref(),
        input.as_node_scene().tables.geometry.fields.as_ref()
    ));
    assert!(!std::ptr::eq(
        tables.spatial.as_ref(),
        input.as_node_scene().tables.spatial.as_ref()
    ));
    assert!(std::ptr::eq(
        tables.profile.metadata.as_ref(),
        input.as_node_scene().tables.profile.metadata.as_ref()
    ));
    assert!(std::ptr::eq(
        tables.profile.state.as_ref(),
        input.as_node_scene().tables.profile.state.as_ref()
    ));
    assert_eq!(tables.spatial.as_ref().space, SceneSpace::STANDARD_TARGET);
    assert_valid_profile(tables, plan);
    assert_eq!(
        input.as_node_scene().tables.spatial.as_ref().space,
        SceneSpace::UNKNOWN
    );
    drop(output);
    drop(input);
    drop(source_report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn space_conversion_preserves_actual_deformation_and_curve_values() {
    use crate::canonical_scene::store::construction::node_scene::tests::build_gltf_capability_scene_for_probe;
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::scene_space::{Axis, FrontFaceWinding, Handedness};
    use crate::space_conversion::{SpaceConversion, TargetSpace};

    let factory = test_factory();
    let account = test_account(&factory, 1_024);
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = build_gltf_capability_scene_for_probe(account, &AtomicU64::new(1_000));
    let input = ValidatedScene::from_node_scene(scene);
    let conversion = SpaceConversion::try_new(
        &SceneSpace::UNKNOWN,
        TargetSpace::try_new(
            Handedness::Right,
            Axis::PositiveY,
            Axis::NegativeZ,
            0.5,
            FrontFaceWinding::CounterClockwise,
        )
        .unwrap(),
        Some(TargetSpace::STANDARD),
    )
    .unwrap();
    let space = SceneSpacePlan::try_new(
        &input.as_node_scene().tables,
        conversion,
        &mut Control::default(),
    )
    .unwrap();
    assert!(space.deformation().changes_storage());
    assert!(space.animation().changes_storage());

    let pending = BoundPendingNodeSceneEdit::try_space_conversion::<TestDimension>(
        input.as_node_scene(),
        space,
        &mut || Ok(()),
    )
    .unwrap();
    let plan = pending.profile;
    // 1 skin + 2 bind matrices + 4 deltas + 8 xyz tuples;
    // 3 channels + 18 values + 4 in derivatives + 4 out derivatives.

    let output = publish_space_edit(&input, conversion.target(), Some(conversion.source()));
    let tables = output.output();
    assert!(!std::ptr::eq(
        tables.deformation.as_ref(),
        input.as_node_scene().read_deformation()
    ));
    assert!(!std::ptr::eq(
        tables.animation.as_ref(),
        input.as_node_scene().read_animation()
    ));
    assert_valid_profile(output.output(), plan);
    let deformation = tables.deformation.as_ref();
    assert_eq!(deformation.inverse_bind_matrices[1].cols[3][1], -2.0);
    assert_eq!(
        &deformation.morph_values[..9],
        &[0.0, 0.0, 0.0, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(deformation.morph_sparse_indices, [1, 2]);
    assert_eq!(
        &tables.animation.as_ref().values[..6],
        &[0.0, 0.0, 0.0, 2.0, 0.0, 0.0]
    );
    assert!(std::ptr::eq(
        tables.appearance.rows.as_ref(),
        input.as_node_scene().tables.appearance.rows.as_ref()
    ));
    assert!(std::ptr::eq(
        tables.appearance.payloads.as_ref(),
        input.as_node_scene().tables.appearance.payloads.as_ref()
    ));
    let validation_facts = ProfileValidationFacts::from(plan);
    drop(input);
    drop(source_report);
    assert_valid_profile(output.output(), validation_facts);
    drop(output);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn winding_and_declaration_edits_share_populated_deformation_and_animation_without_selection() {
    use crate::canonical_scene::store::construction::node_scene::tests::build_gltf_capability_scene_for_probe;
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::scene_space::{Axis, FrontFaceWinding, Handedness};
    use crate::space_conversion::{SpaceConversion, TargetSpace};

    for winding in [
        FrontFaceWinding::CounterClockwise,
        FrontFaceWinding::Clockwise,
    ] {
        let factory = test_factory();
        let account = test_account(&factory, 1_024);
        let NodeSceneSuccessParts {
            scene,
            report: source_report,
        } = build_gltf_capability_scene_for_probe(account, &AtomicU64::new(1_000));
        let input = ValidatedScene::from_node_scene(scene);
        let conversion = SpaceConversion::try_new(
            &SceneSpace::UNKNOWN,
            TargetSpace::try_new(
                Handedness::Right,
                Axis::PositiveY,
                Axis::NegativeZ,
                1.0,
                winding,
            )
            .unwrap(),
            Some(TargetSpace::STANDARD),
        )
        .unwrap();
        let space = SceneSpacePlan::try_new(
            &input.as_node_scene().tables,
            conversion,
            &mut Control::default(),
        )
        .unwrap();
        assert!(!space.deformation().changes_storage());
        assert!(!space.animation().changes_storage());
        let pending = BoundPendingNodeSceneEdit::try_space_conversion::<TestDimension>(
            input.as_node_scene(),
            space,
            &mut || Ok(()),
        )
        .unwrap();
        let plan = pending.profile;

        let output = publish_space_edit(&input, conversion.target(), Some(conversion.source()));
        let tables = output.output();
        assert!(std::ptr::eq(
            tables.deformation.as_ref(),
            input.as_node_scene().read_deformation()
        ));
        assert!(std::ptr::eq(
            tables.animation.as_ref(),
            input.as_node_scene().read_animation()
        ));
        assert!(std::ptr::eq(
            tables.nodes.as_ref(),
            input.as_node_scene().read_nodes()
        ));
        assert_valid_profile(tables, plan);
        drop(output);
        drop(input);
        drop(source_report);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn complete_space_plan_rejects_a_same_generation_sibling_before_profile_work() {
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::space_conversion::{SpaceConversion, TargetSpace};

    let factory = test_factory();
    let account = test_account(&factory, 1_024);
    let source = source_scene(account, &AtomicU64::new(1), false, false);
    let conversion = SpaceConversion::try_new(
        &SceneSpace::UNKNOWN,
        TargetSpace::STANDARD,
        Some(TargetSpace::STANDARD),
    )
    .unwrap();
    let sibling_plan =
        SceneSpacePlan::try_new(&source.scene.tables, conversion, &mut Control::default()).unwrap();
    let sibling_pending = BoundPendingNodeSceneEdit::try_space_conversion::<TestDimension>(
        &source.scene,
        sibling_plan,
        &mut || Ok(()),
    )
    .unwrap();
    let sibling = retain_controlled_edit(
        sibling_pending,
        OperationControl::default(),
        || {},
        || SceneGenerationId::reserve_from(&AtomicU64::new(1)),
    );
    let sibling_scene = sibling
        .completed
        .scene
        .as_ref()
        .expect("actual derived sibling");
    assert_eq!(source.scene.generation(), sibling_scene.generation());
    assert!(
        source
            .scene
            .lineage()
            .account()
            .is_same_account(sibling_scene.as_node_scene().lineage().account())
    );
    assert!(
        !source
            .scene
            .lineage()
            .is_same_publication(sibling_scene.as_node_scene().lineage())
    );
    let space =
        SceneSpacePlan::try_new(&source.scene.tables, conversion, &mut Control::default()).unwrap();
    let mut polls = 0;
    let result = BoundPendingNodeSceneEdit::try_space_conversion::<TestDimension>(
        sibling_scene.as_node_scene(),
        space,
        &mut || {
            polls += 1;
            Ok(())
        },
    );
    assert!(matches!(
        result,
        Err(super::super::plan::NodeSceneEditPlanError::InvalidSource { .. })
    ));
    assert_eq!(polls, 0);
    drop(source);
    drop(sibling);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn interrupted_space_graph_releases_rebuilt_owners_and_preserves_the_source_account() {
    use crate::canonical_scene::store::construction::node_scene::tests::build_gltf_capability_scene_for_probe;
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::scene_space::{Axis, FrontFaceWinding, Handedness};
    use crate::space_conversion::{SpaceConversion, TargetSpace};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct Stop {
        polls: Arc<AtomicUsize>,
        at: usize,
    }
    impl baozi_operation::CancellationSignal for Stop {
        fn is_cancelled(&self) -> bool {
            self.polls.fetch_add(1, Ordering::Relaxed) >= self.at
        }
    }

    let factory = test_factory();
    let account = test_account(&factory, 1_024);
    let source = build_gltf_capability_scene_for_probe(account, &AtomicU64::new(1));
    let conversion = SpaceConversion::try_new(
        &SceneSpace::UNKNOWN,
        TargetSpace::try_new(
            Handedness::Left,
            Axis::PositiveZ,
            Axis::PositiveY,
            0.5,
            FrontFaceWinding::CounterClockwise,
        )
        .unwrap(),
        Some(TargetSpace::STANDARD),
    )
    .unwrap();
    let baseline = source.scene.lineage().account().snapshot();
    let source_generation = source.scene.generation();
    let source_space = source.scene.tables.spatial.as_ref().space.clone();
    let run = |at| {
        let plan =
            SceneSpacePlan::try_new(&source.scene.tables, conversion, &mut Control::default())
                .unwrap();
        let pending = BoundPendingNodeSceneEdit::try_space_conversion::<TestDimension>(
            &source.scene,
            plan,
            &mut || Ok(()),
        )
        .unwrap();
        let polls = Arc::new(AtomicUsize::new(0));
        let result = retain_controlled_edit(
            pending,
            OperationControl::default().with_cancellation(Stop {
                polls: polls.clone(),
                at,
            }),
            || {},
            SceneGenerationId::reserve,
        );
        if at == usize::MAX {
            let output = result;
            assert!(
                output.completed.scene.is_some(),
                "the complete direct graph must fit its work"
            );
            assert!(!std::ptr::eq(
                output.output().deformation.as_ref(),
                source.scene.read_deformation()
            ));
            assert!(!std::ptr::eq(
                output.output().animation.as_ref(),
                source.scene.read_animation()
            ));
            drop(output);
        } else {
            assert_cancelled_edit(&result);
            drop(result);
        }
        assert_eq!(source.scene.generation(), source_generation);
        assert_eq!(source.scene.tables.spatial.as_ref().space, source_space);
        assert_eq!(
            source
                .scene
                .lineage()
                .account()
                .snapshot()
                .live_retained_allocations(),
            baseline.live_retained_allocations()
        );
        assert_eq!(
            source
                .scene
                .lineage()
                .account()
                .snapshot()
                .live_retained_bytes(),
            baseline.live_retained_bytes()
        );
        polls.load(Ordering::Relaxed)
    };
    let polls = run(usize::MAX);
    // Cancellation polls occur at retention checkpoints and bounded work intervals;
    // they are not one poll per charged scalar. Four distinct late checkpoints suffice here.
    assert!(
        polls > 8,
        "expected distinct retained checkpoints, got {polls}"
    );
    for at in [polls / 2, polls * 3 / 4, polls * 7 / 8, polls - 1] {
        run(at);
    }
    drop(source);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn spatial_conversion_preserves_camera_and_light_correspondence() {
    use crate::canonical_scene::store::construction::node_scene::edit::tests::build_populated_spatial_scene;
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::space_conversion::{SpaceConversion, TargetSpace};
    use crate::{Axis, FrontFaceWinding, Handedness, LocalAxes};

    let factory = test_factory();
    let account = test_account(&factory, 1_024);
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = build_populated_spatial_scene(account, &AtomicU64::new(1_000));
    let input = ValidatedScene::from_node_scene(scene);
    let conversion = SpaceConversion::try_new(
        &SceneSpace::STANDARD_TARGET,
        TargetSpace::try_new(
            Handedness::Left,
            Axis::PositiveZ,
            Axis::PositiveY,
            0.5,
            FrontFaceWinding::CounterClockwise,
        )
        .unwrap(),
        None,
    )
    .unwrap();
    let space = SceneSpacePlan::try_new(
        &input.as_node_scene().tables,
        conversion,
        &mut Control::default(),
    )
    .unwrap();
    let pending = BoundPendingNodeSceneEdit::try_space_conversion::<TestDimension>(
        input.as_node_scene(),
        space,
        &mut || Ok(()),
    )
    .unwrap();
    let plan = pending.profile;

    let output = publish_space_edit(&input, conversion.target(), Some(conversion.source()));
    let tables = output.output();
    assert_eq!(
        tables.nodes.as_ref().nodes.len(),
        input.as_node_scene().read_nodes().nodes.len()
    );
    for (before, after) in input
        .as_node_scene()
        .read_nodes()
        .nodes
        .iter()
        .zip(&tables.nodes.as_ref().nodes)
    {
        assert_eq!(before.children, after.children);
        assert_eq!(before.camera, after.camera);
        assert_eq!(before.light, after.light);
    }
    let axes = LocalAxes::try_new(Axis::NegativeX, Axis::PositiveZ, Axis::PositiveY).unwrap();
    assert_eq!(tables.spatial.as_ref().cameras[0].axes(), axes);
    assert_eq!(tables.spatial.as_ref().lights[0].axes(), axes);
    assert_eq!(
        tables.spatial.as_ref().lights[0].kind().range(),
        Some(100.0)
    );
    assert_eq!(
        tables.spatial.as_ref().lights[0].intensity().to_bits(),
        input.as_node_scene().tables.spatial.as_ref().lights[0]
            .intensity()
            .to_bits()
    );
    let expected = crate::AuthoredTransform::try_trs(
        crate::Vec3::new(-0.0, -0.0, 0.0),
        crate::Quat::from_xyzw(0.0, 0.0, -0.0, 1.0),
        crate::Vec3::new(1.0, 1.0, 1.0),
    )
    .unwrap();
    assert!(
        tables.nodes.as_ref().nodes[1]
            .transform
            .authored()
            .unwrap()
            .has_same_authored_bits(expected)
    );
    assert_valid_profile(output.output(), plan);
    let validation_facts = ProfileValidationFacts::from(plan);
    drop(input);
    drop(source_report);
    assert_valid_profile(output.output(), validation_facts);
    drop(output);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
