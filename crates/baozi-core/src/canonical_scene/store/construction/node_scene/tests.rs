use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use baozi_operation::{
    CancellationSignal, PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountLimits, StorePreparationFailureClass, StoreTerminalCause,
};

use crate::FormatId;
use crate::SceneValidationLimits;
use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::construction::SceneConstructionLimits;
use crate::canonical_scene::store::construction::node_scene::semantic::{
    NodeSceneProfileCursor, NodeSceneProfileStep,
};
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AppearanceAuthoringBatch, AuthoringRange, DeformationAuthoringBatch,
    GeometryAttributeAuthoring, GeometryAuthoringBatch, GeometryLogicalMeshAuthoring,
    GeometryPrimitiveAuthoring, GeometryTopologyAuthoring, LineageAuthoringBatch,
    LogicalMorphAuthoring, MetadataAuthoringBatch, MetadataAuthoringEntry, NodeAuthoringBatch,
    NodeAuthoringFailure, NodeAuthoringLimit, NodeAuthoringNode, NodeAuthoringSemanticError,
    NodeLocalId, NodeParent, ObservedResourceAuthoring, OwnerProvenanceAuthoring, Presence,
    PrimitiveDeformationAuthoring, ProfileAuthoringBatch, ProfileOwner, ProvenanceLocalId,
    ProvenanceNodeAuthoring, ResourceIdentityLocalId, SceneAuthoringBatch, SessionOpaqueReason,
    SourceIdentityAuthoring, SourceIdentityLocalId, SpatialAuthoringBatch,
};
use crate::entity::AuthoredTransform;
use crate::extension::ExtensionValueRef;
use crate::identity::SceneGenerationId;
use crate::math::{Mat4, Quat, Vec3};
use crate::namespaced::NamespacedName;
use crate::provenance::{ResourceIdentity, SourceObjectKind, SourceObjectLocator};
use crate::scene_space::SceneSpace;

use super::materialization::test_scene_authoring_batch;
use super::{
    NODE_SCENE_GEOMETRY_AUTHORING_REJECTION_CODE, NODE_SCENE_NODE_AUTHORING_REJECTION_CODE,
    NodeSceneBuildFaults, NodeSceneConstructionRejection, NodeSceneConstructionTerminal,
    NodeSceneDraftBuild, NodeSceneTestTransaction, PendingNodeSceneDraft, SceneDirectCompletion,
};

mod direct_completion;
mod gltf_capability;
mod index_invariants;
mod obj_capability;
mod profile_closure;
mod public_animation_read;
mod public_base_pose;
mod public_metadata_read;
mod public_provenance_read;
mod storage_scale;

fn exhaust_profile_for_test(profile: &mut NodeSceneProfileCursor<'_>) {
    while !matches!(
        profile.step_resource().expect("profile resource step"),
        NodeSceneProfileStep::End
    ) {}
    while !matches!(
        profile.step_source().expect("profile source step"),
        NodeSceneProfileStep::End
    ) {}
    while !matches!(
        profile.step_provenance().expect("profile provenance step"),
        NodeSceneProfileStep::End
    ) {}
    while !matches!(
        profile.step_evidence().expect("profile evidence step"),
        NodeSceneProfileStep::End
    ) {}
    while profile.next_owner().expect("profile owner read").is_some() {}
    while profile
        .next_metadata_entry()
        .expect("profile metadata read")
        .is_some()
    {}
}

pub(in crate::canonical_scene::store) use gltf_capability::{
    build_gltf_capability_scene_for_probe, project_gltf_facade_observation_v1_for_probe,
};

const SINGLE_TRS_ROOTS: [NodeLocalId; 1] = [NodeLocalId::new(0)];
const SINGLE_TRS_NODES: [NodeAuthoringNode; 1] = [NodeAuthoringNode::new(
    Presence::Absent,
    AuthoredTransform::identity_trs(),
    Presence::Absent,
    Presence::Absent,
)];

const PROFILE_SOURCE_PROVENANCE: [ProvenanceLocalId; 1] = [ProvenanceLocalId::new(0)];

struct ProfileFixtureVocabulary {
    resource: ResourceIdentity,
    format: FormatId,
    locator: SourceObjectLocator,
}

fn profile_fixture_vocabulary() -> &'static ProfileFixtureVocabulary {
    static VOCABULARY: OnceLock<ProfileFixtureVocabulary> = OnceLock::new();
    VOCABULARY.get_or_init(|| ProfileFixtureVocabulary {
        resource: ResourceIdentity::new("fixtures/node-scene/input")
            .expect("test profile resource identity"),
        format: FormatId::new("org.baozi.fixture").expect("test profile format"),
        locator: SourceObjectLocator::indexed(SourceObjectKind::Document, 0),
    })
}

pub(super) struct ProfileFixture {
    resources: [ObservedResourceAuthoring<'static>; 1],
    sources: [SourceIdentityAuthoring<'static>; 1],
    provenance: [ProvenanceNodeAuthoring<'static>; 1],
    owners: Vec<OwnerProvenanceAuthoring<'static>>,
}

impl ProfileFixture {
    pub(super) fn batch(&self) -> ProfileAuthoringBatch<'_> {
        self.batch_with_metadata(MetadataAuthoringBatch::empty())
    }

    pub(super) fn batch_with_metadata<'fixture>(
        &'fixture self,
        metadata: MetadataAuthoringBatch<'fixture>,
    ) -> ProfileAuthoringBatch<'fixture> {
        ProfileAuthoringBatch::new(
            LineageAuthoringBatch::new(
                &self.resources,
                &self.sources,
                &self.provenance,
                &self.owners,
            ),
            metadata,
        )
    }
}

