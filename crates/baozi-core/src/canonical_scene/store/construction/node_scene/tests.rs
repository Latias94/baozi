use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use baozi_operation::{
    CancellationSignal, PhysicalStorageAccountFactory, PhysicalStorageAccountFactoryLimits,
    PhysicalStorageAccountLimits, StorePlanError, StorePreparationFailureClass, StoreTerminalCause,
};

use crate::FormatId;
use crate::SceneValidationLimits;
use crate::attribute::{AttributeDomain, AttributeSemantic};
use crate::canonical_scene::store::construction::node_scene::semantic::{
    NodeSceneProfileCursor, NodeSceneProfileStep,
};
use crate::canonical_scene::store::construction::{
    FAILURE_TERMINAL_WORK_DIMENSION, GENERATION_EXHAUSTED_CODE, STORE_DIMENSION,
    SceneCanonicalInvocationHost, SceneConstructionLimits, failure_terminal_work_requirement,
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
use crate::canonical_scene::store::profile_provenance::corrupt_profile_reference_for_test;
use crate::entity::AuthoredTransform;
use crate::extension::ExtensionValueRef;
use crate::identity::{SceneGenerationError, SceneGenerationId};
use crate::math::{Mat4, Quat, Vec3};
use crate::namespaced::NamespacedName;
use crate::provenance::{ResourceIdentity, SourceObjectKind, SourceObjectLocator};
use crate::scene_space::SceneSpace;

use super::materialization::{NodeScenePlanningFault, test_scene_authoring_batch};
use super::profile::ProfileBuildFault;
use super::publication::post_evidence_build_failure_code;
use super::{
    NODE_SCENE_BUILD_INVARIANT_CODE, NODE_SCENE_GEOMETRY_AUTHORING_REJECTION_CODE,
    NODE_SCENE_NODE_AUTHORING_REJECTION_CODE, NODE_SCENE_PLANNING_REJECTION_CODE,
    NODE_SCENE_STORAGE_REJECTION_CODE, NodeSceneBuildFaults, NodeSceneConstructionRejection,
    NodeSceneConstructionTerminal, NodeSceneDraftBuild, NodeSceneRichFailure,
    NodeSceneTestTransaction, PendingNodeSceneDraft, SceneParseOutcome,
};

mod gltf_capability;
mod index_invariants;
mod obj_capability;
mod profile_closure;
mod public_animation_read;
mod public_base_pose;
mod public_metadata_read;
mod public_provenance_read;
mod spatial_validation;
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

// These phase boundaries are black-box accounting evidence for the complete scoped rail. They
// include operation-owned startup and retained-share work, not only core semantic actions.
// The empty-parent Generated operation now uses one cardinality action in place of five dummy
// payload-cell increments, removing four authoring actions from the former 80-action prefix.
const SINGLE_TRS_AUTHORING_COMPLETED_PREFIX_WORK: u64 = 76;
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
        committed_output: u64::MAX,
        published_evidence: u64::MAX,
    }
}

pub(super) fn test_factory() -> PhysicalStorageAccountFactory {
    PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1)
            .expect("node Scene test factory limits"),
    )
    .expect("node Scene test factory")
}

fn test_limits_with_work(work: u64) -> SceneConstructionLimits {
    let terminal_work = failure_terminal_work_requirement()
        .expect("node Scene failure-terminal work requirement")
        .attempted_work_limit();
    let total_work = work
        .checked_add(terminal_work)
        .expect("test ordinary and terminal work limits must fit");
    SceneConstructionLimits {
        attempted_work: total_work,
        consumed_work: total_work,
        ..test_limits()
    }
}

pub(super) fn single_trs_batch() -> NodeAuthoringBatch<'static> {
    NodeAuthoringBatch::new(Presence::Present(&SINGLE_TRS_ROOTS), &SINGLE_TRS_NODES)
}

fn finish_node_batch<'inv>(
    root: &'inv mut SceneCanonicalInvocationHost,
    account: &baozi_operation::PhysicalStorageAccount,
    limits: SceneConstructionLimits,
    nodes: NodeAuthoringBatch<'_>,
    validation_limits: SceneValidationLimits,
) -> NodeSceneDraftBuild<'inv> {
    NodeSceneTestTransaction::with_account(
        root,
        account,
        limits,
        test_scene_authoring_batch(nodes),
        validation_limits,
    )
    .expect("node Scene input must be admitted")
    .finish_draft()
    .expect("node Scene scoped activation must prepare an exact outcome")
}

fn single_trs_work_baseline(account: &baozi_operation::PhysicalStorageAccount) -> (u64, u64) {
    let mut root = SceneCanonicalInvocationHost::new();
    let parts = successful_parts(
        finish_node_batch(
            &mut root,
            account,
            test_limits(),
            single_trs_batch(),
            SceneValidationLimits::default(),
        )
        .publish_for_test()
        .expect("healthy single-TRS work baseline"),
    );
    let work = parts
        .report
        .ledger_evidence()
        .dimension_by_semantic(STORE_DIMENSION)
        .expect("healthy single-TRS work evidence");
    assert_eq!(work.attempted(), work.consumed());
    let total = work.consumed();
    let validation = parts.scene.proof.central_validation_plan().work().get();
    assert!(total > validation);
    drop(parts);
    drop(root);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    (total, validation)
}

fn finish_node_batch_with_faults<'inv>(
    root: &'inv mut SceneCanonicalInvocationHost,
    account: &baozi_operation::PhysicalStorageAccount,
    limits: SceneConstructionLimits,
    nodes: NodeAuthoringBatch<'_>,
    validation_limits: SceneValidationLimits,
    faults: NodeSceneBuildFaults,
) -> NodeSceneDraftBuild<'inv> {
    NodeSceneTestTransaction::with_account(
        root,
        account,
        limits,
        test_scene_authoring_batch(nodes),
        validation_limits,
    )
    .expect("node Scene input must be admitted")
    .finish_draft_with_faults(faults)
    .expect("node Scene scoped activation must prepare an exact outcome")
}

