//! Regression coverage for typed edits against an actual retained, centrally validated source.

use crate::canonical_scene::store::production::CanonicalMetadataOwner;

#[path = "appearance_tests.rs"]
mod appearance_tests;
#[path = "normals_tests/source_metadata_tests.rs"]
mod source_metadata_tests;

use std::convert::Infallible;
use std::sync::atomic::AtomicU64;

use baozi_operation::{OperationControl, StoreRuntimeError};

use crate::attribute::{AttributeDomain, AttributeSemantic, CustomAttributeSemantic};
use crate::canonical_scene::store::construction::node_scene::edit::plan::BoundPendingNodeSceneEdit;
use crate::canonical_scene::store::construction::node_scene::tests::{
    single_trs_batch, successful_parts, test_limits,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneSuccessParts, NodeSceneTestTransaction, SceneStorage,
};
use crate::canonical_scene::store::construction::{
    SceneConstructionPhase, SceneConstructionUnit, TestDimension,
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

use super::super::tests::{direct_scene_edit_operation, publish_selected_edit, publish_space_edit};
use super::super::transaction::{
    SceneEditDirectCompletion, SceneEditRejection, SceneGeometryPlanScratch,
    SceneGeometryReplacement, SceneSpaceConversionEvidence,
};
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

fn source_scene_with_reservation(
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
            ProfileOwner::Attribute {
                primitive: 0,
                local: index,
            },
            &keys[0],
            ExtensionValueRef::String("normal α"),
        ));
    }
    if let Some(index) = tangent_index {
        metadata.push(MetadataAuthoringEntry::new(
            ProfileOwner::Attribute {
                primitive: 0,
                local: index,
            },
            &keys[1],
            ExtensionValueRef::Bytes {
                media_type: &media_type,
                payload: &removed_payload,
            },
        ));
    }
    metadata.push(MetadataAuthoringEntry::new(
        ProfileOwner::Attribute {
            primitive: 0,
            local: texcoord_index,
        },
        &keys[2],
        ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&METADATA_SCALARS)),
    ));
    metadata.push(MetadataAuthoringEntry::new(
        ProfileOwner::Attribute {
            primitive: 1,
            local: 1,
        },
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
    let draft =
        NodeSceneTestTransaction::try_new(test_limits(), input, SceneValidationLimits::default())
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
) -> ProfileValidationFacts {
    let geometry = GeometrySelectionPlan::try_new(
        input.read_geometry(),
        edits,
        SceneGeometryPlanScratch::for_test(mappings),
        &mut Control::default(),
    )
    .unwrap();
    ProfileValidationFacts::from(
        BoundPendingNodeSceneEdit::try_selected_geometry::<TestDimension>(
            input,
            geometry,
            &mut || Ok(()),
        )
        .unwrap()
        .profile,
    )
}

/// Owns terminal facts from the exact mutable Scene transaction, never a replacement Scene.
struct RetainedEdit {
    completed: SceneEditDirectCompletion<SceneSpaceConversionEvidence>,
    rejection: Option<SceneEditRejection<TestDimension>>,
}

fn retain_controlled_space(
    input: &mut ValidatedScene,
    conversion: crate::space_conversion::SpaceConversion,
    control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
    before_build: impl FnOnce(),
) -> RetainedEdit {
    use crate::canonical_scene::store::construction::final_progress;
    let (mut operation, _, _) = direct_scene_edit_operation(input, control);
    before_build();
    let built = operation.build_space(
        conversion.target(),
        Some(conversion.source()),
        SceneValidationLimits::default(),
    );
    match built {
        Ok(Some(candidate)) => RetainedEdit {
            completed: operation
                .complete_space(candidate, final_progress())
                .unwrap(),
            rejection: None,
        },
        Ok(None) => panic!("the controlled fixture must request a changed Scene"),
        Err(cause) => {
            let completed = operation
                .finish_without_output(Some(cause.stable_code()), final_progress())
                .unwrap();
            RetainedEdit {
                completed: SceneEditDirectCompletion {
                    evidence: None,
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
    assert!(result.completed.evidence.is_none());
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
            SceneEditRejection::Runtime(StoreRuntimeError::Control(ControlCause::Cancelled {
                origin: CancellationOrigin::Signal
            }))
        ));
    }
    let work = result
        .completed
        .snapshot
        .as_ref()
        .dimension(TestDimension::Work as usize)
        .unwrap();
    assert!(work.attempted() >= work.consumed());
}

fn space_profile_facts(
    input: &SceneStorage,
    conversion: crate::space_conversion::SpaceConversion,
) -> ProfileValidationFacts {
    let space = crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan::try_new(
        &input.tables,
        conversion,
        &mut Control::default(),
    )
    .unwrap();
    ProfileValidationFacts::from(
        BoundPendingNodeSceneEdit::try_space_conversion::<TestDimension>(input, space, &mut || {
            Ok(())
        })
        .unwrap()
        .profile,
    )
}

fn scene_tables(input: &ValidatedScene) -> &SceneTables {
    &input.as_node_scene().tables
}

fn numeric_payload_bits(input: &ValidatedScene) -> Vec<u64> {
    let tables = scene_tables(input);
    let mut bits = Vec::new();
    for attribute in tables
        .geometry
        .primitives()
        .iter()
        .flat_map(|primitive| primitive.attributes())
    {
        match attribute.payload.as_ref() {
            StoredAttributePayload::DenseF32(values) => {
                bits.extend(values.iter().map(|v| u64::from(v.to_bits())))
            }
            StoredAttributePayload::DenseF64(values) => {
                bits.extend(values.iter().map(|v| v.to_bits()))
            }
            StoredAttributePayload::DenseU32(values) => {
                bits.extend(values.iter().copied().map(u64::from))
            }
            StoredAttributePayload::DenseI32(values) => {
                bits.extend(values.iter().map(|v| u64::from(*v as u32)))
            }
            StoredAttributePayload::SparseF32 {
                indices,
                values,
                default,
            } => {
                bits.extend(indices.iter().copied().map(u64::from));
                bits.extend(
                    values
                        .iter()
                        .chain(default.iter())
                        .map(|v| u64::from(v.to_bits())),
                );
            }
            StoredAttributePayload::SparseF64 {
                indices,
                values,
                default,
            } => {
                bits.extend(indices.iter().copied().map(u64::from));
                bits.extend(values.iter().chain(default.iter()).map(|v| v.to_bits()));
            }
            StoredAttributePayload::SparseU32 {
                indices,
                values,
                default,
            } => {
                bits.extend(
                    indices
                        .iter()
                        .chain(values)
                        .chain(default)
                        .copied()
                        .map(u64::from),
                );
            }
            StoredAttributePayload::SparseI32 {
                indices,
                values,
                default,
            } => {
                bits.extend(indices.iter().copied().map(u64::from));
                bits.extend(values.iter().chain(default).map(|v| u64::from(*v as u32)));
            }
        }
    }
    for primitive in tables.geometry.primitives() {
        if let Some(indices) = primitive.indices() {
            bits.extend(indices.iter().copied().map(u64::from));
        }
    }
    bits.extend(deformation_animation_bits(input));
    bits
}

fn deformation_animation_bits(input: &ValidatedScene) -> Vec<u64> {
    let tables = scene_tables(input);
    let mut bits = Vec::new();
    let deformation = tables.deformation.as_ref();
    for matrix in &deformation.inverse_bind_matrices {
        bits.extend(matrix.cols.iter().flatten().map(|v| u64::from(v.to_bits())));
    }
    for values in [
        &deformation.influence_weights,
        &deformation.morph_weights,
        &deformation.morph_values,
    ] {
        bits.extend(values.iter().map(|v| u64::from(v.to_bits())));
    }
    let animation = tables.animation.as_ref();
    bits.extend(animation.times.iter().map(|v| v.to_bits()));
    for values in [
        &animation.values,
        &animation.in_tangents,
        &animation.out_tangents,
    ] {
        bits.extend(values.iter().map(|v| u64::from(v.to_bits())));
    }
    bits
}

fn metadata_backing(profile: &ProfileStorage) -> [usize; 3] {
    let payload = profile.metadata.as_ref();
    [
        payload.text.as_ptr() as usize,
        payload.bytes.as_ptr() as usize,
        payload.f64s.as_ptr() as usize,
    ]
}

#[derive(Clone, Copy)]
struct ProfileValidationFacts {
    output_layout: crate::canonical_scene::store::production::ProfileOwnerLayout,
    rewrites_payloads: bool,
}
impl From<NodeSceneEditProfilePlan<'_>> for ProfileValidationFacts {
    fn from(plan: NodeSceneEditProfilePlan<'_>) -> Self {
        Self {
            output_layout: plan.output_layout,
            rewrites_payloads: plan
                .rewrite
                .is_some_and(|rewrite| rewrite.metadata.rewrites_payloads()),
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
        tables.profile.state.as_ref().validate_metadata_relations(
            &mut control,
            layout,
            tables.profile.sources.as_ref().sources.len(),
            |primitive, local| tables
                .geometry
                .primitive_attributes(primitive as usize)
                .is_some_and(|attributes| attributes.get(local as usize).is_some()),
        ),
        Ok(Ok(true))
    );
    assert_eq!(
        control.0,
        u64::try_from(tables.profile.state.as_ref().metadata_entries.len()).unwrap()
    );
}

fn origin(tables: &SceneTables, owner: CanonicalProfileOwner) -> Option<u32> {
    if let CanonicalProfileOwner::Attribute { primitive, local } = owner {
        return tables
            .geometry
            .primitive_attributes(primitive as usize)?
            .get(local as usize)?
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
        CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
            primitive: 0,
            local: uv_owner
        })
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
        CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
            primitive: 1,
            local: second_owner
        })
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
            CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Attribute {
                primitive: 0,
                local: 1
            })
        );
        let StoredMetadataValue::String(value) = entry.value else {
            panic!("normal metadata type");
        };
        assert_eq!(value.get_str(&pools.text), Some("normal α"));
    }
}

