use crate::canonical_scene::store::production::CanonicalMetadataOwner;
use std::sync::atomic::AtomicU64;

use baozi_operation::{PhysicalStorageAccount, PhysicalStorageAccountSnapshot, StoreRuntimeError};

use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::construction::node_scene::semantic::geometry::{
    NodeSceneGeometryAttributePayload, NodeSceneGeometryAttributeSemantic,
    NodeSceneGeometryTangentBasis, NodeSceneGeometryTangentEncoding,
};
use crate::canonical_scene::store::construction::node_scene::semantic::{
    NodeSceneProfileMetadataValue, NodeSceneProfileProvenanceKind,
    NodeSceneProfileResourceStability, NodeSceneProfileStep, NodeSceneSemanticError,
};
use crate::canonical_scene::store::construction::node_scene::snapshot::{
    NodeSceneSnapshot, NodeSceneSnapshotLimits,
};
use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneConstructionRejection, NodeSceneConstructionTerminal, NodeSceneDraftBuild,
    NodeSceneSuccessParts, NodeSceneTestTransaction, SceneDirectCompletion, SceneStorage,
};
use crate::canonical_scene::store::construction::{SceneConstructionError, TestDimension};
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AuthoringRange, CameraLocalId,
    CanonicalProfileOwner, DeformationAuthoringBatch, GeometryAttributeAuthoring,
    GeometryAuthoringBatch, GeometryLogicalMeshAuthoring, GeometryPrimitiveAuthoring,
    GeometryTopologyAuthoring, LightLocalId, LogicalMorphAuthoring, MetadataAuthoringBatch,
    MetadataAuthoringEntry, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId,
    OwnerProvenanceAuthoring, Presence, PrimitiveDeformationAuthoring, ProfileAuthoringFailure,
    ProfileAuthoringLimit, ProfileAuthoringSemanticError, ProfileOwner, ProvenanceLocalId,
    ProvenanceNodeAuthoring, ResourceIdentityLocalId, SceneAuthoringBatch, SessionOpaqueReason,
    SourceIdentityAuthoring, SourceIdentityLocalId, SpatialAuthoringBatch, SpatialAuthoringFailure,
    SpatialAuthoringSemanticError,
};
use crate::entity::{
    AuthoredTransform, CameraProjection, LightDefinition, LightEmission, LightKind,
};
use crate::extension::{ExtensionMediaType, ExtensionSchemaId, ExtensionValueRef};
use crate::identity::SceneGenerationId;
use crate::math::Color;
use crate::namespaced::NamespacedName;
use crate::provenance::SourceObjectKind;
use crate::provenance::SourceObjectLocatorRef;
use crate::scene_space::{Axis, FrontFaceWinding, Handedness, SceneSpace, UvOrigin};
use crate::{
    LocalAxes, SceneValidationLimits, TangentBasisConvention, TangentConventions,
    TangentHandednessEncoding,
};

use super::{profile_fixture, terminal_failure_code, test_limits};

const OUT_OF_RANGE_PROFILE_PROVENANCE: [ProvenanceLocalId; 1] = [ProvenanceLocalId::new(1)];
const PROFILE_CLOSURE_METADATA_BYTES: u64 = 170;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProfileClosureInputVariant {
    Baseline,
    MetadataMutation,
    SceneSpaceMutation,
    TangentConventionsMutation,
    CameraOutOfRange,
    LightOutOfRange,
    SourceResourceOutOfRange,
    ProvenanceSourceOutOfRange,
    OwnerProvenanceOutOfRange,
}

impl ProfileClosureInputVariant {
    const fn camera(self) -> CameraLocalId {
        if matches!(self, Self::CameraOutOfRange) {
            CameraLocalId::new(1)
        } else {
            CameraLocalId::new(0)
        }
    }

    const fn light(self) -> LightLocalId {
        if matches!(self, Self::LightOutOfRange) {
            LightLocalId::new(1)
        } else {
            LightLocalId::new(0)
        }
    }

    const fn metadata_version(self) -> u64 {
        if matches!(self, Self::MetadataMutation) {
            8
        } else {
            7
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::canonical_scene::store) struct ProfileClosureCanonicalShapeObservation {
    pub(in crate::canonical_scene::store) node_count: usize,
    pub(in crate::canonical_scene::store) root_count: usize,
    pub(in crate::canonical_scene::store) camera_count: usize,
    pub(in crate::canonical_scene::store) light_count: usize,
    pub(in crate::canonical_scene::store) camera_attachment_count: usize,
    pub(in crate::canonical_scene::store) light_attachment_count: usize,
    pub(in crate::canonical_scene::store) unit_scale_to_meters: f64,
    pub(in crate::canonical_scene::store) profile_resource_count: usize,
    pub(in crate::canonical_scene::store) profile_source_count: usize,
    pub(in crate::canonical_scene::store) profile_provenance_count: usize,
    pub(in crate::canonical_scene::store) profile_owner_count: usize,
    pub(in crate::canonical_scene::store) profile_attachment_count: usize,
    pub(in crate::canonical_scene::store) profile_metadata_entry_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct ProfileClosureNegativeCaseObservation {
    pub(in crate::canonical_scene::store) scenario_id: &'static str,
    pub(in crate::canonical_scene::store) preflight_disposition: &'static str,
    pub(in crate::canonical_scene::store) activation_eligibility_reached: bool,
    pub(in crate::canonical_scene::store) failure_class: &'static str,
    pub(in crate::canonical_scene::store) failure_kind: &'static str,
    pub(in crate::canonical_scene::store) failure_code: u32,
    pub(in crate::canonical_scene::store) preflight_storage:
        ProfileClosurePreflightStorageObservation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct ProfileClosurePreflightStorageObservation {
    pub(in crate::canonical_scene::store) peak_retained_bytes_delta: u64,
    pub(in crate::canonical_scene::store) peak_retained_allocations_delta: u64,
    pub(in crate::canonical_scene::store) total_admitted_retained_bytes_delta: u64,
    pub(in crate::canonical_scene::store) total_admitted_retained_allocations_delta: u64,
    pub(in crate::canonical_scene::store) live_retained_bytes_delta: u64,
    pub(in crate::canonical_scene::store) live_retained_allocations_delta: u64,
    pub(in crate::canonical_scene::store) final_live_accounts: u64,
}

enum ProfileClosureAuthoringPreflightDisposition {
    Rejected {
        rejection: NodeSceneConstructionRejection<StoreRuntimeError<TestDimension>>,
        // Keep the admitted snapshot last so its storage outlives the rejection.
        completed: SceneDirectCompletion,
    },
}

impl ProfileClosureAuthoringPreflightDisposition {
    fn from_build_result(
        scenario_id: &'static str,
        result: Result<NodeSceneDraftBuild, SceneConstructionError>,
    ) -> Self {
        match result.unwrap_or_else(|error| {
            panic!("profile-closure negative case {scenario_id} failed to finish: {error:?}")
        }) {
            NodeSceneDraftBuild::Failure {
                authoring_rejection: Some(rejection),
                completed,
            } => Self::Rejected {
                rejection,
                completed,
            },
            NodeSceneDraftBuild::Failure {
                authoring_rejection: None,
                completed,
            } => {
                drop(NodeSceneConstructionTerminal::from_completion(completed));
                panic!(
                    "profile-closure negative case {scenario_id} lost its typed authoring rejection"
                )
            }
            NodeSceneDraftBuild::Draft { owner, .. } => {
                drop(owner);
                panic!(
                    "profile-closure negative case {scenario_id} unexpectedly reached activation eligibility"
                )
            }
        }
    }

    const fn report_name(&self) -> &'static str {
        match self {
            Self::Rejected { .. } => "rejected",
        }
    }

    const fn activation_eligibility_reached(&self) -> bool {
        match self {
            Self::Rejected { .. } => false,
        }
    }

    fn rejection(&self) -> &NodeSceneConstructionRejection<StoreRuntimeError<TestDimension>> {
        match self {
            Self::Rejected { rejection, .. } => rejection,
        }
    }

    fn into_terminal(self) -> NodeSceneConstructionTerminal {
        match self {
            Self::Rejected { completed, .. } => {
                NodeSceneConstructionTerminal::from_completion(completed)
            }
        }
    }
}

fn retained_counter_delta(after: u64, before: u64, counter: &str) -> u64 {
    after.checked_sub(before).unwrap_or_else(|| {
        panic!("profile-closure retained counter {counter} regressed during preflight")
    })
}

fn freeze_preflight_storage(
    before_preflight: PhysicalStorageAccountSnapshot,
    while_rejected: PhysicalStorageAccountSnapshot,
    final_live_accounts: u64,
) -> ProfileClosurePreflightStorageObservation {
    ProfileClosurePreflightStorageObservation {
        peak_retained_bytes_delta: retained_counter_delta(
            while_rejected.peak_retained_bytes(),
            before_preflight.peak_retained_bytes(),
            "peak retained bytes",
        ),
        peak_retained_allocations_delta: retained_counter_delta(
            while_rejected.peak_retained_allocations(),
            before_preflight.peak_retained_allocations(),
            "peak retained allocations",
        ),
        total_admitted_retained_bytes_delta: retained_counter_delta(
            while_rejected.total_admitted_retained_bytes(),
            before_preflight.total_admitted_retained_bytes(),
            "total admitted retained bytes",
        ),
        total_admitted_retained_allocations_delta: retained_counter_delta(
            while_rejected.total_admitted_retained_allocations(),
            before_preflight.total_admitted_retained_allocations(),
            "total admitted retained allocations",
        ),
        live_retained_bytes_delta: retained_counter_delta(
            while_rejected.live_retained_bytes(),
            before_preflight.live_retained_bytes(),
            "live retained bytes",
        ),
        live_retained_allocations_delta: retained_counter_delta(
            while_rejected.live_retained_allocations(),
            before_preflight.live_retained_allocations(),
            "live retained allocations",
        ),
        final_live_accounts,
    }
}

fn extension_schema(name: &str, version: u32) -> ExtensionSchemaId {
    ExtensionSchemaId::new(name, version).expect("profile-closure extension schema")
}

fn profile_scene_space(variant: ProfileClosureInputVariant) -> SceneSpace {
    SceneSpace {
        handedness: Handedness::Left,
        up_axis: Axis::NegativeY,
        front_axis: Axis::PositiveZ,
        unit_scale_to_meters: Some(
            if matches!(variant, ProfileClosureInputVariant::SceneSpaceMutation) {
                0.02
            } else {
                0.01
            },
        ),
        front_face_winding: FrontFaceWinding::Clockwise,
        uv_origin: UvOrigin::LowerLeft,
    }
}

fn with_profile_closure_input_variant<R>(
    variant: ProfileClosureInputVariant,
    inspect: impl FnOnce(SceneAuthoringBatch<'_>) -> R,
) -> R {
    let roots = [NodeLocalId::new(0)];
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Present(variant.camera()),
        Presence::Present(variant.light()),
    )];
    let camera_projection = CameraProjection::perspective(
        LocalAxes::STANDARD,
        0.75,
        Some(16.0 / 9.0),
        0.1,
        Some(500.0),
    )
    .expect("profile-closure camera projection");
    let cameras = [camera_projection];
    let light = LightKind::point(Some(25.0)).expect("profile-closure point light");
    let emission = LightEmission::try_from_scaled_linear_srgb(Color::WHITE, 4.0)
        .expect("profile-closure light emission");
    let lights = [LightDefinition::new(light, LocalAxes::STANDARD, emission)];
    let scene_space = profile_scene_space(variant);
    let spatial = SpatialAuthoringBatch::new(&scene_space, &cameras, &lights);
    let node_batch = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
    let appearance = AppearanceAuthoringBatch::empty();
    let positions = [0.0_f32, 0.0, 0.0];
    let tangents = [1.0_f32, 0.0, 0.0, 1.0];
    let attributes = [
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Position,
            AttributeDomain::Vertex,
            3,
            &positions,
            Presence::Absent,
        ),
        GeometryAttributeAuthoring::f32(
            AttributeSemantic::Tangent,
            AttributeDomain::Vertex,
            4,
            &tangents,
            Presence::Absent,
        )
        .with_tangent_conventions(TangentConventions {
            basis: TangentBasisConvention::Namespaced {
                schema_id: extension_schema(
                    "baozi-tests:profile-closure-tangent-basis",
                    if matches!(
                        variant,
                        ProfileClosureInputVariant::TangentConventionsMutation
                    ) {
                        2
                    } else {
                        1
                    },
                ),
            },
            encoding: TangentHandednessEncoding::Namespaced {
                schema_id: extension_schema("baozi-tests:profile-closure-tangent-sign", 1),
            },
        }),
    ];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 2),
    )];
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &[]);
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[])];
    let deformation =
        DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &primitive_deformations, &[]);
    let animation = AnimationAuthoringBatch::empty();
    let mut profile = profile_fixture(
        spatial,
        node_batch,
        appearance,
        geometry,
        deformation,
        animation,
    );
    match variant {
        ProfileClosureInputVariant::SourceResourceOutOfRange => {
            let source = profile.sources[0];
            profile.sources[0] = SourceIdentityAuthoring::new(
                ResourceIdentityLocalId::new(1),
                source.format(),
                source.locator(),
            );
        }
        ProfileClosureInputVariant::ProvenanceSourceOutOfRange => {
            profile.provenance[0] = ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(1));
        }
        ProfileClosureInputVariant::OwnerProvenanceOutOfRange => {
            profile.owners[0] = OwnerProvenanceAuthoring::new(
                ProfileOwner::Scene,
                &OUT_OF_RANGE_PROFILE_PROVENANCE,
            );
        }
        ProfileClosureInputVariant::Baseline
        | ProfileClosureInputVariant::MetadataMutation
        | ProfileClosureInputVariant::SceneSpaceMutation
        | ProfileClosureInputVariant::TangentConventionsMutation
        | ProfileClosureInputVariant::CameraOutOfRange
        | ProfileClosureInputVariant::LightOutOfRange => {}
    }

    let metadata_keys = [
        NamespacedName::new("baozi-tests:profile-name").expect("profile name metadata key"),
        NamespacedName::new("baozi-tests:profile-version").expect("profile version metadata key"),
        NamespacedName::new("baozi-tests:profile-enabled").expect("profile bool metadata key"),
        NamespacedName::new("baozi-tests:profile-payload").expect("profile bytes metadata key"),
    ];
    let media_type = ExtensionMediaType::new("application/vnd.baozi.profile-closure")
        .expect("profile-closure metadata media type");
    let metadata_payload = [0x42_u8, 0x5a, 0x49, 0x52];
    let version = variant.metadata_version();
    let metadata = [
        MetadataAuthoringEntry::new(
            ProfileOwner::Camera(0),
            &metadata_keys[3],
            ExtensionValueRef::Bytes {
                media_type: &media_type,
                payload: &metadata_payload,
            },
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &metadata_keys[0],
            ExtensionValueRef::String("profile-closure"),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Node(NodeLocalId::new(0)),
            &metadata_keys[2],
            ExtensionValueRef::Bool(true),
        ),
        MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &metadata_keys[1],
            ExtensionValueRef::U64(version),
        ),
    ];
    profile.owners.reverse();
    inspect(SceneAuthoringBatch::new(
        spatial,
        node_batch,
        appearance,
        geometry,
        deformation,
        animation,
        profile.batch_with_metadata(MetadataAuthoringBatch::new(&metadata)),
    ))
}