fn finish_node_batch_with_cancellation<'inv>(
    root: &'inv mut SceneCanonicalInvocationHost,
    account: &baozi_operation::PhysicalStorageAccount,
    limits: SceneConstructionLimits,
    nodes: NodeAuthoringBatch<'_>,
    validation_limits: SceneValidationLimits,
    cancellation: impl CancellationSignal,
) -> NodeSceneDraftBuild<'inv> {
    NodeSceneTestTransaction::with_account_and_cancellation(
        root,
        account,
        limits,
        test_scene_authoring_batch(nodes),
        validation_limits,
        cancellation,
    )
    .expect("cancellable node Scene input must be admitted")
    .finish_draft()
    .expect("cancellable scoped activation must prepare an exact outcome")
}

fn finish_node_batch_with_planning_fault<'inv>(
    root: &'inv mut SceneCanonicalInvocationHost,
    account: &baozi_operation::PhysicalStorageAccount,
    nodes: NodeAuthoringBatch<'_>,
    planning_fault: NodeScenePlanningFault,
) -> NodeSceneDraftBuild<'inv> {
    NodeSceneTestTransaction::with_account(
        root,
        account,
        test_limits(),
        test_scene_authoring_batch(nodes),
        SceneValidationLimits::default(),
    )
    .expect("planning-fault node Scene input must be admitted")
    .finish_draft_with_planning_fault(planning_fault)
    .expect("planning rejection must prepare an exact scoped outcome")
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
        NodeSceneConstructionTerminal::RichFailure(failure) => {
            let store_dimension = failure
                .ledger_evidence()
                .dimension_by_semantic(STORE_DIMENSION);
            let failure_dimension = failure
                .ledger_evidence()
                .dimension_by_semantic(FAILURE_TERMINAL_WORK_DIMENSION);
            panic!(
                "valid node Scene must not publish rich failure: class={:?}, code={}, store={store_dimension:?}, failure={failure_dimension:?}",
                terminal_failure_class(failure.ledger_evidence()),
                terminal_failure_code(failure.ledger_evidence()),
            )
        }
        NodeSceneConstructionTerminal::MinimalFallback(fallback) => {
            panic!(
                "valid node Scene must not publish minimal fallback: class={:?}, code={}",
                terminal_failure_class(fallback.ledger_evidence()),
                terminal_failure_code(fallback.ledger_evidence()),
            )
        }
    }
}

pub(in crate::canonical_scene::store) fn build_minimal_fallback_terminal_for_probe(
    account: &baozi_operation::PhysicalStorageAccount,
) -> NodeSceneConstructionTerminal {
    let mut root = SceneCanonicalInvocationHost::new();
    let terminal = finish_node_batch_with_faults(
        &mut root,
        account,
        test_limits(),
        single_trs_batch(),
        SceneValidationLimits::default(),
        NodeSceneBuildFaults::minimal_fallback(),
    )
    .publish_for_test()
    .expect("aborted outcome evidence must publish fail closed");
    drop(root);
    terminal
}

fn rich_failure(terminal: NodeSceneConstructionTerminal) -> NodeSceneRichFailure {
    match terminal {
        NodeSceneConstructionTerminal::Success(_) => {
            panic!("rejected node Scene must not publish canonical storage")
        }
        NodeSceneConstructionTerminal::RichFailure(failure) => failure,
        NodeSceneConstructionTerminal::MinimalFallback(fallback) => {
            panic!(
                "recoverable node Scene rejection must preserve rich evidence; fallback terminal={:?}/0x{:08x}",
                terminal_failure_class(fallback.ledger_evidence()),
                terminal_failure_code(fallback.ledger_evidence())
            )
        }
    }
}

fn assert_released(
    failure: NodeSceneRichFailure,
    account: &baozi_operation::PhysicalStorageAccount,
) {
    assert!(failure.account().is_same_account(account));
    assert_eq!(failure.outcome_evidence_block_count(), 1);
    drop(failure);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

fn terminal_failure_code(evidence: &baozi_operation::StoreLedgerEvidence) -> u32 {
    match evidence.header().terminal_cause() {
        StoreTerminalCause::Failure(cause) => cause.code(),
        StoreTerminalCause::Success => {
            panic!("rejected node Scene must freeze a failure cause")
        }
    }
}

fn terminal_failure_class(
    evidence: &baozi_operation::StoreLedgerEvidence,
) -> StorePreparationFailureClass {
    match evidence.header().terminal_cause() {
        StoreTerminalCause::Failure(cause) => cause.class(),
        StoreTerminalCause::Success => {
            panic!("rejected node Scene must freeze a failure cause")
        }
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

fn finish_draft_from_local_authoring_vecs<'inv>(
    root: &'inv mut SceneCanonicalInvocationHost,
    account: &baozi_operation::PhysicalStorageAccount,
) -> NodeSceneDraftBuild<'inv> {
    let roots = vec![NodeLocalId::new(0)];
    let nodes = vec![NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )];
    finish_node_batch(
        root,
        account,
        test_limits(),
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        SceneValidationLimits::default(),
    )
}

fn pending_candidate_from_local_authoring_vecs<'inv>(
    root: &'inv mut SceneCanonicalInvocationHost,
    account: &baozi_operation::PhysicalStorageAccount,
) -> PendingNodeSceneDraft<'inv> {
    match finish_draft_from_local_authoring_vecs(root, account) {
        NodeSceneDraftBuild::Draft { owner } => owner,
        NodeSceneDraftBuild::Failure { .. } => {
            panic!("valid materialization must retain its canonical candidate")
        }
    }
}