#[test]
fn selected_metadata_membership_checks_generated_and_unchanged_local_fields() {
    let NodeSceneSuccessParts { scene, .. } =
        source_scene_with_reservation(true, true, SceneGenerationId::reserve);
    let input = ValidatedScene::from_node_scene(scene);
    let primitive = input
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let mut replacement = SceneGeometryReplacement::new(primitive);
    replacement.normals = Some(VectorValues::F32(&GENERATED_NORMALS));
    replacement.remove_tangents = true;
    let edits = [replacement];
    let mut mappings = Vec::with_capacity(1);
    let geometry = GeometrySelectionPlan::try_new(
        input.as_node_scene().read_geometry(),
        &edits,
        SceneGeometryPlanScratch::for_test(&mut mappings),
        &mut Control::default(),
    )
    .unwrap();
    let targets = super::ProfileEditTargets::Selection(geometry);
    assert!(targets.contains_output_attribute(0, 1));
    assert!(targets.contains_output_attribute(0, 4));
    assert!(!targets.contains_output_attribute(0, 5));
    assert!(targets.contains_output_attribute(1, 0));
    assert!(targets.contains_output_attribute(1, 1));
    assert!(!targets.contains_output_attribute(1, 2));
    assert!(!targets.contains_output_attribute(2, 0));
    assert_eq!(geometry.output_attribute(1, 1), Some(1));
    assert_eq!(geometry.output_attribute(1, 2), None);

    struct DenyComparison {
        completed: u64,
        deny_at: u64,
    }
    impl TypedStorageBuildControl for DenyComparison {
        type Error = u64;

        fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
            if self.completed == self.deny_at {
                return Err(self.deny_at);
            }
            let output = action();
            self.completed += 1;
            Ok(output)
        }

        fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
            self.run_unit(action)
        }
    }
    let entries = &input
        .as_node_scene()
        .tables
        .profile
        .state
        .as_ref()
        .metadata_entries;
    let mut counted = Control::default();
    assert!(
        targets
            .changes_attribute_metadata(entries, &mut counted)
            .unwrap()
    );
    assert!(counted.0 > 0);
    for deny_at in 0..counted.0 {
        let mut control = DenyComparison {
            completed: 0,
            deny_at,
        };
        assert!(matches!(
            targets.changes_attribute_metadata(entries, &mut control),
            Err(crate::canonical_scene::store::typed_storage::build::TypedStorageBuildError::Control(cause))
                if cause == deny_at
        ));
        assert_eq!(control.completed, deny_at);
    }
}