pub(super) fn profile_fixture(
    spatial: SpatialAuthoringBatch<'_>,
    nodes: NodeAuthoringBatch<'_>,
    appearance: AppearanceAuthoringBatch<'_>,
    geometry: GeometryAuthoringBatch<'_>,
    deformation: DeformationAuthoringBatch<'_>,
    animation: AnimationAuthoringBatch<'_>,
) -> ProfileFixture {
    let vocabulary = profile_fixture_vocabulary();
    let mut owners = vec![ProfileOwner::Scene, ProfileOwner::SyntheticRoot];
    owners.extend(nodes.nodes().iter().enumerate().map(|(index, _)| {
        ProfileOwner::Node(NodeLocalId::new(
            u32::try_from(index).expect("test node index"),
        ))
    }));
    owners.extend(indexed_profile_owners(
        spatial.cameras().len(),
        ProfileOwner::Camera,
    ));
    owners.extend(indexed_profile_owners(
        spatial.lights().len(),
        ProfileOwner::Light,
    ));
    owners.extend(indexed_profile_owners(
        appearance.images().len(),
        ProfileOwner::Image,
    ));
    owners.extend(indexed_profile_owners(
        appearance.samplers().len(),
        ProfileOwner::Sampler,
    ));
    owners.extend(indexed_profile_owners(
        appearance.textures().len(),
        ProfileOwner::Texture,
    ));
    owners.extend(indexed_profile_owners(
        appearance.bindings().len(),
        ProfileOwner::TextureBinding,
    ));
    owners.extend(indexed_profile_owners(
        appearance.materials().len(),
        ProfileOwner::Material,
    ));
    owners.extend(indexed_profile_owners(
        geometry.logical_meshes().len(),
        ProfileOwner::LogicalMesh,
    ));
    owners.extend(indexed_profile_owners(
        geometry.primitives().len(),
        ProfileOwner::Primitive,
    ));
    owners.extend(indexed_profile_owners(
        geometry.attributes().len(),
        ProfileOwner::Attribute,
    ));
    owners.extend(indexed_profile_owners(
        geometry.mesh_instances().len(),
        ProfileOwner::MeshInstance,
    ));
    owners.extend(indexed_profile_owners(
        deformation.skins().len(),
        ProfileOwner::Skin,
    ));
    owners.extend(indexed_profile_owners(
        deformation.morph_target_definitions().len(),
        ProfileOwner::MorphDefinition,
    ));
    let morph_delta_count = deformation
        .primitives()
        .iter()
        .flat_map(|primitive| primitive.morph_targets())
        .map(|target| target.deltas().len())
        .sum();
    owners.extend(indexed_profile_owners(
        morph_delta_count,
        ProfileOwner::MorphDelta,
    ));
    owners.extend(indexed_profile_owners(
        animation.clips().len(),
        ProfileOwner::AnimationClip,
    ));
    owners.extend(indexed_profile_owners(
        animation.channels().len(),
        ProfileOwner::AnimationChannel,
    ));

    ProfileFixture {
        resources: [ObservedResourceAuthoring::session_opaque(
            &vocabulary.resource,
            SessionOpaqueReason::CallerLabel,
        )],
        sources: [SourceIdentityAuthoring::new(
            ResourceIdentityLocalId::new(0),
            &vocabulary.format,
            &vocabulary.locator,
        )],
        provenance: [ProvenanceNodeAuthoring::source(SourceIdentityLocalId::new(
            0,
        ))],
        owners: owners
            .into_iter()
            .map(|owner| OwnerProvenanceAuthoring::new(owner, &PROFILE_SOURCE_PROVENANCE))
            .collect(),
    }
}

fn indexed_profile_owners(
    len: usize,
    owner: impl Fn(u32) -> ProfileOwner,
) -> impl Iterator<Item = ProfileOwner> {
    (0..len).map(move |index| owner(u32::try_from(index).expect("test profile owner index")))
}

#[derive(Clone)]
struct CancelOnSignalPoll {
    polls: Arc<AtomicUsize>,
    cancel_on: Arc<AtomicUsize>,
}

impl CancelOnSignalPoll {
    fn new() -> Self {
        Self {
            polls: Arc::new(AtomicUsize::new(0)),
            cancel_on: Arc::new(AtomicUsize::new(usize::MAX)),
        }
    }

    fn polls(&self) -> usize {
        self.polls.load(Ordering::Acquire)
    }

    fn cancel_after_additional_polls(&self, additional: usize) {
        self.cancel_on.store(
            self.polls()
                .checked_add(additional)
                .expect("test cancellation poll threshold"),
            Ordering::Release,
        );
    }
}

impl CancellationSignal for CancelOnSignalPoll {
    fn is_cancelled(&self) -> bool {
        let poll = self.polls.fetch_add(1, Ordering::AcqRel) + 1;
        poll >= self.cancel_on.load(Ordering::Acquire)
    }
}

pub(super) fn test_limits() -> SceneConstructionLimits {
    SceneConstructionLimits {
        operation_live_bytes: u64::MAX,
        dimension_live_bytes: u64::MAX,
        attempted_work: u64::MAX,
        consumed_work: u64::MAX,
    }
}

pub(super) fn test_factory() -> PhysicalStorageAccountFactory {
    PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 16)
            .expect("node Scene test factory limits"),
    )
    .expect("node Scene test factory")
}

fn test_limits_with_work(work: u64) -> SceneConstructionLimits {
    SceneConstructionLimits {
        attempted_work: work,
        consumed_work: work,
        ..test_limits()
    }
}