#[test]
fn dropping_scoped_activation_outcome_releases_all_retained_storage() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let mut invocation_root_1 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let build = finish_node_batch(
        &mut invocation_root_1,
        &account,
        test_limits(),
        single_trs_batch(),
        SceneValidationLimits::default(),
    );

    assert!(account.snapshot().live_retained_allocations() > 0);

    drop(build);
    drop(invocation_root_1);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn planning_rejections_preserve_rich_evidence_without_canonical_commitment() {
    for planning_fault in [
        NodeScenePlanningFault::SealedPlan,
        NodeScenePlanningFault::Publication,
    ] {
        let factory = test_factory();
        let account = test_account(&factory, 256);
        let mut invocation_root_2 =
            crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
        let failure = {
            let build = finish_node_batch_with_planning_fault(
                &mut invocation_root_2,
                &account,
                single_trs_batch(),
                planning_fault,
            );
            let NodeSceneDraftBuild::Failure {
                authoring_rejection: Some(rejection),
                prepared,
            } = build
            else {
                panic!("{planning_fault:?} must retain an exact planning rejection")
            };
            assert!(matches!(
                rejection,
                NodeSceneConstructionRejection::Planning(StorePlanError::InvalidBlockTable)
            ));
            let failure = rich_failure(prepared.handoff_for_test());
            assert_eq!(
                terminal_failure_code(failure.ledger_evidence()),
                NODE_SCENE_PLANNING_REJECTION_CODE
            );
            assert_eq!(
                failure
                    .ledger_evidence()
                    .dimension_by_semantic(STORE_DIMENSION)
                    .expect("planning rejection dimension")
                    .committed_canonical_output(),
                0
            );
            failure
        };
        drop(invocation_root_2);
        assert_released(failure, &account);
    }
}

#[test]
fn accepted_parse_publishes_actual_root_and_generation_after_source_buffers_drop() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let generation_source = AtomicU64::new(0);
    let mut expected_generation = None;

    // The helper's Vec-backed authoring storage is gone before generation and joint publication.
    let mut invocation_root_3 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let owner = pending_candidate_from_local_authoring_vecs(&mut invocation_root_3, &account);
    let expected_root = owner.candidate.output().inner().refs.directory.into_store();
    let prepared = owner
        .prepare_with_generation_source(SceneParseOutcome::Accepted, || {
            let generation = SceneGenerationId::reserve_from(&generation_source)?;
            expected_generation = Some(generation.id());
            Ok(generation)
        })
        .expect("accepted candidate must prepare without source buffers");
    let parts = successful_parts(prepared.handoff());
    let semantic = parts
        .scene
        .semantic_view()
        .expect("accepted candidate semantic view");

    assert_eq!(parts.scene.canonical.root_ref(), expected_root);
    assert_eq!(parts.scene.proof.directory().into_store(), expected_root);
    assert_eq!(Some(parts.scene.generation()), expected_generation);
    assert_eq!(semantic.node_count(), 1);
    assert_eq!(semantic.root_count(), 1);
    assert_eq!(generation_source.load(Ordering::Relaxed), 1);
    drop(parts);
    drop(invocation_root_3);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn rejected_parse_discards_pending_candidate_without_reserving_generation() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let mut invocation_root_4 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let owner = pending_candidate_from_local_authoring_vecs(&mut invocation_root_4, &account);

    let failure = rich_failure(
        owner
            .prepare_with_generation_source(SceneParseOutcome::Rejected, || {
                panic!("rejected parsing must not reserve a generation")
            })
            .expect("rejected parsing must preserve rich failure evidence")
            .handoff(),
    );
    assert_eq!(
        terminal_failure_code(failure.ledger_evidence()),
        NODE_SCENE_BUILD_INVARIANT_CODE
    );
    assert_eq!(
        failure
            .ledger_evidence()
            .dimension_by_semantic(STORE_DIMENSION)
            .expect("rejected-parse failure dimension")
            .committed_canonical_output(),
        0
    );
    drop(invocation_root_4);
    assert_released(failure, &account);
}