#[test]
fn smooth_replacement_clears_generated_origins_and_compacts_removed_tangent_metadata() {
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene_with_reservation(true, true, SceneGenerationId::reserve);
    let mut input = ValidatedScene::from_node_scene(scene);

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

    assert!(plan.rewrites_payloads);
    let entries_before = scene_tables(&input)
        .profile
        .state
        .as_ref()
        .metadata_entries
        .as_ptr();
    let metadata_before = metadata_backing(&scene_tables(&input).profile);
    let output = publish_selected_edit(&mut input, &edits);
    let profile = &scene_tables(&input).profile;

    assert_ne!(
        scene_tables(&input)
            .profile
            .state
            .as_ref()
            .metadata_entries
            .as_ptr(),
        entries_before
    );
    assert_eq!(profile.state.as_ref().metadata_entries.len(), 3);

    assert_valid_profile(scene_tables(&input), plan);
    assert_metadata(profile, true, 2, 1);
    assert_eq!(
        origin(
            scene_tables(&input),
            CanonicalProfileOwner::Attribute {
                primitive: 0,
                local: 1
            }
        ),
        None
    );
    assert_eq!(
        origin(
            scene_tables(&input),
            CanonicalProfileOwner::Attribute {
                primitive: 0,
                local: 2
            }
        ),
        Some(0)
    );
    assert_eq!(
        origin(
            scene_tables(&input),
            CanonicalProfileOwner::Attribute {
                primitive: 1,
                local: 1
            }
        ),
        Some(0)
    );
    assert_eq!(profile.metadata.as_ref().bytes, SECOND_PAYLOAD);
    assert_ne!(
        metadata_backing(&scene_tables(&input).profile),
        metadata_before
    );

    let output_geometry = &scene_tables(&input).geometry;
    let StoredAttributePayload::DenseF32(values) = output_geometry.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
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

    let validation_facts = plan;
    drop(source_report);
    assert_valid_profile(scene_tables(&input), validation_facts);
    assert_metadata(&scene_tables(&input).profile, true, 2, 1);
    drop(output);
}