pub(super) fn single_trs_batch() -> NodeAuthoringBatch<'static> {
    NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &SINGLE_TRS_NODES)
}

fn finish_node_batch(
    account: baozi_operation::PhysicalStorageAccount,
    limits: SceneConstructionLimits,
    nodes: NodeAuthoringBatch<'_>,
    validation_limits: SceneValidationLimits,
) -> NodeSceneDraftBuild {
    NodeSceneTestTransaction::with_account(
        account,
        limits,
        test_scene_authoring_batch(nodes),
        validation_limits,
    )
    .expect("node Scene input must be admitted")
    .finish_draft()
    .expect("node Scene construction must retain its typed candidate or direct rejection")
}

fn finish_node_batch_with_faults(
    account: baozi_operation::PhysicalStorageAccount,
    limits: SceneConstructionLimits,
    nodes: NodeAuthoringBatch<'_>,
    validation_limits: SceneValidationLimits,
    faults: NodeSceneBuildFaults,
) -> NodeSceneDraftBuild {
    NodeSceneTestTransaction::with_account(
        account,
        limits,
        test_scene_authoring_batch(nodes),
        validation_limits,
    )
    .expect("node Scene input must be admitted")
    .finish_draft_with_faults(faults)
    .expect("node Scene construction must retain its typed candidate or direct rejection")
}

fn finish_node_batch_with_cancellation(
    account: baozi_operation::PhysicalStorageAccount,
    limits: SceneConstructionLimits,
    nodes: NodeAuthoringBatch<'_>,
    validation_limits: SceneValidationLimits,
    cancellation: impl CancellationSignal,
) -> NodeSceneDraftBuild {
    NodeSceneTestTransaction::with_account_and_cancellation(
        account,
        limits,
        test_scene_authoring_batch(nodes),
        validation_limits,
        cancellation,
    )
    .expect("cancellable node Scene input must be admitted")
    .finish_draft()
    .expect("cancellable Scene construction must retain its typed candidate or direct rejection")
}

fn parent(node: u32, child_ordinal: u32) -> Presence<NodeParent> {
    Presence::Present(NodeParent::new(NodeLocalId::new(node), child_ordinal))
}

pub(super) fn test_account(
    factory: &PhysicalStorageAccountFactory,
    max_live_allocations: u64,
) -> baozi_operation::PhysicalStorageAccount {
    factory
        .try_create_account(
            PhysicalStorageAccountLimits::new(u64::MAX, max_live_allocations)
                .expect("node Scene test account limits"),
        )
        .expect("node Scene test account")
}

pub(super) fn successful_parts(
    terminal: NodeSceneConstructionTerminal,
) -> super::NodeSceneSuccessParts {
    match terminal {
        NodeSceneConstructionTerminal::Success(parts) => parts,
        NodeSceneConstructionTerminal::Rejected(failure) => {
            panic!(
                "valid node Scene rejected: class={:?}, code={}, store={:?}",
                terminal_failure_class(failure.terminal_cause),
                terminal_failure_code(failure.terminal_cause),
                failure.snapshot.as_ref().dimension(0),
            )
        }
    }
}

fn rejected_scene(terminal: NodeSceneConstructionTerminal) -> SceneDirectCompletion {
    match terminal {
        NodeSceneConstructionTerminal::Success(_) => {
            panic!("rejected node Scene must not publish typed storage")
        }
        NodeSceneConstructionTerminal::Rejected(failure) => failure,
    }
}