#[test]
fn prepared_scene_successes_keep_roots_proofs_and_generations_inseparable() {
    let factory = test_factory();
    let account = test_account(&factory, 512);
    let generation_source = AtomicU64::new(0);
    let mut invocation_root_5 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let mut invocation_root_6 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let local_owner = pending_candidate_from_local_authoring_vecs(&mut invocation_root_5, &account);
    let foreign_owner =
        pending_candidate_from_local_authoring_vecs(&mut invocation_root_6, &account);
    let local_root = local_owner
        .candidate
        .output()
        .inner()
        .refs
        .directory
        .into_store();
    let foreign_root = foreign_owner
        .candidate
        .output()
        .inner()
        .refs
        .directory
        .into_store();
    assert_ne!(local_root, foreign_root);
    let local_evidence_root = local_owner.candidate.proof().evidence_root;
    let foreign_evidence_root = foreign_owner.candidate.proof().evidence_root;
    assert_ne!(local_evidence_root, foreign_evidence_root);

    let mut local_generation = None;
    let local = local_owner
        .prepare_with_generation_source(SceneParseOutcome::Accepted, || {
            let generation = SceneGenerationId::reserve_from(&generation_source)?;
            local_generation = Some(generation.id());
            Ok(generation)
        })
        .expect("local candidate must prepare");
    let mut foreign_generation = None;
    let foreign = foreign_owner
        .prepare_with_generation_source(SceneParseOutcome::Accepted, || {
            let generation = SceneGenerationId::reserve_from(&generation_source)?;
            foreign_generation = Some(generation.id());
            Ok(generation)
        })
        .expect("foreign candidate must prepare");

    let foreign = successful_parts(foreign.handoff());
    let local = successful_parts(local.handoff());
    for (published, root, evidence_root, generation) in [
        (&local, local_root, local_evidence_root, local_generation),
        (
            &foreign,
            foreign_root,
            foreign_evidence_root,
            foreign_generation,
        ),
    ] {
        assert_eq!(published.scene.canonical.root_ref(), root);
        assert_eq!(published.scene.proof.directory().into_store(), root);
        assert_eq!(published.report.outcome_evidence.root_ref(), evidence_root);
        assert_eq!(Some(published.scene.generation()), generation);
        assert_eq!(
            published.report.ledger_evidence().header().terminal_cause(),
            StoreTerminalCause::Success
        );
    }
    assert_eq!(generation_source.load(Ordering::Relaxed), 2);
    drop((local, foreign));
    drop(invocation_root_6);
    drop(invocation_root_5);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn source_ordered_forest_materializes_canonical_graph_and_preserves_authored_bits() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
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
    let mut invocation_root_7 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    {
        let build = finish_node_batch(
            &mut invocation_root_7,
            &account,
            test_limits(),
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
            SceneValidationLimits::default(),
        );
        let NodeSceneDraftBuild::Draft { owner } = build else {
            panic!("valid source-ordered forest must retain a draft before publication")
        };
        let prepared = owner
            .prepare_with_generation_source(SceneParseOutcome::Accepted, || {
                SceneGenerationId::reserve_from(&generation_source)
            })
            .expect("valid source-ordered forest must prepare");
        let before_handoff = account.snapshot();
        let parts = successful_parts(prepared.handoff());
        let after_handoff = account.snapshot();
        let generation_after = SceneGenerationId::reserve_from(&generation_source)
            .expect("generation after node Scene construction")
            .into_id();

        let canonical_block_count = parts.scene.canonical_block_count();
        let semantic = parts
            .scene
            .semantic_view()
            .expect("source-ordered forest semantic view");
        assert_eq!(semantic.node_count(), 5);
        assert_eq!(semantic.root_count(), 2);
        assert!(canonical_block_count > 0);
        let profile = parts.scene.tables.profile.state.as_ref();
        assert_eq!(profile.segments.len(), 1);
        assert_eq!(profile.owners.len(), 7);
        assert_eq!(profile.attachments.len(), 7);
        assert!(parts.scene.account().is_same_account(&account));
        assert!(generation_before < parts.scene.generation());
        assert!(parts.scene.generation() < generation_after);
        assert_eq!(generation_source.load(Ordering::Relaxed), 3);
        assert_eq!(before_handoff, after_handoff);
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
        assert_eq!(parts.report.outcome_evidence_block_count(), 1);
        let ledger = parts.report.ledger_evidence();
        let header = ledger.header();
        assert!(matches!(
            header.terminal_cause(),
            StoreTerminalCause::Success
        ));
        assert_eq!(header.dimension_count(), 2);
        assert_eq!(header.phase_count(), 1);
        assert_eq!(header.current_live_bytes(), 0);
        assert!(header.peak_live_bytes() > 0);
        assert_eq!(header.active_reservations(), 0);
        let dimension = ledger
            .dimension_by_semantic(STORE_DIMENSION)
            .expect("node Scene dimension evidence");
        assert!(dimension.attempted() > 0);
        assert_eq!(dimension.consumed(), dimension.attempted());
        assert_eq!(dimension.current_live_bytes(), 0);
        assert!(dimension.peak_live_bytes() > 0);
        assert_eq!(dimension.pending_publication(), 0);
        assert_eq!(
            dimension.committed(),
            u64::try_from(canonical_block_count).expect("node Scene canonical block count")
        );
        assert_eq!(
            dimension.committed_canonical_output(),
            u64::try_from(canonical_block_count).expect("node Scene canonical block count")
        );
        assert_eq!(
            dimension.published_outcome_evidence(),
            2,
            "startup fallback and successful outcome evidence are both accounted"
        );
        let failure_terminal_work = ledger
            .dimension_by_semantic(FAILURE_TERMINAL_WORK_DIMENSION)
            .expect("failure-terminal work dimension evidence");
        assert_eq!(failure_terminal_work.attempted(), 0);
        assert_eq!(failure_terminal_work.consumed(), 0);
        assert_eq!(failure_terminal_work.current_live_bytes(), 0);
        assert_eq!(failure_terminal_work.peak_live_bytes(), 0);
        assert_eq!(failure_terminal_work.pending_publication(), 0);
        assert_eq!(failure_terminal_work.committed(), 0);
        assert_eq!(failure_terminal_work.committed_canonical_output(), 0);
        assert_eq!(failure_terminal_work.published_outcome_evidence(), 0);

        drop(parts);
    }
    drop(invocation_root_7);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
    drop(account);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn many_primitives_materialize_into_one_typed_geometry_owner() {
    const PRIMITIVE_COUNT: usize = 12;
    const PRIMITIVES_PER_MESH: usize = PRIMITIVE_COUNT / 2;

    let factory = test_factory();
    let account = test_account(&factory, 256);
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

    let mut invocation_root_8 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let terminal = NodeSceneTestTransaction::with_account(
        &mut invocation_root_8,
        &account,
        test_limits(),
        input,
        SceneValidationLimits::default(),
    )
    .expect("dynamic Scene attribution admission")
    .finish_draft()
    .expect("dynamic Scene attribution activation")
    .publish_for_test()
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
        parts.scene.read_geometry().f32_values.len(),
        PRIMITIVE_COUNT * 3
    );
    assert_eq!(
        parts.scene.read_geometry().u32_values.len(),
        PRIMITIVE_COUNT
    );
    let profile = parts.scene.tables.profile.state.as_ref();
    assert_eq!(profile.segments.len(), 1);
    assert_eq!(profile.lineage_counts.resources, 1);
    assert_eq!(profile.lineage_counts.sources, 1);
    assert_eq!(profile.lineage_counts.provenance, 1);
    assert_eq!(profile.owners.len(), 4 + 2 * PRIMITIVE_COUNT);
    assert_eq!(
        parts
            .report
            .ledger_evidence()
            .dimension_by_semantic(STORE_DIMENSION)
            .expect("typed geometry publication evidence")
            .committed_canonical_output(),
        u64::try_from(parts.scene.canonical_block_count())
            .expect("remaining raw canonical block count"),
    );
    drop(parts);
    drop(invocation_root_8);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn published_primitive_id_order_matches_logical_enumeration_across_shared_edits() {
    use baozi_operation::OperationControl;

    use crate::canonical_scene::store::construction::node_scene::edit::{
        NodeSceneEditTerminal, NodeTransformEditStart, try_begin_node_transform_edit,
    };
    use crate::canonical_scene::store::production::{
        GeometryMeshInstanceAuthoring, LogicalMeshLocalId, MeshInstanceDeformationAuthoring,
    };
    use crate::provenance::OptionsDigest;
    use crate::{
        AttributeData, AttributeElement, PrimitiveRef, SceneEntityKind, SceneLookupError,
        ValidatedScene,
    };

    let factory = test_factory();
    let account = test_account(&factory, 256);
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
    let mut construction_root = SceneCanonicalInvocationHost::new();
    let parts = successful_parts(
        NodeSceneTestTransaction::with_account(
            &mut construction_root,
            &account,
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
        .publish_for_test()
        .expect("primitive order fixture publication"),
    );
    let source = ValidatedScene::from_node_scene(parts.scene);
    let target = source.roots().next().expect("authored root").id();
    let NodeTransformEditStart::Changed(pending) = try_begin_node_transform_edit(
        source.as_node_scene(),
        target,
        trs_transform(42.0),
        OptionsDigest::sha256([0x42; 32]),
    )
    .expect("shared geometry edit planning") else {
        panic!("the node transform must change");
    };
    let mut edit_root = SceneCanonicalInvocationHost::new();
    let NodeSceneEditTerminal::Success(edited) = pending
        .prepare(
            &mut edit_root,
            source.as_node_scene(),
            test_limits(),
            OperationControl::default(),
        )
        .expect("shared geometry edit publication")
        .handoff()
    else {
        panic!("the node transform edit must publish");
    };
    let destination = ValidatedScene::from_node_scene(edited.scene);
    assert_ne!(source.generation(), destination.generation());
    assert!(
        destination
            .roots()
            .next()
            .expect("edited root")
            .authored_transform()
            .has_same_authored_bits(trs_transform(42.0))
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
    drop(construction_root);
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
    drop(edit_root);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn present_empty_scene_publishes_all_domains() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let roots = [];
    let nodes = [];
    let mut invocation_root_9 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let terminal = finish_node_batch(
        &mut invocation_root_9,
        &account,
        test_limits(),
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        SceneValidationLimits::default(),
    )
    .publish_for_test()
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
    drop(invocation_root_9);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn canonical_byte_rejection_publishes_evidence_only_rich_failure() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let spatial_bytes = std::mem::size_of::<
        crate::canonical_scene::store::typed_storage::spatial::SpatialStorage,
    >() as u64;
    use crate::canonical_scene::store::typed_storage::{NodeStorage, StoredNode, StoredNodeIndex};
    let node_bytes = (std::mem::size_of::<NodeStorage>()
        + 2 * std::mem::size_of::<StoredNode>()
        + std::mem::size_of::<StoredNodeIndex>()) as u64;
    let directory_bytes = crate::canonical_scene::store::schema::SCENE_DIRECTORY_CANONICAL_BYTES;
    let mut invocation_root_10 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let failure = {
        let build = finish_node_batch(
            &mut invocation_root_10,
            &account,
            test_limits(),
            single_trs_batch(),
            SceneValidationLimits::default()
                .with_max_canonical_bytes(spatial_bytes + directory_bytes + node_bytes - 1),
        );
        let NodeSceneDraftBuild::Failure {
            authoring_rejection: Some(rejection),
            prepared,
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
        let failure = rich_failure(prepared.handoff_for_test());
        assert_eq!(
            terminal_failure_code(failure.ledger_evidence()),
            NODE_SCENE_NODE_AUTHORING_REJECTION_CODE
        );
        assert_eq!(
            failure
                .ledger_evidence()
                .dimension_by_semantic(STORE_DIMENSION)
                .expect("authoring rejection dimension")
                .committed_canonical_output(),
            0
        );
        failure
    };
    drop(invocation_root_10);
    assert_released(failure, &account);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn cancelled_authoring_preserves_control_as_the_terminal_first_cause() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let cancellation = CancelOnSignalPoll::new();
    cancellation.cancel_after_additional_polls(1);
    let mut invocation_root_11 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let failure = {
        let build = finish_node_batch_with_cancellation(
            &mut invocation_root_11,
            &account,
            test_limits(),
            single_trs_batch(),
            SceneValidationLimits::default(),
            cancellation.clone(),
        );
        let NodeSceneDraftBuild::Failure {
            authoring_rejection: None,
            prepared,
        } = build
        else {
            panic!("cancelled authoring must publish its control first cause")
        };
        let failure = rich_failure(prepared.handoff_for_test());
        assert_eq!(
            terminal_failure_class(failure.ledger_evidence()),
            StorePreparationFailureClass::Control
        );
        failure
    };
    drop(invocation_root_11);
    assert_released(failure, &account);
}

#[test]
fn authoring_work_budget_rejection_preserves_exact_ledger_evidence() {
    const AUTHORING_WORK_LIMIT: u64 = 10;

    let factory = test_factory();
    let account = test_account(&factory, 256);
    let mut invocation_root_12 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let failure = {
        let build = finish_node_batch(
            &mut invocation_root_12,
            &account,
            test_limits_with_work(AUTHORING_WORK_LIMIT),
            single_trs_batch(),
            SceneValidationLimits::default(),
        );
        let NodeSceneDraftBuild::Failure {
            authoring_rejection: None,
            prepared,
        } = build
        else {
            panic!("exhausted authoring work budget must publish its ledger first cause")
        };
        let failure = rich_failure(prepared.handoff_for_test());
        assert_eq!(
            terminal_failure_class(failure.ledger_evidence()),
            StorePreparationFailureClass::Ledger
        );
        let work = failure
            .ledger_evidence()
            .dimension_by_semantic(STORE_DIMENSION)
            .expect("authoring budget rejection dimension");
        assert_eq!(work.attempted(), AUTHORING_WORK_LIMIT + 1);
        assert_eq!(work.consumed(), AUTHORING_WORK_LIMIT);
        let terminal_work = failure
            .ledger_evidence()
            .dimension_by_semantic(FAILURE_TERMINAL_WORK_DIMENSION)
            .expect("authoring failure-terminal work dimension");
        let terminal_requirement = failure_terminal_work_requirement()
            .expect("node Scene failure-terminal work requirement");
        assert_eq!(
            terminal_work.attempted(),
            terminal_requirement.attempted_work_limit()
        );
        assert_eq!(
            terminal_work.consumed(),
            terminal_requirement.consumed_work_limit()
        );
        failure
    };
    drop(invocation_root_12);
    assert_released(failure, &account);
}

#[test]
fn materialization_work_budget_interruption_publishes_rich_failure() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let mut invocation_root_13 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let build = finish_node_batch(
        &mut invocation_root_13,
        &account,
        test_limits_with_work(SINGLE_TRS_AUTHORING_COMPLETED_PREFIX_WORK),
        single_trs_batch(),
        SceneValidationLimits::default(),
    );

    let failure = rich_failure(
        build
            .publish_for_test()
            .expect("materialization budget interruption must publish rich failure"),
    );
    let work = failure
        .ledger_evidence()
        .dimension_by_semantic(STORE_DIMENSION)
        .expect("node Scene work evidence");
    assert!(work.attempted() > SINGLE_TRS_AUTHORING_COMPLETED_PREFIX_WORK);
    assert_eq!(work.consumed(), SINGLE_TRS_AUTHORING_COMPLETED_PREFIX_WORK);
    assert_eq!(
        terminal_failure_class(failure.ledger_evidence()),
        StorePreparationFailureClass::Ledger
    );
    drop(invocation_root_13);
    assert_released(failure, &account);
}

#[test]
fn central_validation_work_budget_interruption_publishes_rich_failure() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let (complete_work, validation_work) = single_trs_work_baseline(&account);
    let pre_validation_work = complete_work - validation_work;
    let mut invocation_root_14 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let build = finish_node_batch(
        &mut invocation_root_14,
        &account,
        test_limits_with_work(pre_validation_work),
        single_trs_batch(),
        SceneValidationLimits::default(),
    );

    let failure = rich_failure(
        build
            .publish_for_test()
            .expect("central validation budget interruption must publish rich failure"),
    );
    let work = failure
        .ledger_evidence()
        .dimension_by_semantic(STORE_DIMENSION)
        .expect("node Scene work evidence");
    assert_eq!(
        terminal_failure_class(failure.ledger_evidence()),
        StorePreparationFailureClass::Ledger
    );
    assert_eq!(work.attempted(), complete_work);
    // The complete construction prefix remains consumed when validation admission fails.
    assert_eq!(work.consumed(), pre_validation_work);
    drop(invocation_root_14);
    assert_released(failure, &account);
}

#[test]
fn generation_exhaustion_discards_canonical_storage_and_preserves_evidence() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let (complete_work, _) = single_trs_work_baseline(&account);
    let mut invocation_root_15 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let build = finish_node_batch(
        &mut invocation_root_15,
        &account,
        test_limits(),
        single_trs_batch(),
        SceneValidationLimits::default(),
    );

    let failure = rich_failure(
        build
            .publish_with_generation_source_for_test(|| Err(SceneGenerationError::Exhausted))
            .expect("generation exhaustion must publish rich failure"),
    );
    let work = failure
        .ledger_evidence()
        .dimension_by_semantic(STORE_DIMENSION)
        .expect("node Scene work evidence");
    assert_eq!(
        terminal_failure_code(failure.ledger_evidence()),
        GENERATION_EXHAUSTED_CODE
    );
    assert_eq!(work.attempted(), complete_work);
    assert_eq!(work.consumed(), complete_work);
    assert_eq!(work.committed_canonical_output(), 0);
    drop(invocation_root_15);
    assert_released(failure, &account);
}

#[test]
fn generation_source_panic_after_reservation_burns_the_gap_and_fails_closed() {
    let factory = test_factory();
    let control_account = test_account(&factory, 256);
    let control_generation_source = AtomicU64::new(0);
    let mut construction_root_1 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let control = successful_parts(
        finish_node_batch(
            &mut construction_root_1,
            &control_account,
            test_limits(),
            single_trs_batch(),
            SceneValidationLimits::default(),
        )
        .publish_with_generation_source_for_test(|| {
            SceneGenerationId::reserve_from(&control_generation_source)
        })
        .expect("healthy typed-owner release control must publish"),
    );
    let control_before = control_account.snapshot();
    drop(control.scene.tables);
    let control_after = control_account.snapshot();
    let typed_bytes = control_before.live_retained_bytes() - control_after.live_retained_bytes();
    let typed_allocations =
        control_before.live_retained_allocations() - control_after.live_retained_allocations();
    assert!(typed_bytes > 0);
    assert!(typed_allocations > 0);
    drop(control.scene.canonical);
    drop(control.report);
    drop(construction_root_1);
    assert_eq!(control_account.snapshot().live_retained_bytes(), 0);
    assert_eq!(control_account.snapshot().live_retained_allocations(), 0);
    assert!(!control_account.snapshot().poisoned());
    drop(control_account);

    let account = test_account(&factory, 256);
    let generation_source = AtomicU64::new(0);
    let mut invocation_root_16 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let build = finish_node_batch(
        &mut invocation_root_16,
        &account,
        test_limits(),
        single_trs_batch(),
        SceneValidationLimits::default(),
    );
    let before = account.snapshot();

    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = build.publish_with_generation_source_for_test(|| {
            let _generation = SceneGenerationId::reserve_from(&generation_source)
                .expect("the injected generation reservation must succeed");
            panic!("injected generation source panic after reservation")
        });
    }));

    assert!(panic.is_err());
    assert_eq!(generation_source.load(Ordering::Relaxed), 1);
    let after = account.snapshot();
    assert!(after.poisoned());
    // The operation remains contained, but its independently owned inert typed tables can prove
    // their own healthy destruction. Do not require those owners to leak with the poisoned root.
    assert!(after.live_retained_bytes() > 0);
    assert_eq!(
        after.live_retained_bytes(),
        before.live_retained_bytes() - typed_bytes
    );
    assert_eq!(
        after.live_retained_allocations(),
        before.live_retained_allocations() - typed_allocations
    );
    assert_eq!(
        after.total_admitted_retained_bytes(),
        before.total_admitted_retained_bytes()
    );
    assert_eq!(
        after.total_admitted_retained_allocations(),
        before.total_admitted_retained_allocations()
    );
}