#[test]
fn adding_smooth_normals_keeps_other_primitive_owners_and_metadata_payloads() {
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene_with_reservation(false, false, SceneGenerationId::reserve);
    let mut input = ValidatedScene::from_node_scene(scene);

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

    assert!(!plan.rewrites_payloads);
    let entries_before = scene_tables(&input)
        .profile
        .state
        .as_ref()
        .metadata_entries
        .as_ptr();
    let metadata_before = metadata_backing(&scene_tables(&input).profile);
    let unchanged_primitive = std::ptr::from_ref(&scene_tables(&input).geometry.primitives()[1]);
    let output = publish_selected_edit(&mut input, &edits);
    let profile = &scene_tables(&input).profile;

    assert_ne!(
        scene_tables(&input)
            .profile
            .state
            .as_ref()
            .metadata_entries
            .as_ptr(),
        entries_before
    );
    assert_eq!(profile.state.as_ref().metadata_entries.len(), 2);

    assert_valid_profile(scene_tables(&input), plan);
    assert_metadata(profile, false, 2, 1);
    assert_eq!(
        origin(
            scene_tables(&input),
            CanonicalProfileOwner::Attribute {
                primitive: 0,
                local: 1
            }
        ),
        None
    );
    assert_eq!(
        origin(
            scene_tables(&input),
            CanonicalProfileOwner::Attribute {
                primitive: 0,
                local: 2
            }
        ),
        Some(0)
    );
    assert_eq!(
        origin(
            scene_tables(&input),
            CanonicalProfileOwner::Attribute {
                primitive: 1,
                local: 1
            }
        ),
        Some(0)
    );
    assert_eq!(
        metadata_backing(&scene_tables(&input).profile),
        metadata_before
    );

    assert_eq!(
        std::ptr::from_ref(&scene_tables(&input).geometry.primitives()[1]),
        unchanged_primitive
    );
    let output_geometry = &scene_tables(&input).geometry;
    let StoredAttributePayload::DenseF32(values) = output_geometry.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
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

    let validation_facts = plan;
    drop(source_report);
    assert_valid_profile(scene_tables(&input), validation_facts);
    assert_metadata(&scene_tables(&input).profile, false, 2, 1);
    drop(output);
}

#[test]
fn flat_replacement_preserves_unrelated_declarations_and_metadata() {
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene_with_reservation(true, false, SceneGenerationId::reserve);
    let mut input = ValidatedScene::from_node_scene(scene);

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

    let metadata_before = metadata_backing(&scene_tables(&input).profile);
    let output = publish_selected_edit(&mut input, &edits);
    let profile = &scene_tables(&input).profile;

    assert_valid_profile(scene_tables(&input), plan);
    assert_metadata(profile, true, 2, 1);
    assert_eq!(
        origin(
            scene_tables(&input),
            CanonicalProfileOwner::Attribute {
                primitive: 0,
                local: 1
            }
        ),
        None
    );
    assert_eq!(
        origin(
            scene_tables(&input),
            CanonicalProfileOwner::Attribute {
                primitive: 0,
                local: 2
            }
        ),
        Some(0)
    );
    assert_eq!(
        origin(
            scene_tables(&input),
            CanonicalProfileOwner::Attribute {
                primitive: 1,
                local: 1
            }
        ),
        Some(0)
    );

    assert_eq!(
        metadata_backing(&scene_tables(&input).profile),
        metadata_before
    );
    let output_geometry = &scene_tables(&input).geometry;
    let StoredAttributePayload::DenseF32(values) = output_geometry.primitives()[0]
        .attributes()
        .get(1)
        .unwrap()
        .payload
        .as_ref()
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

    let validation_facts = plan;
    drop(source_report);
    assert_valid_profile(scene_tables(&input), validation_facts);
    assert_metadata(&scene_tables(&input).profile, true, 2, 1);
    drop(output);
}