fn build_profile_closure_scene(
    account: PhysicalStorageAccount,
    generation_source: &AtomicU64,
    use_mutated_metadata: bool,
) -> NodeSceneSuccessParts {
    let variant = if use_mutated_metadata {
        ProfileClosureInputVariant::MetadataMutation
    } else {
        ProfileClosureInputVariant::Baseline
    };
    build_profile_closure_scene_variant(account, generation_source, variant)
}

fn build_profile_closure_scene_variant(
    account: PhysicalStorageAccount,
    generation_source: &AtomicU64,
    variant: ProfileClosureInputVariant,
) -> NodeSceneSuccessParts {
    with_profile_closure_input_variant(variant, |input| {
        let build = NodeSceneTestTransaction::with_account(
            account,
            test_limits(),
            input,
            SceneValidationLimits::default(),
        )
        .expect("profile-closure Scene admission")
        .finish_draft()
        .expect("profile-closure Scene draft build");
        let terminal = build
            .complete_with_generation_source_for_test(|| {
                SceneGenerationId::reserve_from(generation_source)
            })
            .expect("profile-closure Scene publication");
        match terminal {
            NodeSceneConstructionTerminal::Success(parts) => parts,
            NodeSceneConstructionTerminal::Rejected(_) => {
                panic!("profile-closure Scene was rejected")
            }
        }
    })
}

pub(in crate::canonical_scene::store) fn build_profile_closure_scene_for_probe(
    account: PhysicalStorageAccount,
    generation_source: &AtomicU64,
) -> NodeSceneSuccessParts {
    build_profile_closure_scene(account, generation_source, false)
}

fn next_profile_item<T>(
    mut step: impl FnMut() -> Result<NodeSceneProfileStep<T>, NodeSceneSemanticError>,
    context: &'static str,
) -> Option<T> {
    loop {
        match step().unwrap_or_else(|error| panic!("{context}: {error:?}")) {
            NodeSceneProfileStep::Checkpoint => {}
            NodeSceneProfileStep::Item(item) => return Some(item),
            NodeSceneProfileStep::End => return None,
        }
    }
}

pub(in crate::canonical_scene::store) fn inspect_profile_closure_semantics_for_probe(
    scene: &SceneStorage,
) -> ProfileClosureCanonicalShapeObservation {
    let view = scene
        .semantic_view()
        .expect("profile-closure semantic view");
    let node_count = view.node_count();
    let root_count = view.root_count();
    let camera_count = view.camera_count();
    let light_count = view.light_count();
    let scene_space = view.scene_space().expect("profile-closure SceneSpace");
    assert_eq!(scene_space.handedness(), Handedness::Left);
    assert_eq!(scene_space.up_axis(), Axis::NegativeY);
    assert_eq!(scene_space.front_axis(), Axis::PositiveZ);
    assert_eq!(
        scene_space.front_face_winding(),
        FrontFaceWinding::Clockwise
    );
    assert_eq!(scene_space.uv_origin(), UvOrigin::LowerLeft);
    let unit_scale_to_meters = scene_space
        .unit_scale_to_meters()
        .expect("profile-closure unit scale");

    let camera = view
        .camera_at(0)
        .expect("profile-closure camera read")
        .expect("profile-closure camera");
    let light = view
        .light_at(0)
        .expect("profile-closure light read")
        .expect("profile-closure light");
    assert_eq!(camera.source_index(), 0);
    assert_eq!(light.source_index(), 0);

    let mut cursor = view.into_cursor().expect("profile-closure semantic cursor");
    let mut roots = cursor.take_roots().expect("profile-closure roots");
    assert_eq!(roots.next().expect("profile-closure root"), Some(0));
    assert!(roots.next().expect("profile-closure root end").is_none());
    roots.finish().expect("profile-closure roots finish");
    let node = cursor
        .next_node()
        .expect("profile-closure node read")
        .expect("profile-closure node");
    assert_eq!(node.camera(), Some(0));
    assert_eq!(node.light(), Some(0));
    node.into_children()
        .finish()
        .expect("profile-closure node children finish");
    assert!(
        cursor
            .next_node()
            .expect("profile-closure node end")
            .is_none()
    );

    let appearance = cursor.appearance().expect("profile-closure appearance");
    assert!(
        appearance
            .next_image()
            .expect("profile image end")
            .is_none()
    );
    assert!(
        appearance
            .next_sampler()
            .expect("profile sampler end")
            .is_none()
    );
    assert!(
        appearance
            .next_texture()
            .expect("profile texture end")
            .is_none()
    );
    assert!(
        appearance
            .next_material()
            .expect("profile material end")
            .is_none()
    );
    assert!(
        appearance
            .next_binding()
            .expect("profile binding end")
            .is_none()
    );

    let geometry = cursor.geometry().expect("profile-closure geometry");
    let mesh = geometry
        .next_logical_mesh()
        .expect("profile mesh read")
        .expect("profile mesh");
    assert_eq!(mesh.source_index(), 0);
    assert_eq!((mesh.primitive_offset(), mesh.primitive_count()), (0, 1));
    assert!(
        geometry
            .next_logical_mesh()
            .expect("profile mesh end")
            .is_none()
    );
    let primitive = geometry
        .next_primitive()
        .expect("profile primitive read")
        .expect("profile primitive");
    assert_eq!(primitive.source_index(), 0);
    assert_eq!((primitive.vertex_count(), primitive.corner_count()), (1, 1));
    assert_eq!(
        (primitive.attribute_offset(), primitive.attribute_count()),
        (0, 2)
    );
    assert!(!primitive.indices_present());
    assert!(!primitive.polygon_boundaries_present());
    assert!(
        geometry
            .next_primitive()
            .expect("profile primitive end")
            .is_none()
    );
    for (index, semantic, values) in [
        (
            0,
            NodeSceneGeometryAttributeSemantic::Position,
            &[0.0_f32, 0.0, 0.0][..],
        ),
        (
            1,
            NodeSceneGeometryAttributeSemantic::Tangent,
            &[1.0_f32, 0.0, 0.0, 1.0][..],
        ),
    ] {
        let attribute = geometry
            .next_attribute()
            .expect("profile attribute read")
            .expect("profile attribute");
        assert_eq!(attribute.source_index(), index);
        assert_eq!(attribute.semantic(), semantic);
        assert_eq!(attribute.domain(), AttributeDomain::Vertex);
        assert_eq!(attribute.element_count(), 1);
        if index == 0 {
            assert_eq!(attribute.tangent_conventions(), None);
        } else {
            let conventions = attribute
                .tangent_conventions()
                .expect("profile tangent attribute conventions");
            let NodeSceneGeometryTangentBasis::Namespaced { name, version } = conventions.basis
            else {
                panic!("profile tangent basis must retain its schema identity");
            };
            assert_eq!(
                (name, version.get()),
                ("baozi-tests:profile-closure-tangent-basis", 1)
            );
            let NodeSceneGeometryTangentEncoding::Namespaced { name, version } =
                conventions.encoding
            else {
                panic!("profile tangent encoding must retain its schema identity");
            };
            assert_eq!(
                (name, version.get()),
                ("baozi-tests:profile-closure-tangent-sign", 1)
            );
        }
        let NodeSceneGeometryAttributePayload::DenseF32 { values: actual } =
            attribute.into_payload()
        else {
            panic!("profile attributes must retain dense f32 payloads");
        };
        assert_eq!(actual.into_slice(), values);
    }
    assert!(
        geometry
            .next_attribute()
            .expect("profile attribute end")
            .is_none()
    );
    assert!(
        geometry
            .next_mesh_instance()
            .expect("profile instance end")
            .is_none()
    );

    let deformation = cursor.deformation().expect("profile-closure deformation");
    assert!(deformation.next_skin().expect("profile skin end").is_none());
    let logical_morph = deformation
        .next_logical_morph()
        .expect("profile logical morph read")
        .expect("profile logical morph");
    assert_eq!(logical_morph.source_index(), 0);
    assert_eq!(logical_morph.definition_count(), 0);
    assert!(
        deformation
            .next_logical_morph()
            .expect("profile morph end")
            .is_none()
    );
    assert!(
        deformation
            .next_morph_definition()
            .expect("profile morph definition end")
            .is_none()
    );
    let primitive = deformation
        .next_primitive()
        .expect("profile deformation primitive read")
        .expect("profile deformation primitive");
    assert_eq!(primitive.source_index(), 0);
    assert!(!primitive.influences_present());
    assert_eq!(primitive.morph_target_count(), 0);
    assert!(
        deformation
            .next_primitive()
            .expect("profile deformation primitive end")
            .is_none()
    );
    assert!(
        deformation
            .next_morph_target()
            .expect("profile morph target end")
            .is_none()
    );
    assert!(
        deformation
            .next_morph_delta()
            .expect("profile morph delta end")
            .is_none()
    );
    assert!(
        deformation
            .next_mesh_instance()
            .expect("profile deformation instance end")
            .is_none()
    );

    let animation = cursor.animation().expect("profile-closure animation");
    assert!(animation.next_clip().expect("profile clip end").is_none());
    assert!(
        animation
            .next_channel()
            .expect("profile channel end")
            .is_none()
    );

    let profile = cursor.profile().expect("profile-closure profile");
    let observation = ProfileClosureCanonicalShapeObservation {
        node_count,
        root_count,
        camera_count,
        light_count,
        camera_attachment_count: 1,
        light_attachment_count: 1,
        unit_scale_to_meters,
        profile_resource_count: profile.resource_count(),
        profile_source_count: profile.source_count(),
        profile_provenance_count: profile.provenance_count(),
        profile_owner_count: profile.owner_count(),
        profile_attachment_count: profile.attachment_count(),
        profile_metadata_entry_count: profile.metadata_entry_count(),
    };

    let resource = next_profile_item(
        || profile.step_resource(),
        "profile-closure resource traversal",
    )
    .expect("profile-closure resource");
    assert_eq!(resource.index(), 0);
    assert_eq!(resource.identity(), "fixtures/node-scene/input");
    assert_eq!(
        resource.stability(),
        NodeSceneProfileResourceStability::SessionOpaque(SessionOpaqueReason::CallerLabel)
    );
    assert!(
        next_profile_item(|| profile.step_resource(), "profile-closure resource end",).is_none()
    );

    let source = next_profile_item(|| profile.step_source(), "profile-closure source traversal")
        .expect("profile-closure source");
    assert_eq!(source.index(), 0);
    assert_eq!(source.resource(), 0);
    assert_eq!(source.format(), "org.baozi.fixture");
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Document,
            index: 0,
        }
    );
    assert_eq!(source.display_name(), None);
    assert_eq!(source.content_digest(), None);
    assert!(next_profile_item(|| profile.step_source(), "profile-closure source end").is_none());

    let provenance = next_profile_item(
        || profile.step_provenance(),
        "profile-closure provenance traversal",
    )
    .expect("profile-closure provenance");
    assert_eq!(provenance.index(), 0);
    assert_eq!(provenance.depth(), 1);
    assert_eq!(provenance.parent_offset(), 0);
    assert_eq!(provenance.parents().len(), 0);
    assert_eq!(provenance.parents().iter().next(), None);
    assert_eq!(
        provenance.kind(),
        NodeSceneProfileProvenanceKind::Source { source: 0 }
    );
    assert!(
        next_profile_item(
            || profile.step_provenance(),
            "profile-closure provenance end",
        )
        .is_none()
    );
    assert!(
        next_profile_item(|| profile.step_evidence(), "profile-closure evidence end").is_none()
    );

    let expected_owners = [
        CanonicalProfileOwner::Scene,
        CanonicalProfileOwner::SyntheticRoot,
        CanonicalProfileOwner::Node(1),
        CanonicalProfileOwner::Camera(0),
        CanonicalProfileOwner::Light(0),
        CanonicalProfileOwner::LogicalMesh(0),
        CanonicalProfileOwner::Primitive(0),
        CanonicalProfileOwner::Attribute(0),
        CanonicalProfileOwner::Attribute(1),
    ];
    for (attachment_offset, expected_owner) in expected_owners.into_iter().enumerate() {
        let owner = profile
            .next_owner()
            .expect("profile-closure owner read")
            .expect("profile-closure owner");
        assert_eq!(owner.owner(), expected_owner);
        assert_eq!(owner.attachment_offset(), attachment_offset);
        let attachments = owner.attachments();
        assert_eq!(attachments.len(), 1);
        let mut attachments = attachments.iter();
        assert_eq!(attachments.next(), Some(Some(0)));
        assert_eq!(attachments.next(), None);
    }
    assert!(
        profile
            .next_owner()
            .expect("profile-closure owner end")
            .is_none()
    );

    let expected_metadata = [
        (
            CanonicalProfileOwner::Scene,
            "baozi-tests:profile-name",
            NodeSceneProfileMetadataValue::String("profile-closure"),
        ),
        (
            CanonicalProfileOwner::Scene,
            "baozi-tests:profile-version",
            NodeSceneProfileMetadataValue::U64(7),
        ),
        (
            CanonicalProfileOwner::Node(1),
            "baozi-tests:profile-enabled",
            NodeSceneProfileMetadataValue::Bool(true),
        ),
        (
            CanonicalProfileOwner::Camera(0),
            "baozi-tests:profile-payload",
            NodeSceneProfileMetadataValue::Bytes {
                media_type: "application/vnd.baozi.profile-closure",
                payload: &[0x42, 0x5a, 0x49, 0x52],
            },
        ),
    ];
    for (expected_owner, expected_key, expected_value) in expected_metadata {
        let entry = profile
            .next_metadata_entry()
            .expect("profile-closure metadata read")
            .expect("profile-closure metadata entry");
        assert_eq!(
            entry.owner(),
            CanonicalMetadataOwner::Entity(expected_owner)
        );
        assert_eq!(entry.key(), expected_key);
        assert_eq!(entry.value(), expected_value);
    }
    assert!(
        profile
            .next_metadata_entry()
            .expect("profile-closure metadata end")
            .is_none()
    );
    cursor.finish().expect("profile-closure semantic traversal");
    observation
}