#[test]
fn invalid_authored_transform_fault_is_a_build_invariant_rich_failure() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let (complete_work, validation_work) = single_trs_work_baseline(&account);
    let mut invocation_root_17 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let build = finish_node_batch_with_faults(
        &mut invocation_root_17,
        &account,
        test_limits(),
        single_trs_batch(),
        SceneValidationLimits::default(),
        NodeSceneBuildFaults::altered_authored_transform(),
    );

    let failure = rich_failure(
        build
            .publish_for_test()
            .expect("invalid authored transform must publish rich failure"),
    );
    let work = failure
        .ledger_evidence()
        .dimension_by_semantic(STORE_DIMENSION)
        .expect("node Scene work evidence");
    assert_eq!(work.attempted(), complete_work);
    assert!(work.consumed() >= complete_work - validation_work);
    assert!(work.consumed() < complete_work);
    assert_eq!(
        terminal_failure_code(failure.ledger_evidence()),
        NODE_SCENE_BUILD_INVARIANT_CODE
    );
    drop(invocation_root_17);
    assert_released(failure, &account);
}

#[test]
fn central_validation_rejects_each_corrupted_owner_attachment_component() {
    let factory = test_factory();
    let account = test_account(&factory, 256);

    for (component, replacement) in [(0, 1), (1, u64::MAX), (2, 1)] {
        corrupt_profile_reference_for_test(0, component, replacement);
        let mut invocation_root_18 =
            crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
        let build = finish_node_batch(
            &mut invocation_root_18,
            &account,
            test_limits(),
            single_trs_batch(),
            SceneValidationLimits::default(),
        );

        let failure = rich_failure(
            build
                .publish_for_test()
                .expect("corrupted owner attachment must publish rich failure"),
        );
        assert_eq!(
            terminal_failure_code(failure.ledger_evidence()),
            NODE_SCENE_BUILD_INVARIANT_CODE,
        );
        drop(invocation_root_18);
        assert_released(failure, &account);
    }
}