#[test]
fn space_attribute_preflight_controls_empty_primitive_runs() {
    use crate::canonical_scene::store::typed_storage::edit::space_geometry::{
        GeometrySpacePlan, GeometrySpacePlanError,
    };
    use crate::scene_space::{Axis, FrontFaceWinding, Handedness};
    use crate::space_conversion::{SpaceConversion, TargetSpace};

    struct RejectBefore {
        completed: u64,
        stop: u64,
    }
    impl TypedStorageBuildControl for RejectBefore {
        type Error = u64;
        fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
            if self.completed == self.stop {
                return Err(self.stop);
            }
            self.completed += 1;
            Ok(action())
        }
        fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
            self.run_unit(action)
        }
    }

    const EMPTY_COUNT: usize = 513;
    for with_position in [false, true] {
        let mut primitives = vec![
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, 0),
            );
            EMPTY_COUNT
        ];
        let attributes = [GeometryAttributeAuthoring::f64(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &[-0.0, 1.0, 2.0],
        )];
        if with_position {
            primitives.push(GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(0, 1),
            ));
        }
        let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
            0,
            primitives.len() as u32,
        ))];
        let geometry = GeometryAuthoringBatch::new(
            &meshes,
            &primitives,
            &attributes[..usize::from(with_position)],
            &[],
        );
        let input = SceneAuthoringBatch::new(
            SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
            single_trs_batch(),
            AppearanceAuthoringBatch::empty(),
            geometry,
            DeformationAuthoringBatch::empty(),
            AnimationAuthoringBatch::empty(),
            ProfileAuthoringBatch::new(&[], &[], MetadataAuthoringBatch::empty()),
        );
        let parts = successful_parts(
            NodeSceneTestTransaction::try_new(
                test_limits(),
                input,
                SceneValidationLimits::default(),
            )
            .unwrap()
            .finish_draft()
            .unwrap()
            .complete_with_generation_source_for_test(SceneGenerationId::reserve)
            .unwrap(),
        );
        let scene = ValidatedScene::from_node_scene(parts.scene);
        let generation = scene.generation();
        let source = scene.as_node_scene().read_geometry();
        let first_owner = source.primitives().owner(0).unwrap().as_ref() as *const _;
        let values = numeric_payload_bits(&scene);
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
        let mut completed = Control::default();
        GeometrySpacePlan::try_new(source, conversion, &mut completed).unwrap();
        if !with_position {
            assert_eq!(completed.0, (2 * EMPTY_COUNT) as u64);
        }
        for offset in [0, 256, 512] {
            let stop = (primitives.len() + offset) as u64;
            let mut control = RejectBefore { completed: 0, stop };
            assert!(matches!(
                GeometrySpacePlan::try_new(source, conversion, &mut control),
                Err(GeometrySpacePlanError::Control(actual)) if actual == stop
            ));
            assert_eq!(control.completed, stop);
            assert_eq!(scene.generation(), generation);
            assert_eq!(numeric_payload_bits(&scene), values);
            assert_eq!(
                source.primitives().owner(0).unwrap().as_ref() as *const _,
                first_owner
            );
        }
    }
}