fn assert_released(failure: SceneDirectCompletion, factory: &PhysicalStorageAccountFactory) {
    assert!(failure.scene.is_none());
    assert_eq!(failure.snapshot.as_ref().active_reservations(), 0);
    assert_eq!(failure.snapshot.as_ref().current_live_bytes(), 0);
    drop(failure);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

fn terminal_failure_code(cause: StoreTerminalCause) -> u32 {
    match cause {
        StoreTerminalCause::Failure(cause) => cause.code(),
        StoreTerminalCause::Success => panic!("rejected Scene must retain its original cause"),
    }
}

fn terminal_failure_class(cause: StoreTerminalCause) -> StorePreparationFailureClass {
    match cause {
        StoreTerminalCause::Failure(cause) => cause.class(),
        StoreTerminalCause::Success => panic!("rejected Scene must retain its original cause"),
    }
}

fn matrix_transform(translation_x: f32) -> AuthoredTransform {
    AuthoredTransform::try_matrix(Mat4 {
        cols: [
            [1.0, -0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [translation_x, 2.0, -3.0, 1.0],
        ],
    })
    .expect("finite affine authored matrix")
}

fn trs_transform(translation_x: f32) -> AuthoredTransform {
    AuthoredTransform::try_trs(
        Vec3::new(translation_x, -0.0, 3.5),
        Quat::IDENTITY,
        Vec3::new(1.0, 2.0, 0.5),
    )
    .expect("valid authored TRS")
}

fn finish_draft_from_local_authoring_vecs(
    account: baozi_operation::PhysicalStorageAccount,
) -> NodeSceneDraftBuild {
    let roots = vec![NodeLocalId::new(0)];
    let nodes = vec![NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )];
    finish_node_batch(
        account,
        test_limits(),
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        SceneValidationLimits::default(),
    )
}

fn pending_candidate_from_local_authoring_vecs(
    account: baozi_operation::PhysicalStorageAccount,
) -> PendingNodeSceneDraft {
    match finish_draft_from_local_authoring_vecs(account) {
        NodeSceneDraftBuild::Draft { owner } => owner,
        NodeSceneDraftBuild::Failure { .. } => {
            panic!("valid materialization must retain its canonical candidate")
        }
    }
}

#[test]
fn dropping_a_typed_candidate_releases_all_retained_storage() {
    let factory = test_factory();

    let build = finish_node_batch(
        test_account(&factory, 256),
        test_limits(),
        single_trs_batch(),
        SceneValidationLimits::default(),
    );

    let NodeSceneDraftBuild::Draft { owner } = &build else {
        panic!("valid typed candidate must materialize");
    };
    assert!(
        owner
            .operation
            .account()
            .snapshot()
            .live_retained_allocations()
            > 0
    );

    drop(build);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn accepted_direct_candidate_keeps_typed_owners_and_generation_after_input_drop() {
    let factory = test_factory();

    let generation_source = AtomicU64::new(0);
    let mut expected_generation = None;
    let owner = pending_candidate_from_local_authoring_vecs(test_account(&factory, 256));
    let expected_nodes = owner
        .candidate
        .candidate
        .tables
        .nodes
        .as_ref()
        .nodes
        .as_ptr();
    let completed = owner
        .complete_with_generation_source(|| {
            let generation = SceneGenerationId::reserve_from(&generation_source)?;
            expected_generation = Some(generation.id());
            Ok(generation)
        })
        .expect("accepted candidate must publish after the source buffers are dropped");
    let parts = successful_parts(completed);
    assert_eq!(parts.scene.read_nodes().nodes.as_ptr(), expected_nodes);
    assert_eq!(Some(parts.scene.generation()), expected_generation);
    let semantic = parts
        .scene
        .semantic_view()
        .expect("accepted Scene semantic view");
    assert_eq!(semantic.node_count(), 1);
    assert_eq!(semantic.root_count(), 1);
    assert_eq!(generation_source.load(Ordering::Relaxed), 1);
    drop(parts);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn source_ordered_forest_materializes_canonical_graph_and_preserves_authored_bits() {
    let factory = test_factory();

    let generation_source = AtomicU64::new(0);
    let generation_before = SceneGenerationId::reserve_from(&generation_source)
        .expect("generation before node Scene construction")
        .into_id();
    let transforms = [
        matrix_transform(-4.0),
        trs_transform(1.0),
        trs_transform(2.0),
        matrix_transform(4.0),
        trs_transform(5.0),
    ];
    let nodes = [
        NodeAuthoringNode::new(
            parent(3, 1),
            transforms[0],
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            Presence::Absent,
            transforms[1],
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            parent(3, 0),
            transforms[2],
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            Presence::Absent,
            transforms[3],
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            parent(1, 0),
            transforms[4],
            Presence::Absent,
            Presence::Absent,
        ),
    ];
    let roots = [NodeLocalId::new(3), NodeLocalId::new(1)];
    {
        let build = finish_node_batch(
            test_account(&factory, 256),
            test_limits(),
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
            SceneValidationLimits::default(),
        );
        let NodeSceneDraftBuild::Draft { owner } = build else {
            panic!("valid source-ordered forest must retain a draft before publication")
        };
        let completed = owner
            .complete_with_generation_source(|| SceneGenerationId::reserve_from(&generation_source))
            .expect("valid source-ordered forest must prepare");
        let parts = successful_parts(completed);
        let generation_after = SceneGenerationId::reserve_from(&generation_source)
            .expect("generation after node Scene construction")
            .into_id();

        let semantic = parts
            .scene
            .semantic_view()
            .expect("source-ordered forest semantic view");
        assert_eq!(semantic.node_count(), 5);
        assert_eq!(semantic.root_count(), 2);
        let profile = parts.scene.tables.profile.state.as_ref();
        assert_eq!(profile.segments.len(), 1);
        assert_eq!(profile.owners.len(), 7);
        assert_eq!(profile.attachments.len(), 7);
        assert!(generation_before < parts.scene.generation());
        assert!(parts.scene.generation() < generation_after);
        assert_eq!(generation_source.load(Ordering::Relaxed), 3);
        let mut cursor = semantic
            .into_cursor()
            .expect("source-ordered forest semantic cursor");
        let mut roots = cursor.take_roots().expect("source-ordered forest roots");
        assert_eq!(roots.declared_count(), 2);
        assert_eq!(roots.next().expect("first root"), Some(0));
        assert_eq!(roots.next().expect("second root"), Some(1));
        assert_eq!(roots.next().expect("root cursor exhaustion"), None);

        let expected_children: [&[usize]; 5] = [&[2, 3], &[4], &[], &[], &[]];
        for (expected_source, expected_children) in expected_children.into_iter().enumerate() {
            let node = cursor
                .next_node()
                .expect("source-ordered forest node read")
                .expect("source-ordered forest node count");
            assert_eq!(node.source_index(), expected_source);
            assert_eq!(node.child_count(), expected_children.len());
            let mut children = node.into_children();
            for &expected_child in expected_children {
                assert_eq!(
                    children.next().expect("source-ordered child read"),
                    Some(expected_child)
                );
            }
            assert_eq!(
                children.next().expect("source-ordered child exhaustion"),
                None
            );
        }
        assert!(
            cursor
                .next_node()
                .expect("source-node cursor exhaustion")
                .is_none()
        );

        let canonical_local_order = [3, 1, 2, 0, 4];
        for (canonical_source, local) in canonical_local_order.into_iter().enumerate() {
            let inspected = parts
                .scene
                .semantic_authored_transform_at(canonical_source)
                .expect("canonical authored transform")
                .authored_transform();
            assert!(inspected.has_same_authored_bits(transforms[local]));
        }
        let ledger = parts.report.snapshot.as_ref();
        assert_eq!(parts.report.terminal_cause, StoreTerminalCause::Success);
        assert_eq!(ledger.current_live_bytes(), 0);
        assert!(ledger.peak_live_bytes() > 0);
        assert_eq!(ledger.active_reservations(), 0);
        let dimension = ledger.dimension(0).expect("actual Scene work dimension");
        assert!(dimension.attempted() > 0);
        assert_eq!(dimension.consumed(), dimension.attempted());
        assert_eq!(dimension.current_live_bytes(), 0);
        assert!(dimension.peak_live_bytes() > 0);

        drop(parts);
    }
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn many_primitives_materialize_into_one_typed_geometry_owner() {
    const PRIMITIVE_COUNT: usize = 12;
    const PRIMITIVES_PER_MESH: usize = PRIMITIVE_COUNT / 2;

    let factory = test_factory();

    let roots = [];
    let nodes = [];
    let position = [0.0_f32, 0.0, 0.0];
    let index = [0_u32];
    let attributes = (0..PRIMITIVE_COUNT)
        .map(|_| {
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &position,
                Presence::Absent,
            )
        })
        .collect::<Vec<_>>();
    let primitives = (0..PRIMITIVE_COUNT)
        .map(|primitive| {
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Present(&index),
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(u32::try_from(primitive).expect("test primitive index"), 1),
            )
        })
        .collect::<Vec<_>>();
    let logical_meshes = [
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
            0,
            u32::try_from(PRIMITIVES_PER_MESH).expect("test primitive count"),
        )),
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(
            u32::try_from(PRIMITIVES_PER_MESH).expect("test primitive offset"),
            u32::try_from(PRIMITIVES_PER_MESH).expect("test primitive count"),
        )),
    ];
    let logical_morphs = [
        LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]),
        LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]),
    ];
    let primitive_deformations =
        vec![PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); PRIMITIVE_COUNT];
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let node_batch = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
    let appearance = AppearanceAuthoringBatch::empty();
    let geometry = GeometryAuthoringBatch::new(&logical_meshes, &primitives, &attributes, &[]);
    let deformation =
        DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &primitive_deformations, &[]);
    let animations = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        node_batch,
        appearance,
        geometry,
        deformation,
        animations,
    );
    let input = SceneAuthoringBatch::new(
        spatial,
        node_batch,
        appearance,
        geometry,
        deformation,
        animations,
        profile.batch(),
    );

    let terminal = NodeSceneTestTransaction::with_account(
        test_account(&factory, 256),
        test_limits(),
        input,
        SceneValidationLimits::default(),
    )
    .expect("dynamic Scene attribution admission")
    .finish_draft()
    .expect("dynamic Scene attribution activation")
    .complete_for_test()
    .expect("dynamic Scene attribution publication");
    let parts = successful_parts(terminal);

    assert_eq!(
        parts.scene.read_geometry().primitives.len(),
        PRIMITIVE_COUNT
    );
    assert_eq!(
        parts.scene.read_geometry().attributes.len(),
        PRIMITIVE_COUNT
    );
    assert_eq!(
        parts.scene.read_geometry().attributes.iter().map(|attribute| {
            match attribute.payload.as_ref() {
                crate::canonical_scene::store::typed_storage::StoredAttributePayload::DenseF32(values) => values.len(),
                _ => panic!("fixture Position retains its F32 field"),
            }
        }).sum::<usize>(),
        PRIMITIVE_COUNT * 3
    );
    assert_eq!(
        parts
            .scene
            .read_geometry()
            .primitives
            .iter()
            .map(|primitive| primitive.indices().unwrap().len())
            .sum::<usize>(),
        PRIMITIVE_COUNT
    );
    let profile = parts.scene.tables.profile.state.as_ref();
    assert_eq!(profile.segments.len(), 1);
    assert_eq!(profile.lineage_counts.resources, 1);
    assert_eq!(profile.lineage_counts.sources, 1);
    assert_eq!(profile.lineage_counts.provenance, 1);
    assert_eq!(profile.owners.len(), 4 + 2 * PRIMITIVE_COUNT);
    assert_eq!(parts.report.terminal_cause, StoreTerminalCause::Success);
    assert!(parts.report.snapshot.as_ref().peak_live_bytes() > 0);
    drop(parts);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn published_primitive_id_order_matches_logical_enumeration_across_shared_edits() {
    use super::test_support::publish_space_edit_for_test;
    use crate::canonical_scene::store::production::{
        GeometryMeshInstanceAuthoring, LogicalMeshLocalId, MeshInstanceDeformationAuthoring,
    };
    use crate::space_conversion::TargetSpace;
    use crate::{
        AttributeData, AttributeElement, PrimitiveRef, SceneEntityKind, SceneLookupError,
        ValidatedScene,
    };

    let factory = test_factory();

    let position_values = [
        [11.0, 0.0, 0.0, 111.0, 0.0, 0.0],
        [12.0, 0.0, 0.0, 112.0, 0.0, 0.0],
        [21.0, 0.0, 0.0, 121.0, 0.0, 0.0],
        [22.0, 0.0, 0.0, 122.0, 0.0, 0.0],
        [31.0, 0.0, 0.0, 131.0, 0.0, 0.0],
        [32.0, 0.0, 0.0, 132.0, 0.0, 0.0],
    ];
    let attributes = position_values
        .iter()
        .enumerate()
        .map(|(index, values)| {
            if index % 2 == 0 {
                GeometryAttributeAuthoring::f32(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    values,
                    Presence::Absent,
                )
            } else {
                GeometryAttributeAuthoring::sparse_f32(
                    AttributeSemantic::Position,
                    AttributeDomain::Vertex,
                    3,
                    2,
                    &[1],
                    &values[3..],
                    &values[..3],
                )
            }
        })
        .collect::<Vec<_>>();
    let primitives = (0..6)
        .map(|index| {
            GeometryPrimitiveAuthoring::new(
                GeometryTopologyAuthoring::Points,
                Presence::Absent,
                crate::MaterialAssignment::Unspecified,
                AuthoringRange::new(index, 1),
            )
        })
        .collect::<Vec<_>>();
    let meshes = [
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 2)).with_name("earlier"),
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(2, 2)).with_name("later"),
        GeometryLogicalMeshAuthoring::new(AuthoringRange::new(4, 2)).with_name("uninstanced"),
    ];
    let instances = [
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(0), LogicalMeshLocalId::new(1)),
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(0), LogicalMeshLocalId::new(0)),
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(0), LogicalMeshLocalId::new(1)),
    ];
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[]); 3];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[]); 6];
    let instance_deformations =
        [MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent); 3];
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let nodes = single_trs_batch();
    let appearance = AppearanceAuthoringBatch::empty();
    let geometry = GeometryAuthoringBatch::new(&meshes, &primitives, &attributes, &instances);
    let deformation = DeformationAuthoringBatch::new(
        &[],
        &[],
        &logical_morphs,
        &primitive_deformations,
        &instance_deformations,
    );
    let animation = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(spatial, nodes, appearance, geometry, deformation, animation);
    let parts = successful_parts(
        NodeSceneTestTransaction::with_account(
            test_account(&factory, 256),
            test_limits(),
            SceneAuthoringBatch::new(
                spatial,
                nodes,
                appearance,
                geometry,
                deformation,
                animation,
                profile.batch(),
            ),
            SceneValidationLimits::default(),
        )
        .expect("primitive order fixture admission")
        .finish_draft()
        .expect("primitive order fixture activation")
        .complete_for_test()
        .expect("primitive order fixture publication"),
    );
    let source = ValidatedScene::from_node_scene(parts.scene);
    let edited =
        publish_space_edit_for_test(&source, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
    let destination = edited.scene;
    assert_ne!(source.generation(), destination.generation());
    let super::edit::transaction::SceneEditEvidence::SpaceConversion(evidence) =
        &edited.report.evidence
    else {
        panic!("the shared geometry fixture must retain its actual space evidence")
    };
    assert_eq!(evidence.input_generation(), source.generation());
    assert_eq!(evidence.output_generation(), destination.generation());
    assert!(
        destination
            .roots()
            .next()
            .expect("edited root")
            .authored_transform()
            .has_same_authored_bits(AuthoredTransform::identity_trs())
    );
    assert!(std::ptr::eq(
        source.as_node_scene().read_geometry(),
        destination.as_node_scene().read_geometry(),
    ));

    let expected_order = [11.0, 12.0, 21.0, 22.0, 31.0, 32.0];
    let position_order = |primitives: &[PrimitiveRef<'_>]| {
        primitives
            .iter()
            .map(|primitive| {
                let Some(AttributeElement::F32(values)) = primitive
                    .positions()
                    .expect("authored positions")
                    .element(0)
                else {
                    panic!("the first authored position must be F32");
                };
                values[0]
            })
            .collect::<Vec<_>>()
    };
    for (scene, other) in [(&source, &destination), (&destination, &source)] {
        let ordered = scene
            .meshes()
            .flat_map(|mesh| mesh.primitives())
            .collect::<Vec<_>>();
        assert_eq!(scene.mesh_count(), 3);
        assert_eq!(scene.primitive_count(), 6);
        assert_eq!(
            scene.meshes().map(|mesh| mesh.name()).collect::<Vec<_>>(),
            [Some("earlier"), Some("later"), Some("uninstanced")],
        );
        assert!(scene.meshes().all(|mesh| mesh.primitive_count() == 2));
        assert_eq!(position_order(&ordered), expected_order);
        assert!(ordered[0].id() < ordered[1].id());
        assert!(
            ordered[1].id() < ordered[2].id(),
            "earlier mesh local one must precede later mesh local zero",
        );
        assert!(ordered.windows(2).all(|pair| pair[0].id() < pair[1].id()));
        for (index, primitive) in ordered.iter().enumerate() {
            let id = primitive.id();
            assert_eq!(
                scene.primitive(id).expect("Scene lookup round trip").id(),
                id
            );
            assert_eq!(
                primitive
                    .mesh()
                    .primitive(id)
                    .expect("mesh lookup round trip")
                    .id(),
                id,
            );
            let positions = primitive.positions().expect("authored positions");
            assert_eq!(positions.len(), 2);
            assert_eq!(
                positions.element(1),
                Some(AttributeElement::F32(&[
                    expected_order[index] + 100.0,
                    0.0,
                    0.0,
                ])),
            );
            if index % 2 == 0 {
                assert!(matches!(positions.data(), AttributeData::DenseF32 { .. }));
            } else {
                assert!(matches!(positions.data(), AttributeData::SparseF32 { .. }));
            }
        }
        let mut scrambled = [4, 1, 3, 0, 5, 2].map(|index| {
            scene
                .primitive(ordered[index].id())
                .expect("scrambled reader lookup")
        });
        scrambled.sort_unstable_by_key(|primitive| primitive.id());
        assert_eq!(position_order(&scrambled), expected_order);
        assert!(
            scrambled
                .iter()
                .zip(&ordered)
                .all(|(actual, expected)| actual.id() == expected.id())
        );

        let placed_meshes = scene
            .mesh_instances()
            .map(|instance| instance.mesh())
            .collect::<Vec<_>>();
        assert_eq!(
            placed_meshes
                .iter()
                .map(|mesh| mesh.name())
                .collect::<Vec<_>>(),
            [Some("later"), Some("earlier"), Some("later")],
        );
        assert!(
            placed_meshes[0]
                .primitives()
                .zip(placed_meshes[2].primitives())
                .all(|(first, repeated)| first.id() == repeated.id())
        );
        for foreign in other.meshes().flat_map(|mesh| mesh.primitives()) {
            assert!(matches!(
                scene.primitive(foreign.id()),
                Err(SceneLookupError::GenerationMismatch {
                    kind: SceneEntityKind::Primitive,
                    expected,
                    actual,
                }) if expected == scene.generation() && actual == other.generation()
            ));
        }
    }
    drop(source);
    drop(parts.report);
    assert_eq!(
        position_order(
            &destination
                .meshes()
                .flat_map(|mesh| mesh.primitives())
                .collect::<Vec<_>>()
        ),
        expected_order,
    );
    drop(destination);
    drop(edited.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn present_empty_scene_publishes_all_domains() {
    let factory = test_factory();

    let roots = [];
    let nodes = [];
    let terminal = finish_node_batch(
        test_account(&factory, 256),
        test_limits(),
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        SceneValidationLimits::default(),
    )
    .complete_for_test()
    .expect("present empty node Scene must publish");
    let parts = successful_parts(terminal);
    let semantic = parts
        .scene
        .semantic_view()
        .expect("present-empty Scene semantic view");

    assert_eq!(semantic.node_count(), 0);
    assert_eq!(semantic.root_count(), 0);
    assert!(parts.scene.read_geometry().primitives.is_empty());
    let profile = parts.scene.tables.profile.state.as_ref();
    assert_eq!(profile.segments.len(), 1);
    assert_eq!(profile.owners.len(), 2);
    assert_eq!(profile.attachments.len(), 2);
    assert!(profile.metadata_entries.is_empty());
    let mut cursor = semantic
        .into_cursor()
        .expect("present-empty Scene semantic cursor");
    let mut roots = cursor.take_roots().expect("present-empty Scene roots");
    assert_eq!(roots.next().expect("empty root cursor"), None);
    assert!(cursor.next_node().expect("empty node cursor").is_none());
    assert!(parts.scene.semantic_authored_transform_at(0).is_err());

    drop(parts);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn typed_canonical_byte_limit_rejection_preserves_the_node_domain_error() {
    let factory = test_factory();

    use crate::canonical_scene::store::typed_storage::{NodeStorage, StoredNode, StoredNodeIndex};
    let node_bytes = (std::mem::size_of::<NodeStorage>()
        + 2 * std::mem::size_of::<StoredNode>()
        + std::mem::size_of::<StoredNodeIndex>()) as u64;
    let failure = {
        let build = finish_node_batch(
            test_account(&factory, 256),
            test_limits(),
            single_trs_batch(),
            SceneValidationLimits::default().with_max_canonical_bytes(node_bytes - 1),
        );
        let NodeSceneDraftBuild::Failure {
            authoring_rejection: Some(rejection),
            completed,
        } = build
        else {
            panic!("one byte below the canonical requirement must reject authoring")
        };
        assert!(
            matches!(
                &rejection,
                NodeSceneConstructionRejection::NodeAuthoring(NodeAuthoringFailure::Semantic(
                    NodeAuthoringSemanticError::LimitExceeded {
                        limit: NodeAuthoringLimit::CanonicalBytes,
                        actual,
                        maximum,
                    }
                ))
                    if *actual == node_bytes && *maximum == node_bytes - 1
            ),
            "unexpected canonical-byte rejection: {rejection:#?}"
        );
        let failure = rejected_scene(NodeSceneConstructionTerminal::from_completion(completed));
        assert_eq!(
            terminal_failure_code(failure.terminal_cause),
            NODE_SCENE_NODE_AUTHORING_REJECTION_CODE
        );
        assert!(failure.scene.is_none());
        failure
    };
    assert_released(failure, &factory);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn cancelled_authoring_preserves_control_as_the_terminal_first_cause() {
    let factory = test_factory();

    let cancellation = CancelOnSignalPoll::new();
    cancellation.cancel_after_additional_polls(1);
    let failure = {
        let build = finish_node_batch_with_cancellation(
            test_account(&factory, 256),
            test_limits(),
            single_trs_batch(),
            SceneValidationLimits::default(),
            cancellation.clone(),
        );
        let NodeSceneDraftBuild::Failure {
            authoring_rejection: None,
            completed,
        } = build
        else {
            panic!("cancelled authoring must publish its control first cause")
        };
        let failure = rejected_scene(NodeSceneConstructionTerminal::from_completion(completed));
        assert_eq!(
            terminal_failure_class(failure.terminal_cause),
            StorePreparationFailureClass::Control
        );
        failure
    };
    assert_released(failure, &factory);
}

fn assert_nonfinite_geometry_rejection(
    attributes: &[GeometryAttributeAuthoring<'_>],
    attribute: usize,
    scalar: usize,
) {
    let factory = test_factory();

    let roots = [];
    let nodes = [];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, u32::try_from(attributes.len()).unwrap()),
    )];
    let logical_meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let logical_morphs = [LogicalMorphAuthoring::new(AuthoringRange::new(0, 0), &[])];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(Presence::Absent, &[])];
    let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
    let node_batch = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
    let appearance = AppearanceAuthoringBatch::empty();
    let geometry = GeometryAuthoringBatch::new(&logical_meshes, &primitives, attributes, &[]);
    let deformation =
        DeformationAuthoringBatch::new(&[], &[], &logical_morphs, &primitive_deformations, &[]);
    let animations = AnimationAuthoringBatch::empty();
    let profile = profile_fixture(
        spatial,
        node_batch,
        appearance,
        geometry,
        deformation,
        animations,
    );
    let input = SceneAuthoringBatch::new(
        spatial,
        node_batch,
        appearance,
        geometry,
        deformation,
        animations,
        profile.batch(),
    );
    let failure = {
        let build = NodeSceneTestTransaction::with_account(
            test_account(&factory, 256),
            test_limits(),
            input,
            SceneValidationLimits::default(),
        )
        .expect("geometry authoring operation")
        .finish_draft()
        .expect("invalid geometry payload must prepare an exact scoped outcome");

        let NodeSceneDraftBuild::Failure {
            authoring_rejection: Some(rejection),
            completed,
        } = build
        else {
            panic!("a rejected float write must preserve its owned semantic cause");
        };
        let rejection = super::SceneConstructionRejection::from(rejection);
        assert_eq!(
            rejection.scene_validation_error(),
            Some(crate::SceneValidationError::NonFiniteAttributeValue { attribute, scalar }),
        );
        let build = NodeSceneDraftBuild::Failure {
            authoring_rejection: Some(rejection.into_inner()),
            completed,
        };

        rejected_scene(
            build
                .complete_with_generation_source_for_test(|| {
                    panic!("a rejected float write must not reserve a Scene generation")
                })
                .expect("invalid geometry payload must publish a direct rejection"),
        )
    };
    assert_eq!(
        terminal_failure_code(failure.terminal_cause),
        NODE_SCENE_GEOMETRY_AUTHORING_REJECTION_CODE,
    );
    assert_released(failure, &factory);
}

#[test]
fn nonfinite_geometry_input_is_an_authoring_rejected_scene() {
    let positions = [0.0_f32, f32::NAN, 0.0];
    let attributes = [GeometryAttributeAuthoring::f32(
        AttributeSemantic::Position,
        AttributeDomain::Vertex,
        3,
        &positions,
        Presence::Absent,
    )];
    assert_nonfinite_geometry_rejection(&attributes, 0, 1);
}

#[test]
fn nonfinite_sparse_default_rejection_retains_source_coordinates_and_releases_partial_storage() {
    for count in [0, 1] {
        let positions = [0.0_f32; 3];
        let prefix = [16_777_217.0_f64, -0.0, f64::from_bits(1)];
        let default = [1.0_f64, f64::INFINITY, 0.0];
        let attributes = [
            GeometryAttributeAuthoring::f32(
                AttributeSemantic::Position,
                AttributeDomain::Vertex,
                3,
                &positions[..count * 3],
                Presence::Absent,
            ),
            GeometryAttributeAuthoring::f64(
                AttributeSemantic::Normal,
                AttributeDomain::Vertex,
                3,
                &prefix[..count * 3],
            ),
            GeometryAttributeAuthoring::sparse_f64(
                AttributeSemantic::Custom(
                    crate::attribute::CustomAttributeSemantic::new("test:sparse").unwrap(),
                ),
                AttributeDomain::Vertex,
                3,
                count as u32,
                &[],
                &[],
                &default,
            ),
        ];
        assert_nonfinite_geometry_rejection(&attributes, 2, 1);
    }
}

#[test]
fn central_validator_panic_never_publishes_a_partial_scene() {
    let factory = test_factory();

    let generation_calls = AtomicUsize::new(0);
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let build = finish_node_batch_with_faults(
            test_account(&factory, 256),
            test_limits(),
            single_trs_batch(),
            SceneValidationLimits::default(),
            NodeSceneBuildFaults::panicking_relations(),
        );
        build.complete_with_generation_source_for_test(|| {
            generation_calls.fetch_add(1, Ordering::Relaxed);
            SceneGenerationId::reserve()
        })
    }));
    assert!(panic.is_err());
    assert_eq!(generation_calls.load(Ordering::Relaxed), 0);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn cycle_authoring_rejection_preserves_its_typed_domain_error() {
    let factory = test_factory();

    let cycle_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            parent(2, 0),
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            parent(1, 0),
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        ),
    ];
    let cycle_roots = [NodeLocalId::new(0)];
    let completed = {
        let build = finish_node_batch(
            test_account(&factory, 256),
            test_limits(),
            NodeAuthoringBatch::new(Presence::Present(&cycle_roots), &cycle_nodes),
            SceneValidationLimits::default(),
        );
        let NodeSceneDraftBuild::Failure {
            authoring_rejection: Some(rejection),
            completed,
        } = build
        else {
            panic!("cycle must retain its exact authoring rejection")
        };
        assert!(matches!(
            &rejection,
            NodeSceneConstructionRejection::NodeAuthoring(NodeAuthoringFailure::Semantic(
                NodeAuthoringSemanticError::Cycle { .. }
            ))
        ));
        assert!(matches!(
            rejection,
            NodeSceneConstructionRejection::NodeAuthoring(NodeAuthoringFailure::Semantic(
                NodeAuthoringSemanticError::Cycle { .. }
            ))
        ));
        completed
    };
    assert_released(
        rejected_scene(NodeSceneConstructionTerminal::from_completion(completed)),
        &factory,
    );

    assert_eq!(factory.snapshot().live_accounts(), 0);
}