#[test]
fn central_validation_rejects_each_corrupted_profile_structure() {
    let factory = test_factory();
    let account = test_account(&factory, 256);

    for fault in ProfileBuildFault::ALL {
        let spatial = SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]);
        let nodes = single_trs_batch();
        let appearance = AppearanceAuthoringBatch::empty();
        let geometry = GeometryAuthoringBatch::new(&[], &[], &[], &[]);
        let deformation = DeformationAuthoringBatch::new(&[], &[], &[], &[], &[]);
        let animations = AnimationAuthoringBatch::empty();
        let profile = profile_fixture(
            spatial,
            nodes,
            appearance,
            geometry,
            deformation,
            animations,
        );
        let metadata_key =
            NamespacedName::new("test:profile_fault").expect("profile fault metadata key");
        let metadata = [MetadataAuthoringEntry::new(
            ProfileOwner::Scene,
            &metadata_key,
            ExtensionValueRef::Bool(true),
        )];
        let input = SceneAuthoringBatch::new(
            spatial,
            nodes,
            appearance,
            geometry,
            deformation,
            animations,
            profile.batch_with_metadata(MetadataAuthoringBatch::new(&metadata)),
        );
        let mut invocation_root_19 =
            crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
        let build = NodeSceneTestTransaction::with_account(
            &mut invocation_root_19,
            &account,
            test_limits(),
            input,
            SceneValidationLimits::default(),
        )
        .unwrap_or_else(|_| panic!("{fault:?} profile fault operation must be admitted"))
        .finish_draft_with_faults(NodeSceneBuildFaults::altered_profile(fault))
        .unwrap_or_else(|_| panic!("{fault:?} must prepare an exact scoped outcome"));

        let failure = rich_failure(
            build
                .publish_for_test()
                .unwrap_or_else(|_| panic!("{fault:?} must publish a rich failure")),
        );
        assert_eq!(
            terminal_failure_code(failure.ledger_evidence()),
            NODE_SCENE_BUILD_INVARIANT_CODE,
            "{fault:?} must fail at the central canonical boundary",
        );
        drop(invocation_root_19);
        assert_released(failure, &account);
    }
}