#[test]
fn winding_conversion_keeps_direct_declarations_and_owner_indices() {
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::scene_space::{Axis, FrontFaceWinding, Handedness};
    use crate::space_conversion::{SpaceConversion, TargetSpace};
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene_with_reservation(false, false, SceneGenerationId::reserve);
    let mut input = ValidatedScene::from_node_scene(scene);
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
    let plan = ProfileValidationFacts::from(pending.profile);
    let entries_before = scene_tables(&input)
        .profile
        .state
        .as_ref()
        .metadata_entries
        .as_ptr();
    let metadata_before = metadata_backing(&scene_tables(&input).profile);
    let nodes_before = scene_tables(&input).nodes.as_ref().nodes.as_ptr();
    let declarations_before: Vec<_> = input
        .as_node_scene()
        .read_geometry()
        .primitives()
        .iter()
        .flat_map(|primitive| primitive.attributes())
        .map(|attribute| {
            (
                attribute.semantic,
                attribute.domain,
                attribute.source_origin,
            )
        })
        .collect();
    let output = publish_space_edit(&mut input, conversion.target(), Some(conversion.source()));
    let profile = &scene_tables(&input).profile;
    assert_eq!(
        scene_tables(&input).nodes.as_ref().nodes.as_ptr(),
        nodes_before
    );

    assert_eq!(
        metadata_backing(&scene_tables(&input).profile),
        metadata_before
    );
    assert_eq!(
        scene_tables(&input)
            .profile
            .state
            .as_ref()
            .metadata_entries
            .as_ptr(),
        entries_before
    );
    assert_metadata(profile, false, 1, 1);
    assert_valid_profile(scene_tables(&input), plan);
    let geometry = &scene_tables(&input).geometry;
    assert_eq!(
        geometry.primitives()[0].indices(),
        Some(&[0, 2, 1, 0, 3, 2][..])
    );
    assert_eq!(geometry.primitives()[1].indices(), Some(&[0, 2, 1][..]));
    let declarations_after: Vec<_> = geometry
        .primitives()
        .iter()
        .flat_map(|primitive| primitive.attributes())
        .map(|attribute| {
            (
                attribute.semantic,
                attribute.domain,
                attribute.source_origin,
            )
        })
        .collect();
    assert_eq!(declarations_after, declarations_before);
    drop(output);
    drop(source_report);
}

#[test]
fn declaration_only_conversion_preserves_node_geometry_and_metadata_backing() {
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::space_conversion::{SpaceConversion, TargetSpace};
    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = source_scene_with_reservation(false, false, SceneGenerationId::reserve);
    let mut input = ValidatedScene::from_node_scene(scene);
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
    let plan = ProfileValidationFacts::from(pending.profile);

    let directory_before = scene_tables(&input).geometry.logical_meshes().as_ptr();
    let entries_before = scene_tables(&input)
        .profile
        .state
        .as_ref()
        .metadata_entries
        .as_ptr();
    let fields_before: Vec<_> = scene_tables(&input)
        .geometry
        .primitives()
        .iter()
        .map(|primitive| primitive.field_backings())
        .collect();
    let generation_before = input.generation();
    let metadata_before = metadata_backing(&scene_tables(&input).profile);
    let nodes_before = scene_tables(&input).nodes.as_ref().nodes.as_ptr();
    let output = publish_space_edit(&mut input, conversion.target(), Some(conversion.source()));
    let tables = scene_tables(&input);
    assert_eq!(
        scene_tables(&input).nodes.as_ref().nodes.as_ptr(),
        nodes_before
    );
    assert_eq!(
        scene_tables(&input).geometry.logical_meshes().as_ptr(),
        directory_before
    );
    assert_eq!(
        scene_tables(&input)
            .geometry
            .primitives()
            .iter()
            .map(|primitive| primitive.field_backings())
            .collect::<Vec<_>>(),
        fields_before
    );
    assert_ne!(input.generation(), generation_before);
    assert_eq!(
        metadata_backing(&scene_tables(&input).profile),
        metadata_before
    );
    assert_eq!(
        scene_tables(&input)
            .profile
            .state
            .as_ref()
            .metadata_entries
            .as_ptr(),
        entries_before
    );
    assert_eq!(tables.spatial.as_ref().space, SceneSpace::STANDARD_TARGET);
    assert_valid_profile(tables, plan);
    assert_eq!(
        scene_tables(&input).spatial.as_ref().space,
        SceneSpace::STANDARD_TARGET
    );
    drop(output);
    drop(source_report);
}