pub(in crate::canonical_scene::store) fn capture_profile_closure_snapshots_for_probe(
    parts: &NodeSceneSuccessParts,
) -> (NodeSceneSnapshot, NodeSceneSnapshot) {
    let full = parts
        .scene
        .capture_snapshot(
            NodeSceneSnapshotLimits::try_new(16 * 1024, 128, 1_000_000)
                .expect("profile-closure full snapshot limits"),
            None,
        )
        .expect("profile-closure full snapshot");
    let bounded = parts
        .scene
        .capture_snapshot(
            NodeSceneSnapshotLimits::try_new(96, 1, 1_000_000)
                .expect("profile-closure bounded snapshot limits"),
            None,
        )
        .expect("profile-closure bounded snapshot");
    (full, bounded)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProfileClosureNegativeCase {
    CameraOutOfRange,
    LightOutOfRange,
    SourceResourceOutOfRange,
    ProvenanceSourceOutOfRange,
    OwnerProvenanceOutOfRange,
    MetadataBytesOneShort,
}

impl ProfileClosureNegativeCase {
    const ALL: [Self; 6] = [
        Self::CameraOutOfRange,
        Self::LightOutOfRange,
        Self::SourceResourceOutOfRange,
        Self::ProvenanceSourceOutOfRange,
        Self::OwnerProvenanceOutOfRange,
        Self::MetadataBytesOneShort,
    ];

    const fn scenario_id(self) -> &'static str {
        match self {
            Self::CameraOutOfRange => "canonical-profile-camera-reference-out-of-range-v1",
            Self::LightOutOfRange => "canonical-profile-light-reference-out-of-range-v1",
            Self::SourceResourceOutOfRange => {
                "canonical-profile-source-resource-reference-out-of-range-v1"
            }
            Self::ProvenanceSourceOutOfRange => {
                "canonical-profile-provenance-source-reference-out-of-range-v1"
            }
            Self::OwnerProvenanceOutOfRange => {
                "canonical-profile-owner-provenance-reference-out-of-range-v1"
            }
            Self::MetadataBytesOneShort => "canonical-profile-metadata-bytes-one-short-v1",
        }
    }

    const fn input_variant(self) -> ProfileClosureInputVariant {
        match self {
            Self::CameraOutOfRange => ProfileClosureInputVariant::CameraOutOfRange,
            Self::LightOutOfRange => ProfileClosureInputVariant::LightOutOfRange,
            Self::SourceResourceOutOfRange => ProfileClosureInputVariant::SourceResourceOutOfRange,
            Self::ProvenanceSourceOutOfRange => {
                ProfileClosureInputVariant::ProvenanceSourceOutOfRange
            }
            Self::OwnerProvenanceOutOfRange => {
                ProfileClosureInputVariant::OwnerProvenanceOutOfRange
            }
            Self::MetadataBytesOneShort => ProfileClosureInputVariant::Baseline,
        }
    }

    fn validation_limits(self) -> SceneValidationLimits {
        let limits = SceneValidationLimits::default();
        match self {
            Self::MetadataBytesOneShort => {
                limits.with_max_metadata_bytes(PROFILE_CLOSURE_METADATA_BYTES - 1)
            }
            Self::CameraOutOfRange
            | Self::LightOutOfRange
            | Self::SourceResourceOutOfRange
            | Self::ProvenanceSourceOutOfRange
            | Self::OwnerProvenanceOutOfRange => limits,
        }
    }
}

pub(in crate::canonical_scene::store) fn collect_profile_closure_negative_cases_for_probe()
-> Vec<ProfileClosureNegativeCaseObservation> {
    ProfileClosureNegativeCase::ALL
        .into_iter()
        .map(observe_profile_closure_negative_case)
        .collect()
}

fn observe_profile_closure_negative_case(
    case: ProfileClosureNegativeCase,
) -> ProfileClosureNegativeCaseObservation {
    let factory = super::test_factory();

    let (disposition, before_preflight, after_preflight) = with_profile_closure_input_variant(
        case.input_variant(),
        |input| {
            let operation = NodeSceneTestTransaction::with_account(
                super::test_account(&factory, 512),
                test_limits(),
                input,
                case.validation_limits(),
            )
            .unwrap_or_else(|error| {
                panic!(
                    "profile-closure negative case {} failed before operation-owned preflight: {error:?}",
                    case.scenario_id()
                )
            });
            let mut observations = Vec::new();
            let build = operation.finish_draft_with_observer(|account| {
                observations.push(account.snapshot());
            });
            let [before_preflight, after_preflight]: [_; 2] = observations
                .try_into()
                .expect("the fixture observes the actual preflight boundaries");
            (
                ProfileClosureAuthoringPreflightDisposition::from_build_result(
                    case.scenario_id(),
                    build,
                ),
                before_preflight,
                after_preflight,
            )
        },
    );

    let (failure_class, failure_kind) =
        classify_profile_closure_rejection(case, disposition.rejection());
    let failure_code = disposition.rejection().stable_code();
    let preflight_disposition = disposition.report_name();
    let activation_eligibility_reached = disposition.activation_eligibility_reached();
    match disposition.into_terminal() {
        NodeSceneConstructionTerminal::Rejected(failure) => {
            assert_eq!(
                terminal_failure_code(failure.terminal_cause),
                failure_code,
                "direct completion must preserve the typed authoring rejection code"
            );
            assert!(failure.scene.is_none());
            assert_eq!(failure.snapshot.as_ref().active_reservations(), 0);
            drop(failure);
        }

        NodeSceneConstructionTerminal::Success(parts) => {
            drop(parts);
            panic!(
                "profile-closure negative case {} unexpectedly published a Scene",
                case.scenario_id()
            );
        }
    }

    let preflight_storage = freeze_preflight_storage(
        before_preflight,
        after_preflight,
        factory.snapshot().live_accounts(),
    );
    assert_eq!(preflight_storage.final_live_accounts, 0);
    let observation = ProfileClosureNegativeCaseObservation {
        scenario_id: case.scenario_id(),
        preflight_disposition,
        activation_eligibility_reached,
        failure_class,
        failure_kind,
        failure_code,
        preflight_storage,
    };

    assert_eq!(factory.snapshot().live_accounts(), 0);
    observation
}

fn classify_profile_closure_rejection(
    case: ProfileClosureNegativeCase,
    rejection: &NodeSceneConstructionRejection<StoreRuntimeError<TestDimension>>,
) -> (&'static str, &'static str) {
    match (case, rejection) {
        (
            ProfileClosureNegativeCase::CameraOutOfRange,
            NodeSceneConstructionRejection::SpatialAuthoring(SpatialAuthoringFailure::Semantic(
                SpatialAuthoringSemanticError::CameraOutOfRange {
                    node,
                    camera,
                    camera_count,
                },
            )),
        ) => {
            assert_eq!((*node, *camera, *camera_count), (0, 1, 1));
            ("spatial-authoring", "camera-out-of-range")
        }
        (
            ProfileClosureNegativeCase::LightOutOfRange,
            NodeSceneConstructionRejection::SpatialAuthoring(SpatialAuthoringFailure::Semantic(
                SpatialAuthoringSemanticError::LightOutOfRange {
                    node,
                    light,
                    light_count,
                },
            )),
        ) => {
            assert_eq!((*node, *light, *light_count), (0, 1, 1));
            ("spatial-authoring", "light-out-of-range")
        }
        (
            ProfileClosureNegativeCase::SourceResourceOutOfRange,
            NodeSceneConstructionRejection::ProfileAuthoring(ProfileAuthoringFailure::Semantic(
                ProfileAuthoringSemanticError::ResourceOutOfRange {
                    source_index,
                    resource,
                    resource_count,
                },
            )),
        ) => {
            assert_eq!((*source_index, *resource, *resource_count), (0, 1, 1));
            ("profile-authoring", "source-resource-out-of-range")
        }
        (
            ProfileClosureNegativeCase::ProvenanceSourceOutOfRange,
            NodeSceneConstructionRejection::ProfileAuthoring(ProfileAuthoringFailure::Semantic(
                ProfileAuthoringSemanticError::SourceIdentityOutOfRange {
                    node,
                    source_index,
                    source_count,
                },
            )),
        ) => {
            assert_eq!((*node, *source_index, *source_count), (0, 1, 1));
            ("profile-authoring", "provenance-source-out-of-range")
        }
        (
            ProfileClosureNegativeCase::OwnerProvenanceOutOfRange,
            NodeSceneConstructionRejection::ProfileAuthoring(ProfileAuthoringFailure::Semantic(
                ProfileAuthoringSemanticError::ProvenanceOutOfRange {
                    usage,
                    provenance,
                    provenance_count,
                },
            )),
        ) => {
            assert_eq!(*usage, "owner provenance attachment");
            assert_eq!((*provenance, *provenance_count), (1, 1));
            ("profile-authoring", "owner-provenance-out-of-range")
        }
        (
            ProfileClosureNegativeCase::MetadataBytesOneShort,
            NodeSceneConstructionRejection::ProfileAuthoring(ProfileAuthoringFailure::Semantic(
                ProfileAuthoringSemanticError::LimitExceeded {
                    limit,
                    actual,
                    maximum,
                },
            )),
        ) => {
            assert_eq!(*limit, ProfileAuthoringLimit::MetadataBytes);
            assert_eq!((*actual, *maximum), (PROFILE_CLOSURE_METADATA_BYTES, 169));
            ("profile-authoring", "metadata-bytes-limit-exceeded")
        }
        _ => panic!(
            "profile-closure negative case {} produced unexpected rejection: {rejection:?}",
            case.scenario_id()
        ),
    }
}