fn assert_nonfinite_geometry_rejection(
    attributes: &[GeometryAttributeAuthoring<'_>],
    attribute: usize,
    scalar: usize,
) {
    let factory = test_factory();
    let account = test_account(&factory, 256);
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
    let mut invocation_root_20 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let failure = {
        let build = NodeSceneTestTransaction::with_account(
            &mut invocation_root_20,
            &account,
            test_limits(),
            input,
            SceneValidationLimits::default(),
        )
        .expect("geometry authoring operation")
        .finish_draft()
        .expect("invalid geometry payload must prepare an exact scoped outcome");

        let NodeSceneDraftBuild::Failure {
            authoring_rejection: Some(rejection),
            prepared,
        } = build
        else {
            panic!("a rejected float write must preserve its owned semantic cause");
        };
        let rejection = super::materialization::NodeSceneLaneRejection::from(rejection);
        assert_eq!(
            rejection.scene_validation_error(),
            Some(crate::SceneValidationError::NonFiniteAttributeValue { attribute, scalar }),
        );
        let build = NodeSceneDraftBuild::Failure {
            authoring_rejection: Some(rejection.into_inner()),
            prepared,
        };

        rich_failure(
            build
                .publish_with_generation_source_for_test(|| {
                    panic!("a rejected float write must not reserve a Scene generation")
                })
                .expect("invalid geometry payload must publish rich failure"),
        )
    };
    assert_eq!(
        terminal_failure_code(failure.ledger_evidence()),
        NODE_SCENE_GEOMETRY_AUTHORING_REJECTION_CODE,
    );
    drop(invocation_root_20);
    assert_released(failure, &account);
}

#[test]
fn nonfinite_geometry_input_is_an_authoring_rich_failure() {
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
fn clean_validator_panic_fails_closed_as_minimal_fallback() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let terminal = build_minimal_fallback_terminal_for_probe(&account);
    let NodeSceneConstructionTerminal::MinimalFallback(fallback) = terminal else {
        panic!("a clean validator panic must terminate as minimal fallback");
    };
    assert_eq!(
        terminal_failure_class(fallback.ledger_evidence()),
        StorePreparationFailureClass::ProductGraph
    );
    drop(fallback);
    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn canonical_publication_limit_rejection_preserves_evidence_without_reserving_generation() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
    let generation_source = AtomicU64::new(0);
    let limits = SceneConstructionLimits {
        committed_output: 0,
        ..test_limits()
    };
    let mut invocation_root_21 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let build = finish_node_batch(
        &mut invocation_root_21,
        &account,
        limits,
        single_trs_batch(),
        SceneValidationLimits::default(),
    );

    let terminal = build
        .publish_with_generation_source_for_test(|| {
            SceneGenerationId::reserve_from(&generation_source)
        })
        .expect("canonical publication rejection must publish fail closed");
    let NodeSceneConstructionTerminal::RichFailure(failure) = terminal else {
        panic!("canonical rejection must preserve validated outcome evidence");
    };
    assert_eq!(
        terminal_failure_class(failure.ledger_evidence()),
        StorePreparationFailureClass::Ledger
    );
    assert_eq!(generation_source.load(Ordering::Relaxed), 0);
    drop(invocation_root_21);
    assert_released(failure, &account);

    let _next_generation = SceneGenerationId::reserve_from(&generation_source)
        .expect("first generation must remain reservable after destination rejection");
    assert_eq!(generation_source.load(Ordering::Relaxed), 1);
}

#[test]
fn cycle_authoring_rejection_preserves_rich_evidence() {
    let factory = test_factory();
    let account = test_account(&factory, 256);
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
    let mut invocation_root_22 =
        crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
    let prepared = {
        let build = finish_node_batch(
            &mut invocation_root_22,
            &account,
            test_limits(),
            NodeAuthoringBatch::new(Presence::Present(&cycle_roots), &cycle_nodes),
            SceneValidationLimits::default(),
        );
        let NodeSceneDraftBuild::Failure {
            authoring_rejection: Some(rejection),
            prepared,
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
        prepared
    };
    drop(invocation_root_22);
    assert_released(rich_failure(prepared.handoff_for_test()), &account);

    assert_eq!(account.snapshot().live_retained_bytes(), 0);
    assert_eq!(account.snapshot().live_retained_allocations(), 0);
}

#[test]
fn physical_budget_boundaries_release_storage_for_every_terminal_class() {
    let factory = test_factory();
    let mut observed_failure = false;

    for max_live_allocations in 1..=128 {
        let account = test_account(&factory, max_live_allocations);
        let roots = [NodeLocalId::new(0)];
        let nodes = [NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        )];
        let node_batch = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
        let terminal = {
            let mut root = SceneCanonicalInvocationHost::new();
            let terminal = NodeSceneTestTransaction::with_account(
                &mut root,
                &account,
                test_limits(),
                test_scene_authoring_batch(node_batch),
                SceneValidationLimits::default(),
            )
            .map_err(super::super::SceneConstructionError::from)
            .and_then(|operation| match operation.finish_draft() {
                Ok(build) => Ok(build),
                Err(cause @ super::super::SceneConstructionError::Start(_)) => Err(cause),
                Err(cause) => {
                    panic!("physical output failure must retain an exact scoped outcome: {cause}")
                }
            })
            .map(|build| {
                build
                    .publish_for_test()
                    .expect("physical output failure must publish a terminal outcome")
            });
            drop(root);
            terminal
        };
        let terminal = match terminal {
            Ok(terminal) => terminal,
            Err(_) => {
                assert_eq!(account.snapshot().live_retained_bytes(), 0);
                assert_eq!(account.snapshot().live_retained_allocations(), 0);
                drop(account);
                continue;
            }
        };
        match terminal {
            NodeSceneConstructionTerminal::Success(parts) => drop(parts),
            NodeSceneConstructionTerminal::RichFailure(failure) => {
                observed_failure = true;
                drop(failure);
            }
            NodeSceneConstructionTerminal::MinimalFallback(fallback) => {
                observed_failure = true;
                drop(fallback);
            }
        }
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        drop(account);

        if observed_failure {
            break;
        }
    }

    assert!(
        observed_failure,
        "at least one low physical allocation budget must reject without leaking storage"
    );
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn materialization_failure_never_calls_the_generation_source() {
    let factory = test_factory();
    let mut observed_materialization_failure = false;

    for max_live_allocations in 1..=128 {
        let account = test_account(&factory, max_live_allocations);
        let roots = [NodeLocalId::new(0)];
        let nodes = [NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        )];
        let node_batch = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
        let mut invocation_root_24 =
            crate::canonical_scene::store::construction::SceneCanonicalInvocationHost::new();
        let operation = match NodeSceneTestTransaction::with_account(
            &mut invocation_root_24,
            &account,
            test_limits(),
            test_scene_authoring_batch(node_batch),
            SceneValidationLimits::default(),
        ) {
            Ok(operation) => operation,
            Err(_) => {
                drop(account);
                continue;
            }
        };
        let build = match operation.finish_draft() {
            Ok(build) => build,
            Err(super::super::SceneConstructionError::Start(_)) => {
                drop(account);
                continue;
            }
            Err(cause) => {
                panic!("materialization failure must retain an exact failure owner: {cause}")
            }
        };

        if matches!(
            &build,
            NodeSceneDraftBuild::Failure {
                authoring_rejection: None,
                ..
            }
        ) {
            let terminal = build
                .publish_with_generation_source_for_test(|| {
                    panic!("materialization failure must not call the generation source")
                })
                .expect("materialization failure must publish its retained failure");
            assert!(!matches!(
                &terminal,
                NodeSceneConstructionTerminal::Success(_)
            ));
            drop(terminal);
            drop(invocation_root_24);
            assert_eq!(account.snapshot().live_retained_bytes(), 0);
            assert_eq!(account.snapshot().live_retained_allocations(), 0);
            observed_materialization_failure = true;
            drop(account);
            break;
        }

        drop(build);
        drop(invocation_root_24);
        assert_eq!(account.snapshot().live_retained_bytes(), 0);
        assert_eq!(account.snapshot().live_retained_allocations(), 0);
        drop(account);
    }

    assert!(observed_materialization_failure);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn internal_block_allocation_failure_is_a_storage_rejection() {
    assert_eq!(
        post_evidence_build_failure_code(baozi_operation::StoreBuildFailureClass::AllocationFailed,),
        Some(NODE_SCENE_STORAGE_REJECTION_CODE)
    );
    assert_eq!(
        post_evidence_build_failure_code(
            baozi_operation::StoreBuildFailureClass::CapacityEnvelopeViolated,
        ),
        None
    );
}