#[test]
fn space_conversion_preserves_actual_deformation_and_curve_values() {
    use crate::canonical_scene::store::construction::node_scene::tests::build_gltf_capability_scene_for_probe;
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::scene_space::{Axis, FrontFaceWinding, Handedness};
    use crate::space_conversion::{SpaceConversion, TargetSpace};

    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = build_gltf_capability_scene_for_probe(&AtomicU64::new(1_000));
    let mut input = ValidatedScene::from_node_scene(scene);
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
    let plan = ProfileValidationFacts::from(pending.profile);
    // 1 skin + 2 bind matrices + 4 deltas + 8 xyz tuples;
    // 3 channels + 18 values + 4 in derivatives + 4 out derivatives.

    let animation_before = scene_tables(&input).animation.as_ref().values.as_ptr();
    let appearance_payloads_before = scene_tables(&input)
        .appearance
        .payloads
        .as_ref()
        .image_bytes
        .as_ptr();
    let appearance_rows_before = scene_tables(&input)
        .appearance
        .rows
        .as_ref()
        .materials
        .as_ptr();
    let deformation_before = scene_tables(&input)
        .deformation
        .as_ref()
        .morph_values
        .as_ptr();
    let output = publish_space_edit(&mut input, conversion.target(), Some(conversion.source()));
    let tables = scene_tables(&input);
    assert_ne!(
        scene_tables(&input)
            .deformation
            .as_ref()
            .morph_values
            .as_ptr(),
        deformation_before
    );
    assert_ne!(
        scene_tables(&input).animation.as_ref().values.as_ptr(),
        animation_before
    );
    assert_valid_profile(scene_tables(&input), plan);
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
    assert_eq!(
        scene_tables(&input)
            .appearance
            .rows
            .as_ref()
            .materials
            .as_ptr(),
        appearance_rows_before
    );
    assert_eq!(
        scene_tables(&input)
            .appearance
            .payloads
            .as_ref()
            .image_bytes
            .as_ptr(),
        appearance_payloads_before
    );
    let validation_facts = plan;
    drop(source_report);
    assert_valid_profile(scene_tables(&input), validation_facts);
    drop(output);
}

#[test]
fn winding_and_declaration_edits_preserve_populated_deformation_and_animation_without_selection() {
    use crate::canonical_scene::store::construction::node_scene::tests::build_gltf_capability_scene_for_probe;
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::scene_space::{Axis, FrontFaceWinding, Handedness};
    use crate::space_conversion::{SpaceConversion, TargetSpace};

    for winding in [
        FrontFaceWinding::CounterClockwise,
        FrontFaceWinding::Clockwise,
    ] {
        let NodeSceneSuccessParts {
            scene,
            report: source_report,
        } = build_gltf_capability_scene_for_probe(&AtomicU64::new(1_000));
        let mut input = ValidatedScene::from_node_scene(scene);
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
        let plan = ProfileValidationFacts::from(pending.profile);

        let numeric_before = numeric_payload_bits(&input);
        let deformation_animation_before = deformation_animation_bits(&input);
        let animation_before = scene_tables(&input).animation.as_ref().values.as_ptr();
        let deformation_before = scene_tables(&input)
            .deformation
            .as_ref()
            .morph_values
            .as_ptr();
        let nodes_before = scene_tables(&input).nodes.as_ref().nodes.as_ptr();
        let output = publish_space_edit(&mut input, conversion.target(), Some(conversion.source()));
        let tables = scene_tables(&input);
        assert_eq!(
            scene_tables(&input)
                .deformation
                .as_ref()
                .morph_values
                .as_ptr(),
            deformation_before
        );
        assert_eq!(
            scene_tables(&input).animation.as_ref().values.as_ptr(),
            animation_before
        );
        assert_eq!(
            scene_tables(&input).nodes.as_ref().nodes.as_ptr(),
            nodes_before
        );
        assert_eq!(
            deformation_animation_bits(&input),
            deformation_animation_before
        );
        if winding == FrontFaceWinding::CounterClockwise {
            assert_eq!(numeric_payload_bits(&input), numeric_before);
        }
        assert_valid_profile(tables, plan);
        drop(output);
        drop(source_report);
    }
}