#[test]
fn profile_closure_round_trips_spatial_lineage_and_metadata() {
    let factory = super::test_factory();

    let generation_source = AtomicU64::new(0);
    let parts = build_profile_closure_scene_for_probe(
        super::test_account(&factory, 512),
        &generation_source,
    );
    let observation = inspect_profile_closure_semantics_for_probe(&parts.scene);
    assert_eq!(observation.node_count, 1);
    assert_eq!(observation.root_count, 1);
    assert_eq!(observation.camera_count, 1);
    assert_eq!(observation.light_count, 1);
    assert_eq!(observation.camera_attachment_count, 1);
    assert_eq!(observation.light_attachment_count, 1);
    assert_eq!(observation.unit_scale_to_meters, 0.01);
    assert_eq!(observation.profile_resource_count, 1);
    assert_eq!(observation.profile_source_count, 1);
    assert_eq!(observation.profile_provenance_count, 1);
    assert_eq!(observation.profile_owner_count, 9);
    assert_eq!(observation.profile_attachment_count, 9);
    assert_eq!(observation.profile_metadata_entry_count, 4);

    let (full, bounded) = capture_profile_closure_snapshots_for_probe(&parts);
    assert_eq!(full.totals.camera_count, 1);
    assert_eq!(full.totals.light_count, 1);
    assert_eq!(full.totals.logical_mesh_count, 1);
    assert_eq!(full.totals.primitive_count, 1);
    assert_eq!(full.totals.attribute_count, 2);
    assert_eq!(full.totals.profile_metadata_entry_count, 4);
    assert!(bounded.preview.bytes_truncated || bounded.preview.items_truncated);
    assert_eq!(
        parts.report.terminal_cause,
        baozi_operation::StoreTerminalCause::Success
    );
    assert_eq!(
        generation_source.load(std::sync::atomic::Ordering::Relaxed),
        1
    );

    drop(parts);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn profile_scene_space_and_tangent_attribute_mutations_change_semantic_receipts() {
    let factory = super::test_factory();

    let generation_source = AtomicU64::new(0);
    let baseline = build_profile_closure_scene(
        super::test_account(&factory, 512),
        &generation_source,
        false,
    );
    let mutation =
        build_profile_closure_scene(super::test_account(&factory, 512), &generation_source, true);
    let scene_space_mutation = build_profile_closure_scene_variant(
        super::test_account(&factory, 512),
        &generation_source,
        ProfileClosureInputVariant::SceneSpaceMutation,
    );
    let tangent_mutation = build_profile_closure_scene_variant(
        super::test_account(&factory, 512),
        &generation_source,
        ProfileClosureInputVariant::TangentConventionsMutation,
    );
    let baseline_snapshot = baseline
        .scene
        .capture_snapshot(
            NodeSceneSnapshotLimits::try_new(0, 0, 1_000_000)
                .expect("profile baseline digest limits"),
            None,
        )
        .expect("profile baseline digest");
    let mutation_snapshot = mutation
        .scene
        .capture_snapshot(
            NodeSceneSnapshotLimits::try_new(0, 0, 1_000_000)
                .expect("profile mutation digest limits"),
            None,
        )
        .expect("profile mutation digest");
    let tangent_snapshot = tangent_mutation
        .scene
        .capture_snapshot(
            NodeSceneSnapshotLimits::try_new(0, 0, 1_000_000)
                .expect("profile tangent mutation digest limits"),
            None,
        )
        .expect("profile tangent mutation digest");
    let baseline_facade = super::project_gltf_facade_observation_v1_for_probe(&baseline.scene)
        .expect("profile baseline facade observation");
    let metadata_facade = super::project_gltf_facade_observation_v1_for_probe(&mutation.scene)
        .expect("profile metadata facade observation");
    let scene_space_facade =
        super::project_gltf_facade_observation_v1_for_probe(&scene_space_mutation.scene)
            .expect("profile SceneSpace facade observation");
    assert_ne!(baseline_snapshot.digest, mutation_snapshot.digest);
    assert_eq!(baseline_snapshot.totals, tangent_snapshot.totals);
    assert_ne!(baseline_snapshot.digest, tangent_snapshot.digest);
    assert_eq!(baseline_facade.totals, metadata_facade.totals);
    assert_eq!(baseline_facade.totals, scene_space_facade.totals);
    assert_ne!(
        baseline_facade.transcript_digest,
        metadata_facade.transcript_digest
    );
    assert_ne!(
        baseline_facade.transcript_digest,
        scene_space_facade.transcript_digest
    );
    assert_ne!(
        metadata_facade.transcript_digest,
        scene_space_facade.transcript_digest
    );
    drop(tangent_mutation);
    drop(scene_space_mutation);
    drop(mutation);
    drop(baseline);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn preflight_storage_observation_detects_nonzero_admission_deltas() {
    let factory = super::test_factory();
    let account = super::test_account(&factory, 512);
    let before = account.snapshot();
    let parts = build_profile_closure_scene_for_probe(account, &AtomicU64::new(0));
    let while_retained = parts.scene.account().snapshot();
    drop(parts);
    let storage =
        freeze_preflight_storage(before, while_retained, factory.snapshot().live_accounts());

    assert!(storage.peak_retained_bytes_delta > 0);
    assert!(storage.peak_retained_allocations_delta > 0);
    assert!(storage.total_admitted_retained_bytes_delta > 0);
    assert!(storage.total_admitted_retained_allocations_delta > 0);
    assert!(storage.live_retained_bytes_delta > 0);
    assert!(storage.live_retained_allocations_delta > 0);
    assert_eq!(storage.final_live_accounts, 0);
}

#[test]
fn profile_closure_negative_cases_reject_before_activation_and_release_failure_publication() {
    let observations = collect_profile_closure_negative_cases_for_probe();
    assert_eq!(observations.len(), ProfileClosureNegativeCase::ALL.len());
    for observation in observations {
        assert_eq!(observation.preflight_disposition, "rejected");
        assert!(!observation.activation_eligibility_reached);
        assert_eq!(observation.preflight_storage.final_live_accounts, 0);
        assert!(matches!(
            observation.failure_class,
            "spatial-authoring" | "profile-authoring"
        ));
        assert_eq!(
            observation.failure_code,
            match observation.failure_class {
                "spatial-authoring" => 0x5343_1107,
                "profile-authoring" => 0x5343_1108,
                _ => unreachable!("failure class was checked above"),
            }
        );
    }
}

mod actual_profile {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::FormatId;
    use crate::canonical_scene::store::construction::{
        SceneConstructionOwner, SceneConstructionPhase, SceneConstructionUnit,
    };
    use crate::canonical_scene::store::production::{
        LineageAuthoringBatch, ObservedResourceAuthoring, ProfileAuthoringBatch,
        ProfileOwnerCatalog, ProfileOwnerCounts, ProfileOwnerLayout, ProvenanceOperationAuthoring,
        ResourceIdentityStability, ScopedAuthoringControl, StableResourceIdentityFixture,
        classify_stable_resource_identity_fixture,
    };
    use crate::canonical_scene::store::typed_storage::profile::construction::ProfileConstruction;
    use crate::canonical_scene::store::typed_storage::profile::relations::{
        ProfileRelationError, profile_relation_work,
    };
    use crate::canonical_scene::store::typed_storage::profile::{
        ProfileStorage, StoredMetadataValue, StoredOperationKind, StoredProvenanceKind,
        StoredResourceStability, StoredSourceLocator,
    };
    use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
    use crate::extension::ExtensionArrayRef;
    use crate::math::{Mat4, Vec2, Vec3, Vec4};
    use crate::provenance::{
        ContentDigest, EvidenceDigest, MAX_OPERATION_EVIDENCE_SUMMARIES, OperationEvidenceSummary,
        OperationKind, OptionsDigest, ResourceIdentity, SourceDisplayName, SourceObjectLocator,
    };
    use baozi_operation::__retained_store_integration::authority::{
        DirectStoreOperation, StoreExecutionPolicy,
    };
    use baozi_operation::{
        CancellationSignal, DimensionPolicy, LedgerLimits, OperationControl,
        PhysicalStorageAccountFactory,
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Dimension {
        Work,
        Scratch,
        Retained,
    }

    type Operation = DirectStoreOperation<
        SceneConstructionOwner,
        SceneConstructionPhase,
        SceneConstructionUnit,
        Dimension,
    >;
    type RuntimeError = StoreRuntimeError<Dimension>;
    type Rejection = NodeSceneConstructionRejection<RuntimeError>;

    fn operation(
        control: OperationControl<SceneConstructionPhase, SceneConstructionUnit>,
        work: u64,
    ) -> (PhysicalStorageAccountFactory, Operation) {
        let factory = super::super::test_factory();
        let account = super::super::test_account(&factory, 256);
        let limits = LedgerLimits::new(
            u64::MAX,
            [
                (Dimension::Work, DimensionPolicy::counter(work, work)),
                (
                    Dimension::Scratch,
                    DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
                ),
                (
                    Dimension::Retained,
                    DimensionPolicy::reservable_bytes(u64::MAX, u64::MAX, u64::MAX),
                ),
            ]
            .into_iter(),
        )
        .unwrap();
        let operation = DirectStoreOperation::try_new(
            control,
            limits,
            account,
            StoreExecutionPolicy {
                work_dimension: Dimension::Work as usize,
                scratch_dimension: Dimension::Scratch as usize,
                retained_dimension: Dimension::Retained as usize,
                semantic_bytes_dimension: None,
            },
        )
        .unwrap();
        (factory, operation)
    }

    fn layout(nodes: usize) -> ProfileOwnerLayout {
        ProfileOwnerLayout::try_new(ProfileOwnerCounts {
            nodes: u32::try_from(nodes).unwrap(),
            cameras: 0,
            lights: 0,
            images: 0,
            samplers: 0,
            textures: 0,
            texture_bindings: 0,
            materials: 0,
            logical_meshes: 0,
            primitives: 0,
            attributes: 0,
            mesh_instances: 0,
            skins: 0,
            morph_definitions: 0,
            morph_deltas: 0,
            animation_clips: 0,
            animation_channels: 0,
        })
        .unwrap()
    }

    fn retain(
        operation: &mut Operation,
        input: ProfileAuthoringBatch<'_>,
        map: &[u32],
        limits: SceneValidationLimits,
    ) -> Result<ProfileStorage, Rejection> {
        operation
            .with_output_execution(|execution| {
                let construction = match ProfileConstruction::measure(
                    input,
                    ProfileOwnerCatalog::new(map, layout(map.len())),
                    limits,
                    &mut ScopedAuthoringControl::new(execution),
                ) {
                    Ok(construction) => construction,
                    Err(error) => return Ok(Err(Rejection::ProfileAuthoring(error))),
                };
                Ok::<_, RuntimeError>(
                crate::canonical_scene::store::construction::node_scene::profile::retain_profile(
                    execution, construction,
                ).map_err(|rejection| rejection.into_inner())
            )
            })
            .map_err(Rejection::Materialization)?
    }

    #[derive(Default)]
    struct Relations {
        completed: u64,
        deny_before: Option<u64>,
    }

    impl TypedStorageValidationControl for Relations {
        type Error = u64;
        fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, u64> {
            if self.deny_before == Some(self.completed) {
                return Err(self.completed);
            }
            let value = action();
            self.completed += 1;
            Ok(Some(value))
        }
    }

    fn with_retained<R>(
        input: ProfileAuthoringBatch<'_>,
        map: &[u32],
        body: impl FnOnce(&ProfileStorage) -> R,
    ) -> R {
        let (factory, mut operation) = operation(OperationControl::default(), u64::MAX);
        let storage = retain(&mut operation, input, map, SceneValidationLimits::default())
            .expect("the real profile writer must accept the fixture");
        let mut control = Relations::default();
        assert_eq!(
            storage.validate_relations(&mut control, layout(map.len())),
            Ok(Ok(true))
        );
        assert_eq!(
            Some(control.completed),
            profile_relation_work(&storage, layout(map.len()))
        );
        let result = body(&storage);
        drop(storage);
        drop(operation);
        assert_eq!(factory.snapshot().live_accounts(), 0);
        result
    }

    fn rejection(
        input: ProfileAuthoringBatch<'_>,
        map: &[u32],
        limits: SceneValidationLimits,
    ) -> ProfileAuthoringSemanticError {
        let (factory, mut operation) = operation(OperationControl::default(), u64::MAX);
        let error = match retain(&mut operation, input, map, limits) {
            Err(Rejection::ProfileAuthoring(ProfileAuthoringFailure::Semantic(error))) => error,
            Err(error) => panic!("expected original profile semantic rejection: {error:?}"),
            Ok(storage) => {
                drop(storage);
                panic!("invalid authored profile was retained")
            }
        };
        drop(operation);
        assert_eq!(factory.snapshot().live_accounts(), 0);
        error
    }

    fn with_input<R>(body: impl FnOnce(ProfileAuthoringBatch<'_>) -> R) -> R {
        let identity = ResourceIdentity::new("fixtures/profile/model.glb").unwrap();
        let resources = [ObservedResourceAuthoring::session_opaque(
            &identity,
            SessionOpaqueReason::CallerLabel,
        )];
        let format = FormatId::new("org.baozi.gltf").unwrap();
        let locator = SourceObjectLocator::indexed(SourceObjectKind::Document, u64::MAX);
        let display = SourceDisplayName::new("profile fixture").unwrap();
        let sources =
            [
                SourceIdentityAuthoring::new(ResourceIdentityLocalId::new(0), &format, &locator)
                    .with_display_name(&display)
                    .with_content_digest(ContentDigest::sha256([7; 32])),
            ];
        let parents = [ProvenanceLocalId::new(0)];
        let provenance = [
            ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(0)),
            ProvenanceNodeAuthoring::operation(ProvenanceOperationAuthoring::new(
                &OperationKind::Generated,
                OptionsDigest::sha256([11; 32]),
                &parents,
                &[],
            )),
        ];
        let generated = [ProvenanceLocalId::new(1)];
        let owners = [
            OwnerProvenanceAuthoring::new(ProfileOwner::Node(NodeLocalId::new(0)), &parents),
            OwnerProvenanceAuthoring::new(ProfileOwner::SyntheticRoot, &generated),
            OwnerProvenanceAuthoring::new(ProfileOwner::Scene, &generated),
        ];
        body(ProfileAuthoringBatch::new(
            LineageAuthoringBatch::new(&resources, &sources, &provenance, &owners),
            MetadataAuthoringBatch::empty(),
        ))
    }

    fn with_rows<'a>(
        input: ProfileAuthoringBatch<'a>,
        sources: &'a [SourceIdentityAuthoring<'a>],
        provenance: &'a [ProvenanceNodeAuthoring<'a>],
        owners: &'a [OwnerProvenanceAuthoring<'a>],
    ) -> ProfileAuthoringBatch<'a> {
        ProfileAuthoringBatch::new(
            LineageAuthoringBatch::new(input.lineage().resources(), sources, provenance, owners),
            input.metadata(),
        )
    }

    fn with_dependency_input<R>(body: impl FnOnce(ProfileAuthoringBatch<'_>) -> R) -> R {
        with_input(|input| {
            let lineage = input.lineage();
            let source = lineage.source_identities()[0];
            let locators = [
                SourceObjectLocator::indexed(SourceObjectKind::BufferView, 4),
                SourceObjectLocator::indexed(SourceObjectKind::Accessor, 7),
            ];
            let sources = [
                source,
                SourceIdentityAuthoring::new(source.resource(), source.format(), &locators[0]),
                SourceIdentityAuthoring::new(source.resource(), source.format(), &locators[1]),
            ];
            let first = [ProvenanceLocalId::new(0)];
            let shared = [ProvenanceLocalId::new(0), ProvenanceLocalId::new(1)];
            let provenance = [
                lineage.provenance_nodes()[0],
                ProvenanceNodeAuthoring::source_with_dependencies(
                    SourceIdentityLocalId::new(1),
                    &first,
                ),
                ProvenanceNodeAuthoring::source_with_dependencies(
                    SourceIdentityLocalId::new(2),
                    &shared,
                ),
                lineage.provenance_nodes()[1],
            ];
            let source_attachment = [ProvenanceLocalId::new(2)];
            let operation_attachment = [ProvenanceLocalId::new(3)];
            let owners = [
                OwnerProvenanceAuthoring::new(
                    ProfileOwner::Node(NodeLocalId::new(0)),
                    &source_attachment,
                ),
                OwnerProvenanceAuthoring::new(ProfileOwner::SyntheticRoot, &operation_attachment),
                OwnerProvenanceAuthoring::new(ProfileOwner::Scene, &operation_attachment),
            ];
            body(with_rows(input, &sources, &provenance, &owners))
        })
    }

    #[test]
    fn full_profile_preserves_identity_lineage_owners_and_metadata() {
        with_input(|input| {
            let key = NamespacedName::new("gltf:generator_version").unwrap();
            let entries = [MetadataAuthoringEntry::new(
                ProfileOwner::Node(NodeLocalId::new(0)),
                &key,
                ExtensionValueRef::F64(2.0),
            )];
            with_retained(
                input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                &[1],
                |profile| {
                    let state = profile.state.as_ref();
                    let lineage = state.segments[0].lineage.as_ref();
                    assert_eq!(
                        (
                            lineage.resources.len(),
                            lineage.sources.len(),
                            lineage.provenance.len(),
                            lineage.operations.len()
                        ),
                        (1, 1, 2, 1)
                    );
                    assert_eq!(
                        (
                            lineage.parents.len(),
                            state.owners.len(),
                            state.attachments.len(),
                            state.metadata_entries.len()
                        ),
                        (1, 3, 3, 1)
                    );
                    assert_eq!(state.maximum_provenance_depth, 2);
                    assert_eq!(
                        lineage.resources[0].identity.get_str(&lineage.text),
                        Some("fixtures/profile/model.glb")
                    );
                    assert!(matches!(
                        lineage.resources[0].stability,
                        StoredResourceStability::SessionOpaque(SessionOpaqueReason::CallerLabel)
                    ));
                    let source = lineage.sources[0];
                    assert_eq!(source.resource, 0);
                    assert_eq!(source.format.get_str(&lineage.text), Some("org.baozi.gltf"));
                    assert_eq!(
                        source
                            .display_name
                            .and_then(|name| name.get_str(&lineage.text)),
                        Some("profile fixture")
                    );
                    assert_eq!(source.content_digest, Some(ContentDigest::sha256([7; 32])));
                    assert!(matches!(
                        source.locator,
                        StoredSourceLocator::Indexed {
                            kind: SourceObjectKind::Document,
                            index: u64::MAX
                        }
                    ));
                    assert_eq!(lineage.provenance[0].depth, 1);
                    assert!(matches!(
                        lineage.provenance[0].kind,
                        StoredProvenanceKind::Source(0)
                    ));
                    assert_eq!(lineage.provenance[1].depth, 2);
                    assert!(matches!(
                        lineage.operations[0].kind,
                        StoredOperationKind::Generated
                    ));
                    assert_eq!(
                        lineage.operations[0].options,
                        OptionsDigest::sha256([11; 32])
                    );
                    assert_eq!(profile.resolve(lineage.parents[0]).unwrap().0, 0);
                    for (row, expected_owner, expected_provenance) in [
                        (0, CanonicalProfileOwner::Scene, 1),
                        (1, CanonicalProfileOwner::SyntheticRoot, 1),
                        (2, CanonicalProfileOwner::Node(1), 0),
                    ] {
                        assert_eq!(state.owners[row].owner, expected_owner);
                        let references = state.owners[row]
                            .attachments
                            .get(&state.attachments)
                            .unwrap();
                        assert_eq!(references.len(), 1);
                        assert_eq!(
                            profile.resolve(references[0]).unwrap().0,
                            expected_provenance
                        );
                    }
                    let entry = state.metadata_entries[0];
                    assert_eq!(
                        entry.owner,
                        CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Node(1))
                    );
                    assert_eq!(
                        entry.key.get_str(&profile.metadata.as_ref().text),
                        Some("gltf:generator_version")
                    );
                    let StoredMetadataValue::F64(range) = entry.value else {
                        panic!("f64 metadata tag changed")
                    };
                    assert_eq!(
                        range.get(&profile.metadata.as_ref().f64s),
                        Some([2.0].as_slice())
                    );
                },
            );
        });
    }

    #[test]
    fn stable_resource_authority_survives_the_actual_writer() {
        with_input(|input| {
            let resources = [ObservedResourceAuthoring::stable(
                classify_stable_resource_identity_fixture(
                    StableResourceIdentityFixture::ProfileModelV1,
                ),
            )];
            assert!(matches!(
                resources[0].stability(),
                ResourceIdentityStability::Stable { .. }
            ));
            let lineage = input.lineage();
            let input = ProfileAuthoringBatch::new(
                LineageAuthoringBatch::new(
                    &resources,
                    lineage.source_identities(),
                    lineage.provenance_nodes(),
                    lineage.owner_provenance(),
                ),
                input.metadata(),
            );
            with_retained(input, &[1], |profile| {
                let lineage = profile.state.as_ref().segments[0].lineage.as_ref();
                assert_eq!(
                    lineage.resources[0].identity.get_str(&lineage.text),
                    Some("fixtures/profile/stable-model.glb")
                );
                let StoredResourceStability::Stable {
                    owner,
                    schema,
                    version,
                } = lineage.resources[0].stability
                else {
                    panic!("lost stable authority")
                };
                assert_eq!(
                    owner.get_str(&lineage.text).unwrap(),
                    "baozi-tests:profile-authority"
                );
                assert_eq!(
                    schema.get_str(&lineage.text).unwrap(),
                    "baozi-tests:profile-resource"
                );
                assert_eq!(version.get(), 1);
            });
        });
    }

    #[test]
    fn unreachable_invalid_sources_and_provenance_rows_are_still_rejected() {
        with_input(|input| {
            let lineage = input.lineage();
            let source = lineage.source_identities()[0];
            let sources = [
                source,
                SourceIdentityAuthoring::new(
                    ResourceIdentityLocalId::new(1),
                    source.format(),
                    source.locator(),
                ),
            ];
            assert!(matches!(
                rejection(
                    with_rows(
                        input,
                        &sources,
                        lineage.provenance_nodes(),
                        lineage.owner_provenance()
                    ),
                    &[1],
                    SceneValidationLimits::default()
                ),
                ProfileAuthoringSemanticError::ResourceOutOfRange {
                    source_index: 1,
                    resource: 1,
                    resource_count: 1
                }
            ));
            let dependency = [ProvenanceLocalId::new(1)];
            for invalid in [
                ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(1)),
                ProvenanceNodeAuthoring::source_with_dependencies(
                    SourceIdentityLocalId::new(1),
                    &dependency,
                ),
            ] {
                let provenance = [
                    lineage.provenance_nodes()[0],
                    lineage.provenance_nodes()[1],
                    invalid,
                ];
                assert!(matches!(
                    rejection(
                        with_rows(
                            input,
                            lineage.source_identities(),
                            &provenance,
                            lineage.owner_provenance()
                        ),
                        &[1],
                        SceneValidationLimits::default()
                    ),
                    ProfileAuthoringSemanticError::SourceIdentityOutOfRange {
                        node: 2,
                        source_index: 1,
                        source_count: 1
                    }
                ));
            }
            let invalid = [ProvenanceLocalId::new(2)];
            let owners = [OwnerProvenanceAuthoring::new(ProfileOwner::Scene, &invalid)];
            assert!(matches!(
                rejection(
                    with_rows(
                        input,
                        lineage.source_identities(),
                        lineage.provenance_nodes(),
                        &owners
                    ),
                    &[1],
                    SceneValidationLimits::default()
                ),
                ProfileAuthoringSemanticError::ProvenanceOutOfRange {
                    usage: "owner provenance attachment",
                    provenance: 2,
                    provenance_count: 2
                }
            ));
        });
    }

    #[test]
    fn actual_dag_rejects_duplicate_forward_and_descending_parents_even_when_unattached() {
        with_input(|input| {
            let lineage = input.lineage();
            for (parents, expected) in [
                (
                    [ProvenanceLocalId::new(0), ProvenanceLocalId::new(0)],
                    "duplicate",
                ),
                (
                    [ProvenanceLocalId::new(0), ProvenanceLocalId::new(2)],
                    "self",
                ),
                (
                    [ProvenanceLocalId::new(0), ProvenanceLocalId::new(3)],
                    "forward",
                ),
                (
                    [ProvenanceLocalId::new(1), ProvenanceLocalId::new(0)],
                    "order",
                ),
                (
                    [ProvenanceLocalId::new(0), ProvenanceLocalId::new(u32::MAX)],
                    "bounds",
                ),
            ] {
                for source_node in [false, true] {
                    let child = if source_node {
                        ProvenanceNodeAuthoring::source_with_dependencies(
                            SourceIdentityLocalId::new(0),
                            &parents,
                        )
                    } else {
                        ProvenanceNodeAuthoring::operation(ProvenanceOperationAuthoring::new(
                            &OperationKind::Generated,
                            OptionsDigest::sha256([0; 32]),
                            &parents,
                            &[],
                        ))
                    };
                    let provenance = [
                        lineage.provenance_nodes()[0],
                        if source_node {
                            ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(0))
                        } else {
                            lineage.provenance_nodes()[1]
                        },
                        child,
                        ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(0)),
                    ];
                    let error = rejection(
                        with_rows(
                            input,
                            lineage.source_identities(),
                            &provenance,
                            lineage.owner_provenance(),
                        ),
                        &[1],
                        SceneValidationLimits::default(),
                    );
                    match (expected, error) {
                        (
                            "duplicate",
                            ProfileAuthoringSemanticError::DuplicateParent { node: 2, parent: 0 },
                        )
                        | (
                            "self",
                            ProfileAuthoringSemanticError::ParentNotBeforeChild {
                                node: 2,
                                parent: 2,
                            },
                        )
                        | (
                            "forward",
                            ProfileAuthoringSemanticError::ParentNotBeforeChild {
                                node: 2,
                                parent: 3,
                            },
                        )
                        | (
                            "order",
                            ProfileAuthoringSemanticError::ParentOrder { node: 2, parent: 0 },
                        )
                        | (
                            "bounds",
                            ProfileAuthoringSemanticError::ParentNotBeforeChild {
                                node: 2,
                                parent: u32::MAX,
                            },
                        ) => {}
                        pair => panic!(
                            "lost authored DAG coordinates for Source={source_node}: {pair:?}"
                        ),
                    }
                }
            }
        });
    }

    #[test]
    fn source_operation_dependency_keeps_the_authoring_cause_and_public_error_coordinates() {
        use crate::canonical_scene::store::construction::node_scene::NodeSceneConstruction;

        with_input(|input| {
            let lineage = input.lineage();
            let dependency = [ProvenanceLocalId::new(1)];
            let provenance = [
                lineage.provenance_nodes()[0],
                lineage.provenance_nodes()[1],
                ProvenanceNodeAuthoring::source_with_dependencies(
                    SourceIdentityLocalId::new(0),
                    &dependency,
                ),
            ];
            let input = with_rows(
                input,
                lineage.source_identities(),
                &provenance,
                lineage.owner_provenance(),
            );
            assert!(matches!(
                rejection(input, &[1], SceneValidationLimits::default()),
                ProfileAuthoringSemanticError::SourceParentNotSource { node: 2, parent: 1 }
            ));

            let roots = [NodeLocalId::new(0)];
            let nodes = [NodeAuthoringNode::new(
                Presence::Absent,
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            )];
            let scene = SceneAuthoringBatch::new(
                SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
                NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
                AppearanceAuthoringBatch::empty(),
                GeometryAuthoringBatch::empty(),
                DeformationAuthoringBatch::empty(),
                AnimationAuthoringBatch::empty(),
                input,
            );
            let (factory, mut operation) = operation(OperationControl::default(), u64::MAX);
            let before = operation.account().snapshot();
            let construction =
                NodeSceneConstruction::try_new(scene, SceneValidationLimits::default()).unwrap();
            let rejection = operation
                .with_output_execution(|execution| {
                    construction.materialize(
                        execution,
                        SceneConstructionPhase::Validation,
                        SceneConstructionUnit::WorkUnits,
                    )
                })
                .err()
                .expect("a Source must reject an Operation dependency before publication");
            assert!(rejection.is_authoring_rejection());
            assert!(!rejection.is_draft_built());
            assert!(rejection.runtime_error().is_none());
            let error = rejection.scene_validation_error().unwrap();
            assert!(matches!(
                error,
                crate::SceneValidationError::SourceParentNotSource { node: 2, parent: 1 }
            ));
            assert_eq!(error.domain(), crate::SceneValidationDomain::Profile);
            assert_eq!(error.code(), "profile.source-parent-not-source");
            let after = operation.account().snapshot();
            assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
            assert_eq!(
                after.live_retained_allocations(),
                before.live_retained_allocations()
            );
            drop(operation);
            assert_eq!(factory.snapshot().live_accounts(), 0);
        });
    }

    #[test]
    fn actual_owner_rows_reject_empty_duplicate_and_nonincreasing_attachments() {
        with_input(|input| {
            let lineage = input.lineage();
            let attachment = [ProvenanceLocalId::new(0)];
            let empty = [OwnerProvenanceAuthoring::new(ProfileOwner::Scene, &[])];
            assert!(matches!(
                rejection(
                    with_rows(
                        input,
                        lineage.source_identities(),
                        lineage.provenance_nodes(),
                        &empty
                    ),
                    &[1],
                    SceneValidationLimits::default()
                ),
                ProfileAuthoringSemanticError::EmptyOwnerProvenance {
                    owner: CanonicalProfileOwner::Scene
                }
            ));
            let duplicate = [OwnerProvenanceAuthoring::new(ProfileOwner::Scene, &attachment); 2];
            assert!(matches!(
                rejection(
                    with_rows(
                        input,
                        lineage.source_identities(),
                        lineage.provenance_nodes(),
                        &duplicate
                    ),
                    &[1],
                    SceneValidationLimits::default()
                ),
                ProfileAuthoringSemanticError::DuplicateOwnerProvenance {
                    owner: CanonicalProfileOwner::Scene
                }
            ));
            for attachments in [
                [ProvenanceLocalId::new(1), ProvenanceLocalId::new(0)],
                [ProvenanceLocalId::new(0); 2],
            ] {
                let owners = [OwnerProvenanceAuthoring::new(
                    ProfileOwner::Scene,
                    &attachments,
                )];
                assert!(
                    matches!(rejection(with_rows(input, lineage.source_identities(), lineage.provenance_nodes(), &owners), &[1], SceneValidationLimits::default()),
                    ProfileAuthoringSemanticError::OwnerProvenanceOrder { owner: CanonicalProfileOwner::Scene, previous, current }
                        if previous == attachments[0].index() && current == attachments[1].index())
                );
            }
        });
    }

    #[test]
    fn reordered_node_mapping_preserves_original_owner_errors_and_canonical_attachments() {
        with_input(|input| {
            let lineage = input.lineage();
            let first = [ProvenanceLocalId::new(0)];
            let second = [ProvenanceLocalId::new(1)];
            let owners = [
                OwnerProvenanceAuthoring::new(ProfileOwner::Node(NodeLocalId::new(0)), &first),
                OwnerProvenanceAuthoring::new(ProfileOwner::Scene, &first),
                OwnerProvenanceAuthoring::new(ProfileOwner::Node(NodeLocalId::new(1)), &second),
                OwnerProvenanceAuthoring::new(ProfileOwner::SyntheticRoot, &second),
            ];
            with_retained(
                with_rows(
                    input,
                    lineage.source_identities(),
                    lineage.provenance_nodes(),
                    &owners,
                ),
                &[2, 1],
                |profile| {
                    let state = profile.state.as_ref();
                    for (ordinal, expected) in [(2, 1), (3, 0)] {
                        let attachment = state.owners[ordinal]
                            .attachments
                            .get(&state.attachments)
                            .unwrap()[0];
                        assert_eq!(profile.resolve(attachment).unwrap().0, expected);
                    }
                },
            );
            let invalid = [OwnerProvenanceAuthoring::new(
                ProfileOwner::Node(NodeLocalId::new(2)),
                &first,
            )];
            assert!(
                matches!(rejection(with_rows(input, lineage.source_identities(), lineage.provenance_nodes(), &invalid), &[2, 1], SceneValidationLimits::default()),
                ProfileAuthoringSemanticError::OwnerOutOfRange { owner: ProfileOwner::Node(local) } if local == NodeLocalId::new(2))
            );
        });
    }

    #[test]
    fn evidence_order_count_and_inline_occurrences_are_checked_at_actual_writes() {
        with_input(|input| {
            let lineage = input.lineage();
            let a = OperationEvidenceSummary::new(
                NamespacedName::new("test:a").unwrap(),
                u64::MAX,
                Some(EvidenceDigest::sha256([13; 32])),
            )
            .unwrap();
            let z = OperationEvidenceSummary::new(NamespacedName::new("test:z").unwrap(), 1, None)
                .unwrap();
            assert!(
                OperationEvidenceSummary::new(NamespacedName::new("test:zero").unwrap(), 0, None)
                    .is_err()
            );
            let parents = [ProvenanceLocalId::new(0)];
            let ordered = [a.clone(), z.clone()];
            let provenance = [
                lineage.provenance_nodes()[0],
                ProvenanceNodeAuthoring::operation(ProvenanceOperationAuthoring::new(
                    &OperationKind::Generated,
                    OptionsDigest::sha256([11; 32]),
                    &parents,
                    &ordered,
                )),
            ];
            with_retained(
                with_rows(
                    input,
                    lineage.source_identities(),
                    &provenance,
                    lineage.owner_provenance(),
                ),
                &[1],
                |profile| {
                    let evidence = &profile.state.as_ref().segments[0].lineage.as_ref().evidence;
                    assert_eq!(evidence.len(), 2);
                    assert_eq!(evidence[0].occurrences.get(), u64::MAX);
                    assert_eq!(evidence[0].digest, Some(EvidenceDigest::sha256([13; 32])));
                    assert_eq!(evidence[1].occurrences.get(), 1);
                    assert_eq!(evidence[1].digest, None);
                },
            );
            for evidence in [vec![a.clone(), a.clone()], vec![z, a.clone()]] {
                let provenance = [
                    lineage.provenance_nodes()[0],
                    ProvenanceNodeAuthoring::operation(ProvenanceOperationAuthoring::new(
                        &OperationKind::Generated,
                        OptionsDigest::sha256([11; 32]),
                        &parents,
                        &evidence,
                    )),
                ];
                assert!(matches!(
                    rejection(
                        with_rows(
                            input,
                            lineage.source_identities(),
                            &provenance,
                            lineage.owner_provenance()
                        ),
                        &[1],
                        SceneValidationLimits::default()
                    ),
                    ProfileAuthoringSemanticError::EvidenceOrder {
                        node: 1,
                        evidence: 1
                    }
                ));
            }
            let evidence = vec![a; MAX_OPERATION_EVIDENCE_SUMMARIES + 1];
            let provenance = [
                lineage.provenance_nodes()[0],
                ProvenanceNodeAuthoring::operation(ProvenanceOperationAuthoring::new(
                    &OperationKind::Generated,
                    OptionsDigest::sha256([11; 32]),
                    &parents,
                    &evidence,
                )),
            ];
            assert!(
                matches!(rejection(with_rows(input, lineage.source_identities(), &provenance, lineage.owner_provenance()), &[1], SceneValidationLimits::default()),
                ProfileAuthoringSemanticError::EvidenceLimitExceeded { node: 1, actual, maximum }
                    if actual == MAX_OPERATION_EVIDENCE_SUMMARIES + 1 && maximum == MAX_OPERATION_EVIDENCE_SUMMARIES)
            );
        });
    }

    #[test]
    fn interleaved_entity_and_source_metadata_keep_independent_ordered_buckets_and_values() {
        with_input(|input| {
            let a = NamespacedName::new("test:a").unwrap();
            let z = NamespacedName::new("test:z").unwrap();
            let entries = [
                MetadataAuthoringEntry::for_source(
                    SourceIdentityLocalId::new(0),
                    &a,
                    ExtensionValueRef::String("source-a"),
                ),
                MetadataAuthoringEntry::new(
                    ProfileOwner::Node(NodeLocalId::new(0)),
                    &a,
                    ExtensionValueRef::String("node-a"),
                ),
                MetadataAuthoringEntry::new(
                    ProfileOwner::Scene,
                    &a,
                    ExtensionValueRef::String("scene-a"),
                ),
                MetadataAuthoringEntry::for_source(
                    SourceIdentityLocalId::new(0),
                    &z,
                    ExtensionValueRef::String("source-z"),
                ),
                MetadataAuthoringEntry::new(
                    ProfileOwner::Scene,
                    &z,
                    ExtensionValueRef::String("scene-z"),
                ),
                MetadataAuthoringEntry::new(
                    ProfileOwner::Node(NodeLocalId::new(0)),
                    &z,
                    ExtensionValueRef::String("node-z"),
                ),
            ];
            with_retained(
                input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                &[1],
                |profile| {
                    let state = profile.state.as_ref();
                    let payload = profile.metadata.as_ref();
                    let actual: Vec<_> = state
                        .metadata_entries
                        .iter()
                        .map(|entry| {
                            let StoredMetadataValue::String(value) = entry.value else {
                                panic!("string tag changed")
                            };
                            (
                                entry.owner,
                                entry.key.get_str(&payload.text).unwrap(),
                                value.get_str(&payload.text).unwrap(),
                            )
                        })
                        .collect();
                    assert_eq!(
                        actual,
                        [
                            (
                                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                                "test:a",
                                "scene-a"
                            ),
                            (
                                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene),
                                "test:z",
                                "scene-z"
                            ),
                            (
                                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Node(1)),
                                "test:a",
                                "node-a"
                            ),
                            (
                                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Node(1)),
                                "test:z",
                                "node-z"
                            ),
                            (
                                CanonicalMetadataOwner::SourceObject(0),
                                "test:a",
                                "source-a"
                            ),
                            (
                                CanonicalMetadataOwner::SourceObject(0),
                                "test:z",
                                "source-z"
                            ),
                        ]
                    );
                    assert_eq!(
                        state.owners.len(),
                        3,
                        "source-object buckets never add entity provenance owners"
                    );
                    assert!(
                        state.metadata_entries[1].key.0.start()
                            > state.metadata_entries[2].key.0.start(),
                        "the fixture must exercise canonical descriptors over nonmonotone physical pools"
                    );
                },
            );
            for (bad_entry, expected) in [
                (
                    MetadataAuthoringEntry::for_source(
                        SourceIdentityLocalId::new(0),
                        &a,
                        ExtensionValueRef::Bool(true),
                    ),
                    "source-duplicate",
                ),
                (
                    MetadataAuthoringEntry::for_source(
                        SourceIdentityLocalId::new(1),
                        &a,
                        ExtensionValueRef::Bool(true),
                    ),
                    "source-bounds",
                ),
                (
                    MetadataAuthoringEntry::new(
                        ProfileOwner::Node(NodeLocalId::new(1)),
                        &a,
                        ExtensionValueRef::Bool(true),
                    ),
                    "entity-bounds",
                ),
            ] {
                let entries = [entries[0], entries[2], entries[1], bad_entry];
                let error = rejection(
                    input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                    &[1],
                    SceneValidationLimits::default(),
                );
                match (expected, error) {
                    (
                        "source-duplicate",
                        ProfileAuthoringSemanticError::DuplicateMetadataKey {
                            first: 0,
                            duplicate: 3,
                        },
                    )
                    | (
                        "source-bounds",
                        ProfileAuthoringSemanticError::MetadataSourceOutOfRange {
                            entry: 3,
                            source_index: 1,
                            source_count: 1,
                        },
                    ) => {}
                    (
                        "entity-bounds",
                        ProfileAuthoringSemanticError::OwnerOutOfRange {
                            owner: ProfileOwner::Node(local),
                        },
                    ) if local == NodeLocalId::new(1) => {}
                    pair => panic!("lost original interleaved metadata coordinates: {pair:?}"),
                }
            }
            for owner in [None, Some(ProfileOwner::Scene)] {
                let (first, last) = match owner {
                    Some(owner) => (
                        MetadataAuthoringEntry::new(owner, &z, ExtensionValueRef::U64(1)),
                        MetadataAuthoringEntry::new(owner, &a, ExtensionValueRef::U64(2)),
                    ),
                    None => (
                        MetadataAuthoringEntry::for_source(
                            SourceIdentityLocalId::new(0),
                            &z,
                            ExtensionValueRef::U64(1),
                        ),
                        MetadataAuthoringEntry::for_source(
                            SourceIdentityLocalId::new(0),
                            &a,
                            ExtensionValueRef::U64(2),
                        ),
                    ),
                };
                let entries = [
                    first,
                    MetadataAuthoringEntry::new(
                        ProfileOwner::SyntheticRoot,
                        &a,
                        ExtensionValueRef::Bool(true),
                    ),
                    last,
                ];
                let error = rejection(
                    input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                    &[1],
                    SceneValidationLimits::default(),
                );
                assert!(
                    matches!(error, ProfileAuthoringSemanticError::MetadataKeyOrder { previous: 0, entry: 2, owner: actual }
                    if actual == owner.map_or(CanonicalMetadataOwner::SourceObject(0), |_| CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene)))
                );
            }
            let duplicate = [entries[2], entries[0], entries[2]];
            assert!(matches!(
                rejection(
                    input.with_metadata(MetadataAuthoringBatch::new(&duplicate)),
                    &[1],
                    SceneValidationLimits::default()
                ),
                ProfileAuthoringSemanticError::DuplicateMetadataKey {
                    first: 0,
                    duplicate: 2
                }
            ));
        });
    }

    #[test]
    fn every_nonfinite_metadata_shape_reports_the_original_interleaved_entry() {
        with_input(|input| {
            let a = NamespacedName::new("test:a").unwrap();
            let z = NamespacedName::new("test:z").unwrap();
            for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let v2 = [Vec2::new(1.0, invalid)];
                let v3 = [Vec3::new(1.0, invalid, 3.0)];
                let v4 = [Vec4::new(1.0, 2.0, invalid, 4.0)];
                let colors = [Color::linear_rgba(1.0, 2.0, 3.0, invalid)];
                let matrices = [Mat4 {
                    cols: [[invalid, 0.0, 0.0, 0.0]; 4],
                }];
                let f64s = [f64::from(invalid)];
                for value in [
                    ExtensionValueRef::F64(f64::from(invalid)),
                    ExtensionValueRef::Vec2(v2[0]),
                    ExtensionValueRef::Vec3(v3[0]),
                    ExtensionValueRef::Vec4(v4[0]),
                    ExtensionValueRef::Color(colors[0]),
                    ExtensionValueRef::Mat4(matrices[0]),
                    ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&f64s)),
                    ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec2(&v2)),
                    ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&v3)),
                    ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec4(&v4)),
                    ExtensionValueRef::DenseArray(ExtensionArrayRef::Color(&colors)),
                    ExtensionValueRef::DenseArray(ExtensionArrayRef::Mat4(&matrices)),
                ] {
                    let entries = [
                        MetadataAuthoringEntry::new(
                            ProfileOwner::Scene,
                            &a,
                            ExtensionValueRef::Bool(true),
                        ),
                        MetadataAuthoringEntry::for_source(
                            SourceIdentityLocalId::new(0),
                            &a,
                            ExtensionValueRef::U64(1),
                        ),
                        MetadataAuthoringEntry::new(
                            ProfileOwner::Node(NodeLocalId::new(0)),
                            &a,
                            ExtensionValueRef::I64(-1),
                        ),
                        MetadataAuthoringEntry::new(ProfileOwner::Scene, &z, value),
                    ];
                    assert!(matches!(
                        rejection(
                            input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                            &[1],
                            SceneValidationLimits::default()
                        ),
                        ProfileAuthoringSemanticError::MetadataNonFinite { entry: 3 }
                    ));
                }
            }
        });
    }

    #[test]
    fn provenance_depth_is_independent_of_scene_hierarchy_limits_and_includes_unreachable_nodes() {
        with_dependency_input(|input| {
            let (factory, mut operation) = operation(OperationControl::default(), u64::MAX);
            let profile = retain(
                &mut operation,
                input,
                &[1],
                SceneValidationLimits::default()
                    .with_max_nodes(0)
                    .with_max_depth(0)
                    .with_max_provenance_depth(3),
            )
            .unwrap();
            assert_eq!(profile.state.as_ref().maximum_provenance_depth, 3);
            drop(profile);
            drop(operation);
            assert_eq!(factory.snapshot().live_accounts(), 0);
            assert!(matches!(
                rejection(
                    input,
                    &[1],
                    SceneValidationLimits::default().with_max_provenance_depth(2)
                ),
                ProfileAuthoringSemanticError::LimitExceeded {
                    limit: ProfileAuthoringLimit::Depth,
                    actual: 3,
                    maximum: 2
                }
            ));
            let lineage = input.lineage();
            let source_attachment = [ProvenanceLocalId::new(0)];
            let owner_rows: Vec<_> = lineage
                .owner_provenance()
                .iter()
                .map(|row| OwnerProvenanceAuthoring::new(row.owner(), &source_attachment))
                .collect();
            assert!(matches!(
                rejection(
                    with_rows(
                        input,
                        lineage.source_identities(),
                        lineage.provenance_nodes(),
                        &owner_rows
                    ),
                    &[1],
                    SceneValidationLimits::default().with_max_provenance_depth(2)
                ),
                ProfileAuthoringSemanticError::LimitExceeded {
                    limit: ProfileAuthoringLimit::Depth,
                    actual: 3,
                    maximum: 2
                }
            ));
        });
    }

    #[test]
    fn source_dependencies_count_toward_exact_reference_and_edge_limits() {
        with_dependency_input(|input| {
            let (factory, mut operation) = operation(OperationControl::default(), u64::MAX);
            let profile = retain(
                &mut operation,
                input,
                &[1],
                SceneValidationLimits::default()
                    .with_max_references(13)
                    .with_max_edges(13),
            )
            .expect("three source-resource links, three source identities, four parents, and three owner attachments fit exactly");
            assert_eq!(
                profile.state.as_ref().segments[0]
                    .lineage
                    .as_ref()
                    .parents
                    .len(),
                4
            );
            drop(profile);
            drop(operation);
            assert_eq!(factory.snapshot().live_accounts(), 0);

            for (limits, expected) in [
                (
                    SceneValidationLimits::default().with_max_references(12),
                    ProfileAuthoringLimit::References,
                ),
                (
                    SceneValidationLimits::default().with_max_edges(12),
                    ProfileAuthoringLimit::Edges,
                ),
            ] {
                assert!(matches!(
                    rejection(input, &[1], limits),
                    ProfileAuthoringSemanticError::LimitExceeded {
                        limit,
                        actual: 13,
                        maximum: 12,
                    } if limit == expected
                ));
            }
        });
    }

    #[test]
    fn missing_owner_coverage_is_closed_over_actual_output_with_cancellable_prefix_work() {
        const NODES: usize = 300;
        with_input(|input| {
            let lineage = input.lineage();
            let attachment = [ProvenanceLocalId::new(0)];
            let map: Vec<_> = (1..=NODES as u32).collect();
            let owners: Vec<_> = [ProfileOwner::Scene, ProfileOwner::SyntheticRoot]
                .into_iter()
                .chain((0..NODES as u32).map(|node| ProfileOwner::Node(NodeLocalId::new(node))))
                .map(|owner| OwnerProvenanceAuthoring::new(owner, &attachment))
                .collect();
            let (factory, mut operation) = operation(OperationControl::default(), u64::MAX);
            let first_missing = retain(
                &mut operation,
                with_rows(
                    input,
                    lineage.source_identities(),
                    lineage.provenance_nodes(),
                    &owners[1..],
                ),
                &map,
                SceneValidationLimits::default(),
            )
            .expect("missing coverage belongs to final relations");
            let last_missing = retain(
                &mut operation,
                with_rows(
                    input,
                    lineage.source_identities(),
                    lineage.provenance_nodes(),
                    &owners[..owners.len() - 1],
                ),
                &map,
                SceneValidationLimits::default(),
            )
            .expect("missing coverage belongs to final relations");
            let mut first = Relations::default();
            assert_eq!(
                first_missing.validate_relations(&mut first, layout(NODES)),
                Ok(Err(ProfileRelationError::MissingOwner {
                    owner: CanonicalProfileOwner::Scene
                }))
            );
            let mut last = Relations::default();
            assert_eq!(
                last_missing.validate_relations(&mut last, layout(NODES)),
                Ok(Err(ProfileRelationError::MissingOwner {
                    owner: CanonicalProfileOwner::Node(NODES as u32)
                }))
            );
            assert!(
                last.completed > first.completed + NODES as u64,
                "matched actual owners and their attachments must consume relation work"
            );
            let denied = first.completed + NODES as u64;
            let mut cancelled = Relations {
                deny_before: Some(denied),
                ..Relations::default()
            };
            assert_eq!(
                last_missing.validate_relations(&mut cancelled, layout(NODES)),
                Err(denied)
            );
            assert_eq!(cancelled.completed, denied);
            assert_eq!(last_missing.state.as_ref().owners.len(), NODES + 2);
            drop(first_missing);
            drop(last_missing);
            drop(operation);
            assert_eq!(factory.snapshot().live_accounts(), 0);
        });
    }

    #[test]
    fn missing_synthetic_root_rejects_at_final_scene_relations_as_draft_built() {
        use crate::canonical_scene::store::construction::node_scene::NodeSceneConstruction;
        with_dependency_input(|input| {
            let lineage = input.lineage();
            let owners: Vec<_> = lineage
                .owner_provenance()
                .iter()
                .copied()
                .filter(|row| row.owner() != ProfileOwner::SyntheticRoot)
                .collect();
            let input = with_rows(
                input,
                lineage.source_identities(),
                lineage.provenance_nodes(),
                &owners,
            );
            let roots = [NodeLocalId::new(0)];
            let nodes = [NodeAuthoringNode::new(
                Presence::Absent,
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Absent,
            )];
            let scene = SceneAuthoringBatch::new(
                SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
                NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
                AppearanceAuthoringBatch::empty(),
                GeometryAuthoringBatch::empty(),
                DeformationAuthoringBatch::empty(),
                AnimationAuthoringBatch::empty(),
                input,
            );
            let (factory, mut operation) = operation(OperationControl::default(), u64::MAX);
            let before = operation.account().snapshot();
            let construction =
                NodeSceneConstruction::try_new(scene, SceneValidationLimits::default()).unwrap();
            let rejection = operation
                .with_output_execution(|execution| {
                    construction.materialize(
                        execution,
                        SceneConstructionPhase::Validation,
                        SceneConstructionUnit::WorkUnits,
                    )
                })
                .err()
                .expect("missing root coverage must reject the final actual tables");
            assert!(rejection.is_draft_built());
            assert_eq!(rejection.stable_code(), 0x5343_1108);
            assert!(matches!(
                rejection.scene_validation_error(),
                Some(crate::SceneValidationError::MissingOwnerProvenance {
                    owner: crate::SceneProfileOwner::SyntheticRoot,
                })
            ));
            let after = operation.account().snapshot();
            assert!(after.total_admitted_retained_bytes() > before.total_admitted_retained_bytes());
            assert_eq!(after.live_retained_bytes(), before.live_retained_bytes());
            assert_eq!(
                after.live_retained_allocations(),
                before.live_retained_allocations()
            );
            drop(operation);
            assert_eq!(factory.snapshot().live_accounts(), 0);
        });
    }

    #[test]
    fn retained_profile_outlives_source_storage_and_releases_in_both_drop_orders() {
        for storage_first in [false, true] {
            let (factory, mut operation) = operation(OperationControl::default(), u64::MAX);
            let before = operation.account().snapshot();
            let profile = with_dependency_input(|input| {
                let key = NamespacedName::new("test:owned").unwrap();
                let value = String::from("retained 世界 😀");
                let entries = [MetadataAuthoringEntry::new(
                    ProfileOwner::Scene,
                    &key,
                    ExtensionValueRef::String(&value),
                )];
                retain(
                    &mut operation,
                    input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                    &[1],
                    SceneValidationLimits::default(),
                )
                .unwrap()
            });
            let retained = operation.account().snapshot();
            assert!(retained.live_retained_bytes() > before.live_retained_bytes());
            assert!(retained.live_retained_allocations() > before.live_retained_allocations());
            let inspect = |profile: &ProfileStorage| {
                let lineage = profile.state.as_ref().segments[0].lineage.as_ref();
                assert_eq!(lineage.provenance[2].depth, 3);
                assert!(matches!(
                    lineage.provenance[2].kind,
                    StoredProvenanceKind::Source(2)
                ));
                let parents = lineage.provenance[2].parents.get(&lineage.parents).unwrap();
                assert_eq!(parents.len(), 2);
                assert_eq!(profile.resolve(parents[0]).unwrap().0, 0);
                assert_eq!(profile.resolve(parents[1]).unwrap().0, 1);
                assert_eq!(
                    lineage.resources[0].identity.get_str(&lineage.text),
                    Some("fixtures/profile/model.glb")
                );
                let entry = profile.state.as_ref().metadata_entries[0];
                assert_eq!(
                    entry.key.get_str(&profile.metadata.as_ref().text),
                    Some("test:owned")
                );
                let StoredMetadataValue::String(range) = entry.value else {
                    panic!("string tag changed")
                };
                assert_eq!(
                    range.get_str(&profile.metadata.as_ref().text),
                    Some("retained 世界 😀")
                );
            };
            inspect(&profile);
            if storage_first {
                drop(profile);
                let released = operation.account().snapshot();
                assert_eq!(released.live_retained_bytes(), before.live_retained_bytes());
                assert_eq!(
                    released.live_retained_allocations(),
                    before.live_retained_allocations()
                );
                drop(operation);
            } else {
                drop(operation);
                assert_eq!(factory.snapshot().live_accounts(), 1);
                inspect(&profile);
                drop(profile);
            }
            assert_eq!(factory.snapshot().live_accounts(), 0);
        }
    }

    #[derive(Clone)]
    struct CancelOnPoll {
        polls: Arc<AtomicUsize>,
        at: Arc<AtomicUsize>,
    }

    impl CancellationSignal for CancelOnPoll {
        fn is_cancelled(&self) -> bool {
            self.polls.fetch_add(1, Ordering::SeqCst) + 1 >= self.at.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn actual_normalization_initialization_is_cancellable_and_releases_partial_owners() {
        const NODES: usize = 300;
        with_dependency_input(|input| {
            let key = NamespacedName::new("test:value").unwrap();
            let entries = [MetadataAuthoringEntry::new(
                ProfileOwner::Scene,
                &key,
                ExtensionValueRef::Bool(true),
            )];
            let input = input.with_metadata(MetadataAuthoringBatch::new(&entries));
            let map: Vec<_> = (1..=NODES as u32).collect();
            let polls = Arc::new(AtomicUsize::new(0));
            let signal = CancelOnPoll {
                polls: Arc::clone(&polls),
                at: Arc::new(AtomicUsize::new(usize::MAX)),
            };
            let (factory, mut baseline) = operation(
                OperationControl::default().with_cancellation(signal),
                u64::MAX,
            );
            let before_polls = polls.load(Ordering::SeqCst);
            let profile =
                retain(&mut baseline, input, &map, SceneValidationLimits::default()).unwrap();
            let total = polls.load(Ordering::SeqCst) - before_polls;
            assert!(
                total > 2,
                "the real dense output and bucket initialization must poll during work"
            );
            drop(profile);
            drop(baseline);
            assert_eq!(factory.snapshot().live_accounts(), 0);
            for at in [1, total / 2, total - 1] {
                let polls = Arc::new(AtomicUsize::new(0));
                let cancel_at = Arc::new(AtomicUsize::new(usize::MAX));
                let signal = CancelOnPoll {
                    polls: Arc::clone(&polls),
                    at: Arc::clone(&cancel_at),
                };
                let (factory, mut cancelled) = operation(
                    OperationControl::default().with_cancellation(signal),
                    u64::MAX,
                );
                let before = cancelled.account().snapshot();
                cancel_at.store(polls.load(Ordering::SeqCst) + at, Ordering::SeqCst);
                assert!(
                    matches!(
                        retain(
                            &mut cancelled,
                            input,
                            &map,
                            SceneValidationLimits::default()
                        ),
                        Err(Rejection::ProfileAuthoring(
                            ProfileAuthoringFailure::Control(RuntimeError::Control(_))
                        )) | Err(Rejection::Materialization(RuntimeError::Control(_)))
                    ),
                    "the real writer must preserve cancellation at poll {at}"
                );
                assert_eq!(
                    cancelled.account().snapshot().live_retained_bytes(),
                    before.live_retained_bytes()
                );
                assert_eq!(
                    cancelled.account().snapshot().live_retained_allocations(),
                    before.live_retained_allocations()
                );
                drop(cancelled);
                assert_eq!(factory.snapshot().live_accounts(), 0);
            }
        });
    }

    fn assert_f32_bits(actual: &[f32], expected: impl IntoIterator<Item = f32>) {
        assert_eq!(
            actual
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
            expected.into_iter().map(f32::to_bits).collect::<Vec<_>>()
        );
    }

    fn assert_value(
        profile: &ProfileStorage,
        actual: StoredMetadataValue,
        expected: ExtensionValueRef<'_>,
    ) {
        let pools = profile.metadata.as_ref();
        match (actual, expected) {
            (StoredMetadataValue::Bool(range), ExtensionValueRef::Bool(value)) => {
                assert_eq!(range.get(&pools.bools), Some([u8::from(value)].as_slice()))
            }
            (StoredMetadataValue::I64(range), ExtensionValueRef::I64(value)) => {
                assert_eq!(range.get(&pools.i64s), Some([value].as_slice()))
            }
            (StoredMetadataValue::U64(range), ExtensionValueRef::U64(value)) => {
                assert_eq!(range.get(&pools.u64s), Some([value].as_slice()))
            }
            (StoredMetadataValue::F64(range), ExtensionValueRef::F64(value)) => assert_eq!(
                range.get(&pools.f64s).unwrap()[0].to_bits(),
                value.to_bits()
            ),
            (StoredMetadataValue::String(range), ExtensionValueRef::String(value)) => {
                assert_eq!(range.get_str(&pools.text), Some(value))
            }
            (
                StoredMetadataValue::Bytes {
                    media_type,
                    payload,
                },
                ExtensionValueRef::Bytes {
                    media_type: expected_media,
                    payload: expected,
                },
            ) => {
                assert_eq!(
                    media_type.get_str(&pools.text),
                    Some(expected_media.as_str())
                );
                assert_eq!(payload.get(&pools.bytes), Some(expected));
            }
            (StoredMetadataValue::Vec2(range), ExtensionValueRef::Vec2(v)) => {
                assert_f32_bits(range.get(&pools.f32s).unwrap(), [v.x, v.y])
            }
            (StoredMetadataValue::Vec3(range), ExtensionValueRef::Vec3(v)) => {
                assert_f32_bits(range.get(&pools.f32s).unwrap(), [v.x, v.y, v.z])
            }
            (StoredMetadataValue::Vec4(range), ExtensionValueRef::Vec4(v)) => {
                assert_f32_bits(range.get(&pools.f32s).unwrap(), [v.x, v.y, v.z, v.w])
            }
            (StoredMetadataValue::Color(range), ExtensionValueRef::Color(v)) => {
                assert_f32_bits(range.get(&pools.f32s).unwrap(), [v.r, v.g, v.b, v.a])
            }
            (StoredMetadataValue::Mat4(range), ExtensionValueRef::Mat4(v)) => assert_f32_bits(
                range.get(&pools.f32s).unwrap(),
                v.cols.into_iter().flatten(),
            ),
            (
                StoredMetadataValue::BoolArray(range),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Bool(v)),
            ) => assert_eq!(
                range.get(&pools.bools).unwrap(),
                v.iter().copied().map(u8::from).collect::<Vec<_>>()
            ),
            (
                StoredMetadataValue::I64Array(range),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::I64(v)),
            ) => assert_eq!(range.get(&pools.i64s), Some(v)),
            (
                StoredMetadataValue::U64Array(range),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::U64(v)),
            ) => assert_eq!(range.get(&pools.u64s), Some(v)),
            (
                StoredMetadataValue::F64Array(range),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(v)),
            ) => assert_eq!(
                range
                    .get(&pools.f64s)
                    .unwrap()
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>(),
                v.iter().map(|value| value.to_bits()).collect::<Vec<_>>()
            ),
            (
                StoredMetadataValue::Vec2Array(range),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec2(v)),
            ) => assert_f32_bits(
                range.get(&pools.f32s).unwrap(),
                v.iter().flat_map(|v| [v.x, v.y]),
            ),
            (
                StoredMetadataValue::Vec3Array(range),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(v)),
            ) => assert_f32_bits(
                range.get(&pools.f32s).unwrap(),
                v.iter().flat_map(|v| [v.x, v.y, v.z]),
            ),
            (
                StoredMetadataValue::Vec4Array(range),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec4(v)),
            ) => assert_f32_bits(
                range.get(&pools.f32s).unwrap(),
                v.iter().flat_map(|v| [v.x, v.y, v.z, v.w]),
            ),
            (
                StoredMetadataValue::ColorArray(range),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Color(v)),
            ) => assert_f32_bits(
                range.get(&pools.f32s).unwrap(),
                v.iter().flat_map(|v| [v.r, v.g, v.b, v.a]),
            ),
            (
                StoredMetadataValue::Mat4Array(range),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Mat4(v)),
            ) => assert_f32_bits(
                range.get(&pools.f32s).unwrap(),
                v.iter().flat_map(|v| v.cols.into_iter().flatten()),
            ),
            pair => panic!("metadata value tag changed: {pair:?}"),
        }
    }

    #[test]
    fn all_twenty_metadata_tags_empty_arrays_and_exact_numeric_bits_survive_interleaved_writes() {
        with_input(|input| {
            let media = ExtensionMediaType::new("application/octet-stream").unwrap();
            let bools = [true, false, true];
            let i64s = [i64::MIN, -1, 0, i64::MAX];
            let u64s = [0, 1, u64::MAX];
            let f64s = [
                f64::from_bits(1),
                -0.0,
                f64::from_bits(0x3ff0_0000_0000_0001),
                f64::MAX,
            ];
            let v2 = [Vec2::new(-0.0, f32::from_bits(1))];
            let v3 = [Vec3::new(f32::from_bits(1), -0.0, f32::MAX)];
            let v4 = [Vec4::new(-0.0, f32::from_bits(1), -1.0, f32::MAX)];
            let colors = [Color::linear_rgba(-0.0, f32::from_bits(1), 0.5, 1.0)];
            let matrices = [Mat4 {
                cols: [[-0.0, f32::from_bits(1), f32::MAX, -1.0]; 4],
            }];
            let values = [
                ExtensionValueRef::Bool(true),
                ExtensionValueRef::I64(i64::MIN),
                ExtensionValueRef::U64(u64::MAX),
                ExtensionValueRef::F64(-0.0),
                ExtensionValueRef::String("retained 世界 😀\0"),
                ExtensionValueRef::Bytes {
                    media_type: &media,
                    payload: &[0, 255, 19, 128],
                },
                ExtensionValueRef::Vec2(v2[0]),
                ExtensionValueRef::Vec3(v3[0]),
                ExtensionValueRef::Vec4(v4[0]),
                ExtensionValueRef::Color(colors[0]),
                ExtensionValueRef::Mat4(matrices[0]),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Bool(&bools)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::I64(&i64s)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::U64(&u64s)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&f64s)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec2(&v2)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&v3)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec4(&v4)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Color(&colors)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Mat4(&matrices)),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Bool(&[])),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::I64(&[])),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::U64(&[])),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::F64(&[])),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec2(&[])),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&[])),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec4(&[])),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Color(&[])),
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Mat4(&[])),
            ];
            let keys: Vec<_> = (0..values.len())
                .map(|index| NamespacedName::new(format!("test:{index:02}")).unwrap())
                .collect();
            let entries: Vec<_> = keys
                .iter()
                .zip(values)
                .flat_map(|(key, value)| {
                    [
                        MetadataAuthoringEntry::for_source(
                            SourceIdentityLocalId::new(0),
                            key,
                            value,
                        ),
                        MetadataAuthoringEntry::new(ProfileOwner::Scene, key, value),
                    ]
                })
                .collect();
            with_retained(
                input.with_metadata(MetadataAuthoringBatch::new(&entries)),
                &[1],
                |profile| {
                    let state = profile.state.as_ref();
                    assert_eq!(state.metadata_entries.len(), 2 * values.len());
                    for (index, entry) in state.metadata_entries.iter().enumerate() {
                        assert_eq!(
                            entry.owner,
                            if index < values.len() {
                                CanonicalMetadataOwner::Entity(CanonicalProfileOwner::Scene)
                            } else {
                                CanonicalMetadataOwner::SourceObject(0)
                            }
                        );
                        assert_eq!(
                            entry.key.get_str(&profile.metadata.as_ref().text),
                            Some(keys[index % values.len()].as_str())
                        );
                        assert_value(profile, entry.value, values[index % values.len()]);
                    }
                },
            );
        });
    }

    #[test]
    fn actual_retention_work_admission_accepts_the_exact_cost_and_rejects_before_partial_effects() {
        with_dependency_input(|input| {
            let key = NamespacedName::new("test:budget").unwrap();
            let values = [Vec3::new(-0.0, f32::from_bits(1), 1.0); 128];
            let entries = [MetadataAuthoringEntry::new(
                ProfileOwner::Scene,
                &key,
                ExtensionValueRef::DenseArray(ExtensionArrayRef::Vec3(&values)),
            )];
            let input = input.with_metadata(MetadataAuthoringBatch::new(&entries));
            let counters = |operation: &mut Operation| {
                operation
                    .with_exclusive_execution(|execution| {
                        execution.work_counters(Dimension::Work as usize)
                    })
                    .unwrap()
            };
            let (factory, mut baseline) = operation(OperationControl::default(), u64::MAX);
            let before = counters(&mut baseline);
            let profile =
                retain(&mut baseline, input, &[1], SceneValidationLimits::default()).unwrap();
            let after = counters(&mut baseline);
            let attempted = after.0 - before.0;
            let consumed = after.1 - before.1;
            assert_eq!(
                attempted, consumed,
                "healthy profile work must report its actual completed actions"
            );
            assert!(
                consumed > 128 * 3,
                "real dense scalar copies are charged in addition to descriptors"
            );
            drop(profile);
            drop(baseline);
            assert_eq!(factory.snapshot().live_accounts(), 0);
            for allowed in [consumed, consumed - 1, 0] {
                let (factory, mut operation) = operation(OperationControl::default(), u64::MAX);
                let before = counters(&mut operation);
                let storage_before = operation.account().snapshot();
                operation
                    .with_exclusive_execution(|execution| {
                        execution.tighten_dimension_policy(
                            Dimension::Work as usize,
                            DimensionPolicy::counter(before.0 + allowed, before.1 + allowed),
                        )
                    })
                    .unwrap();
                let result = retain(
                    &mut operation,
                    input,
                    &[1],
                    SceneValidationLimits::default(),
                );
                if allowed == consumed {
                    let profile =
                        result.expect("the exact real operation budget must be inclusive");
                    assert_eq!(counters(&mut operation).1 - before.1, consumed);
                    drop(profile);
                } else {
                    assert!(matches!(
                        result,
                        Err(Rejection::ProfileAuthoring(
                            ProfileAuthoringFailure::Control(RuntimeError::Ledger(_))
                        )) | Err(Rejection::Materialization(RuntimeError::Ledger(_)))
                    ));
                    if allowed == 0 {
                        assert_eq!(
                            operation
                                .account()
                                .snapshot()
                                .total_admitted_retained_bytes(),
                            storage_before.total_admitted_retained_bytes(),
                            "denial before the first descriptor must not admit output storage"
                        );
                    }
                }
                let released = operation.account().snapshot();
                assert_eq!(
                    released.live_retained_bytes(),
                    storage_before.live_retained_bytes()
                );
                assert_eq!(
                    released.live_retained_allocations(),
                    storage_before.live_retained_allocations()
                );
                drop(operation);
                assert_eq!(factory.snapshot().live_accounts(), 0);
            }
        });
    }
}