#[test]
fn interrupted_space_graph_releases_rebuilt_owners_and_preserves_the_source_account() {
    use crate::canonical_scene::store::construction::node_scene::tests::build_gltf_capability_scene_for_probe;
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
    let run = |at| {
        let source = build_gltf_capability_scene_for_probe(&AtomicU64::new(1));
        let mut input = ValidatedScene::from_node_scene(source.scene);
        let generation = input.generation();
        let space = scene_tables(&input).spatial.as_ref().space.clone();
        let bits = numeric_payload_bits(&input);
        let authored: Vec<_> = input
            .as_node_scene()
            .read_nodes()
            .nodes
            .iter()
            .map(|node| node.transform.authored())
            .collect();
        let backing = [
            scene_tables(&input)
                .deformation
                .as_ref()
                .morph_values
                .as_ptr() as usize,
            scene_tables(&input).animation.as_ref().values.as_ptr() as usize,
        ];
        let metadata = metadata_backing(&scene_tables(&input).profile);
        let polls = Arc::new(AtomicUsize::new(0));
        let result = retain_controlled_space(
            &mut input,
            conversion,
            OperationControl::default().with_cancellation(Stop {
                polls: Arc::clone(&polls),
                at,
            }),
            || {},
        );
        if at == usize::MAX {
            assert!(result.completed.evidence.is_some());
            assert_ne!(input.generation(), generation);
            assert_ne!(numeric_payload_bits(&input), bits);
            assert_ne!(
                scene_tables(&input)
                    .deformation
                    .as_ref()
                    .morph_values
                    .as_ptr() as usize,
                backing[0]
            );
            assert_ne!(
                scene_tables(&input).animation.as_ref().values.as_ptr() as usize,
                backing[1]
            );
        } else {
            assert_cancelled_edit(&result);
            assert_eq!(input.generation(), generation);
            assert_eq!(scene_tables(&input).spatial.as_ref().space, space);
            assert_eq!(numeric_payload_bits(&input), bits);
            assert_eq!(
                scene_tables(&input)
                    .deformation
                    .as_ref()
                    .morph_values
                    .as_ptr() as usize,
                backing[0]
            );
            assert_eq!(
                scene_tables(&input).animation.as_ref().values.as_ptr() as usize,
                backing[1]
            );
            assert_eq!(metadata_backing(&scene_tables(&input).profile), metadata);
            for (before, after) in authored
                .iter()
                .zip(&input.as_node_scene().read_nodes().nodes)
            {
                match (*before, after.transform.authored()) {
                    (Some(before), Some(after)) => assert!(after.has_same_authored_bits(before)),
                    (None, None) => {}
                    _ => panic!("cancellation changed authored node presence"),
                }
            }
        }
        drop(result);
        polls.load(Ordering::Relaxed)
    };
    let polls = run(usize::MAX);
    assert!(
        polls > 8,
        "expected bounded construction checkpoints, got {polls}"
    );
    for at in [polls / 2, polls * 3 / 4, polls * 7 / 8, polls - 1] {
        run(at);
    }
}

#[test]
fn spatial_conversion_preserves_camera_and_light_correspondence() {
    use crate::canonical_scene::store::construction::node_scene::edit::tests::build_populated_spatial_scene;
    use crate::canonical_scene::store::typed_storage::edit::space::SceneSpacePlan;
    use crate::space_conversion::{SpaceConversion, TargetSpace};
    use crate::{Axis, FrontFaceWinding, Handedness, LocalAxes};

    let NodeSceneSuccessParts {
        scene,
        report: source_report,
    } = build_populated_spatial_scene(&AtomicU64::new(1_000));
    let mut input = ValidatedScene::from_node_scene(scene);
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
    let plan = ProfileValidationFacts::from(pending.profile);

    let node_correspondence: Vec<_> = input
        .as_node_scene()
        .read_nodes()
        .nodes
        .iter()
        .map(|node| (node.children, node.camera, node.light))
        .collect();
    let light_intensity = scene_tables(&input).spatial.as_ref().lights[0]
        .intensity()
        .to_bits();
    let output = publish_space_edit(&mut input, conversion.target(), Some(conversion.source()));
    let tables = scene_tables(&input);
    assert_eq!(
        tables
            .nodes
            .as_ref()
            .nodes
            .iter()
            .map(|node| (node.children, node.camera, node.light))
            .collect::<Vec<_>>(),
        node_correspondence
    );
    let axes = LocalAxes::try_new(Axis::NegativeX, Axis::PositiveZ, Axis::PositiveY).unwrap();
    assert_eq!(tables.spatial.as_ref().cameras[0].axes(), axes);
    assert_eq!(tables.spatial.as_ref().lights[0].axes(), axes);
    assert_eq!(
        tables.spatial.as_ref().lights[0].kind().range(),
        Some(100.0)
    );
    assert_eq!(
        tables.spatial.as_ref().lights[0].intensity().to_bits(),
        light_intensity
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
    assert_valid_profile(scene_tables(&input), plan);
    let validation_facts = plan;
    drop(source_report);
    assert_valid_profile(scene_tables(&input), validation_facts);
    drop(output);
}
