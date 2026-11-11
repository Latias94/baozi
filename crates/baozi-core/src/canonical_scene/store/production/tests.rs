use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

use thiserror::Error;

use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildControl;
use crate::canonical_scene::store::typed_storage::node::build::NodeStorageBuildError;
use crate::canonical_scene::store::typed_storage::spatial::SpatialStorage;
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::entity::{AuthoredTransform, AuthoredTransformKind};
use crate::math::Mat4;
use crate::provenance::{ResourceIdentity, SourceObjectKind, SourceObjectLocator};
use crate::{FormatId, SceneValidationLimits, SceneValidationWork};

use super::*;

mod animation;
mod appearance;
mod deformation;
mod geometry;
mod profile;
mod relation_limits;
mod scene;
mod spatial;

const PROFILE_SOURCE_PROVENANCE: [ProvenanceLocalId; 1] = [ProvenanceLocalId::new(0)];

fn expected_node_bytes(authored_nodes: usize, name_bytes: usize) -> u64 {
    use crate::canonical_scene::store::typed_storage::{NodeStorage, StoredNode, StoredNodeIndex};
    (std::mem::size_of::<NodeStorage>()
        + (authored_nodes + 1) * std::mem::size_of::<StoredNode>()
        + authored_nodes * std::mem::size_of::<StoredNodeIndex>()
        + name_bytes) as u64
}

struct ProfileFixtureVocabulary {
    resource: ResourceIdentity,
    format: FormatId,
    locator: SourceObjectLocator,
}

fn profile_fixture_vocabulary() -> &'static ProfileFixtureVocabulary {
    static VOCABULARY: OnceLock<ProfileFixtureVocabulary> = OnceLock::new();
    VOCABULARY.get_or_init(|| ProfileFixtureVocabulary {
        resource: ResourceIdentity::new("fixtures/production/input")
            .expect("test profile resource identity"),
        format: FormatId::new("org.baozi.fixture").expect("test profile format"),
        locator: SourceObjectLocator::indexed(SourceObjectKind::Document, 0),
    })
}

struct ProfileFixture {
    resources: [ObservedResourceAuthoring<'static>; 1],
    sources: [SourceIdentityAuthoring<'static>; 1],
    provenance: [ProvenanceNodeAuthoring<'static>; 1],
    owners: Vec<OwnerProvenanceAuthoring<'static>>,
}

impl ProfileFixture {
    fn batch(&self) -> ProfileAuthoringBatch<'_> {
        ProfileAuthoringBatch::new(
            LineageAuthoringBatch::new(
                &self.resources,
                &self.sources,
                &self.provenance,
                &self.owners,
            ),
            MetadataAuthoringBatch::empty(),
        )
    }
}

fn profile_fixture(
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

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
enum TestControlError {
    #[error("test control cancelled validation")]
    Cancelled,
    #[error("test control rejected validation work")]
    WorkRejected,
}

struct TestReservation {
    live: Rc<Cell<usize>>,
    current_bytes: Rc<Cell<u64>>,
    bytes: u64,
}

impl Drop for TestReservation {
    fn drop(&mut self) {
        let live = self.live.get();
        assert!(live > 0, "a reservation must be released exactly once");
        self.live.set(live - 1);
        self.current_bytes.set(
            self.current_bytes
                .get()
                .checked_sub(self.bytes)
                .expect("test reservation bytes must remain live until drop"),
        );
    }
}

#[derive(Default)]
struct TestControl {
    live: Rc<Cell<usize>>,
    current_bytes: Rc<Cell<u64>>,
    peak_bytes: Rc<Cell<u64>>,
    polls: u64,
    work: u64,
    last_work: Option<SceneValidationWork>,
    reserves: u64,
    resizes: u64,
    cancel_on_poll: Option<u64>,
    reject_work_after: Option<u64>,
}

impl TestControl {
    fn peak_bytes(&self) -> u64 {
        self.peak_bytes.get()
    }

    fn last_work(&self) -> Option<SceneValidationWork> {
        self.last_work
    }

    fn update_peak_bytes(&self) {
        self.peak_bytes
            .set(self.peak_bytes.get().max(self.current_bytes.get()));
    }

    fn run_action<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, TestControlError> {
        let final_work = self.work.saturating_add(1);
        if self
            .reject_work_after
            .is_some_and(|maximum| final_work > maximum)
        {
            return Err(TestControlError::WorkRejected);
        }
        let result = action();
        self.work = final_work;
        Ok(result)
    }
}

impl TypedStorageBuildControl for TestControl {
    type Error = TestControlError;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.run_action(action)
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.run_action(action)
    }
}

impl TypedStorageValidationControl for TestControl {
    type Error = TestControlError;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<Option<R>, Self::Error> {
        self.run_action(action).map(Some)
    }
}

impl CanonicalAuthoringControl for TestControl {
    type Error = TestControlError;
    type Reservation = TestReservation;

    fn poll(&mut self) -> Result<(), Self::Error> {
        self.polls += 1;
        if self.cancel_on_poll == Some(self.polls) {
            Err(TestControlError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn run_unit<R>(
        &mut self,
        work: SceneValidationWork,
        action: impl FnMut() -> R,
    ) -> Result<R, Self::Error> {
        let result = self.run_action(action)?;
        self.last_work = Some(work);
        Ok(result)
    }

    fn reserve_scratch(&mut self, bytes: u64) -> Result<Self::Reservation, Self::Error> {
        self.reserves += 1;
        self.live.set(self.live.get() + 1);
        self.current_bytes.set(
            self.current_bytes
                .get()
                .checked_add(bytes)
                .expect("test reservation bytes must be representable"),
        );
        self.update_peak_bytes();
        Ok(TestReservation {
            live: Rc::clone(&self.live),
            current_bytes: Rc::clone(&self.current_bytes),
            bytes,
        })
    }

    fn validate_scratch(&mut self, _reservation: &Self::Reservation) -> Result<(), Self::Error> {
        Ok(())
    }

    fn resize_scratch(
        &mut self,
        reservation: &mut Self::Reservation,
        required_bytes: u64,
    ) -> Result<(), Self::Error> {
        self.resizes += 1;
        let without_reservation = self
            .current_bytes
            .get()
            .checked_sub(reservation.bytes)
            .expect("test reservation resize must retain its prior bytes");
        self.current_bytes.set(
            without_reservation
                .checked_add(required_bytes)
                .expect("test reservation resize bytes must be representable"),
        );
        reservation.bytes = required_bytes;
        self.update_peak_bytes();
        Ok(())
    }
}

fn compile<'a>(
    roots: Presence<&'a [NodeLocalId]>,
    nodes: &'a [NodeAuthoringNode<'a>],
    limits: SceneValidationLimits,
    control: &mut TestControl,
) -> Result<NodeConstruction<'a, TestReservation>, NodeAuthoringFailure<TestControlError>> {
    NodeConstruction::compile(NodeAuthoringBatch::new(roots, nodes), limits, control)
}

fn empty_spatial(control: &mut TestControl) -> SpatialStorage {
    SpatialConstruction::measure(
        SpatialAuthoringBatch::new(&crate::scene_space::SceneSpace::UNKNOWN, &[], &[]),
        SceneValidationLimits::default(),
        control,
    )
    .expect("empty spatial descriptors must be measurable")
    .build(control)
    .expect("empty actual spatial storage must build")
    .0
}

fn parent(node: u32, child_ordinal: u32) -> Presence<NodeParent> {
    Presence::Present(NodeParent::new(NodeLocalId::new(node), child_ordinal))
}

fn trs(parent: Presence<NodeParent>) -> NodeAuthoringNode<'static> {
    NodeAuthoringNode::new(
        parent,
        AuthoredTransform::identity_trs(),
        Presence::Absent,
        Presence::Absent,
    )
}

fn matrix(parent: Presence<NodeParent>) -> NodeAuthoringNode<'static> {
    NodeAuthoringNode::new(
        parent,
        AuthoredTransform::try_matrix(Mat4::IDENTITY).expect("identity matrix transform"),
        Presence::Absent,
        Presence::Absent,
    )
}

fn expect_semantic(
    result: Result<NodeConstruction<'_, TestReservation>, NodeAuthoringFailure<TestControlError>>,
) -> NodeAuthoringSemanticError {
    match result {
        Err(NodeAuthoringFailure::Semantic(error)) => error,
        Err(NodeAuthoringFailure::Control(error)) => {
            panic!("expected semantic failure, got control failure: {error}")
        }
        Ok(batch) => panic!("expected semantic failure, got {batch:?}"),
    }
}

#[test]
fn single_trs_compilation_and_writer_work_are_accounted_exactly() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();

    let construction = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("single TRS node must compile");

    assert_eq!(control.work, 13);
    assert_eq!(construction.compilation_work(), control.work);
    assert_eq!(construction.build_work(), 3);
    assert_eq!(construction.construction_work(), 16);
    let spatial = empty_spatial(&mut control);
    let before_write = control.work;
    let (actual, _, _) = construction
        .build(&spatial, &mut control)
        .expect("the actual node writer must accept the compiled forest");
    assert_eq!(control.work - before_write, construction.build_work());
    assert_eq!(actual.authored_node_count(), 1);
    assert_eq!(construction.canonical_index_by_local(), &[1]);
    drop(construction);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn valid_forest_compiles_parent_before_child_order_and_counts() {
    let roots = [NodeLocalId::new(2), NodeLocalId::new(0)];
    let nodes = [
        trs(Presence::Absent),
        matrix(parent(0, 0)),
        matrix(Presence::Absent),
        trs(parent(2, 0)),
        trs(parent(1, 0)),
    ];
    let mut control = TestControl::default();

    let batch = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("valid authored forest");

    assert_eq!(batch.authored_node_count(), 5);
    assert_eq!(batch.source_root_count(), 2);
    assert_eq!(batch.canonical_node_count(), 6);
    assert_eq!(batch.reference_count(), 5);
    assert_eq!(batch.semantic_cell_count(), 32 + 30 + 2 * 5);
    assert_eq!(batch.canonical_bytes(), expected_node_bytes(5, 0));
    assert_eq!(batch.canonical_order(), &[2, 0, 3, 1, 4]);
    assert_eq!(batch.canonical_index_by_local(), &[2, 4, 1, 3, 5]);
    assert_eq!(
        (0..5)
            .map(|local| batch.child_count_by_local(local).unwrap())
            .collect::<Vec<_>>(),
        [1, 1, 1, 0, 0]
    );
    assert_eq!(control.live.get(), 1);
    assert!(control.work > 0);

    drop(batch);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn child_ordinals_preserve_sibling_order_independently_of_local_ids() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(0, 1)), trs(parent(0, 0))];
    let mut control = TestControl::default();

    let batch = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("ordinal-ordered siblings must validate");

    assert_eq!(batch.canonical_order(), &[0, 2, 1]);
    assert_eq!(batch.canonical_index_by_local(), &[1, 3, 2]);
}

#[test]
fn local_node_array_reordering_preserves_the_canonical_tree() {
    use crate::canonical_scene::store::typed_storage::NodeStorage;

    fn canonical_shape(storage: &NodeStorage) -> Vec<(Vec<u32>, Option<AuthoredTransformKind>)> {
        storage
            .nodes
            .iter()
            .map(|node| {
                let children = node
                    .children
                    .get(&storage.children)
                    .expect("written child ranges must address actual storage")
                    .iter()
                    .map(|child| child.0)
                    .collect();
                let kind = node.transform.authored().map(|transform| transform.kind());
                (children, kind)
            })
            .collect()
    }

    let roots_a = [NodeLocalId::new(0)];
    let nodes_a = [
        trs(Presence::Absent),
        matrix(parent(0, 1)),
        trs(parent(0, 0)),
    ];
    let roots_b = [NodeLocalId::new(2)];
    let nodes_b = [
        matrix(parent(2, 1)),
        trs(parent(2, 0)),
        trs(Presence::Absent),
    ];
    let mut control_a = TestControl::default();
    let mut control_b = TestControl::default();
    let batch_a = compile(
        Presence::Present(&roots_a),
        &nodes_a,
        SceneValidationLimits::default(),
        &mut control_a,
    )
    .expect("first local layout must validate");
    let batch_b = compile(
        Presence::Present(&roots_b),
        &nodes_b,
        SceneValidationLimits::default(),
        &mut control_b,
    )
    .expect("reordered local layout must validate");

    let spatial = empty_spatial(&mut control_a);
    let actual_a = batch_a
        .build(&spatial, &mut control_a)
        .expect("first canonical tree must build")
        .0;
    let actual_b = batch_b
        .build(&spatial, &mut control_b)
        .expect("reordered canonical tree must build")
        .0;

    assert_eq!(
        canonical_shape(&actual_a),
        canonical_shape(&actual_b),
        "canonical identity and sibling order must not depend on producer-local indices"
    );
}

#[test]
fn invalid_node_names_are_checked_by_the_writer_with_original_local_indices() {
    let roots = [NodeLocalId::new(2)];
    let nodes = [
        trs(parent(2, 1)).with_name("bad\nname"),
        trs(parent(2, 0)),
        trs(Presence::Absent),
    ];
    let mut control = TestControl::default();
    let construction = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("the forest compiler measures names without scanning their contents");
    assert_eq!(construction.canonical_order(), &[2, 1, 0]);
    assert_eq!(construction.canonical_index_by_local(), &[3, 2, 1]);
    assert_eq!(construction.canonical_bytes(), expected_node_bytes(3, 8));
    let spatial = empty_spatial(&mut control);
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            construction.build(&spatial, &mut control),
            Err(NodeStorageBuildError::Node(
                NodeAuthoringSemanticError::InvalidName { node: 0, .. }
            ))
        ));
    });
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    assert_eq!(construction.canonical_index_by_local(), &[3, 2, 1]);
    drop(construction);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);
}

#[test]
fn invalid_child_ordinals_are_rejected_before_materialization() {
    let single_roots = [NodeLocalId::new(0)];
    let single_nodes = [trs(Presence::Absent), trs(parent(0, 1))];
    let mut control = TestControl::default();

    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&single_roots),
            &single_nodes,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::ChildOrdinalOutOfRange {
            node: 1,
            parent: 0,
            ordinal: 1,
            child_count: 1
        }
    ));

    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(0, 0)), trs(parent(0, 0))];
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::DuplicateChildOrdinal {
            parent: 0,
            ordinal: 0,
            first: 1,
            duplicate: 2
        }
    ));
}

#[test]
fn matrix_and_trs_variants_use_the_same_initialized_node_footprint() {
    let roots = [NodeLocalId::new(0)];
    let trs_nodes = [trs(Presence::Absent)];
    let matrix_nodes = [matrix(Presence::Absent)];
    let expected = expected_node_bytes(1, 0);
    let limits = SceneValidationLimits::default().with_max_canonical_bytes(expected);
    let mut control = TestControl::default();
    let trs_batch = compile(Presence::Present(&roots), &trs_nodes, limits, &mut control).unwrap();
    let matrix_batch = compile(
        Presence::Present(&roots),
        &matrix_nodes,
        limits,
        &mut control,
    )
    .unwrap();
    assert_eq!(trs_batch.canonical_bytes(), expected);
    assert_eq!(matrix_batch.canonical_bytes(), expected);
    assert_eq!(trs_batch.semantic_cell_count(), 10 + 2);
    assert_eq!(matrix_batch.semantic_cell_count(), 16 + 2);
    drop((trs_batch, matrix_batch));
    assert_eq!(control.live.get(), 0);
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &matrix_nodes,
            limits.with_max_canonical_bytes(expected - 1),
            &mut control,
        )),
        NodeAuthoringSemanticError::LimitExceeded {
            limit: NodeAuthoringLimit::CanonicalBytes, actual, maximum,
        } if actual == expected && maximum + 1 == expected
    ));
    assert_eq!(control.live.get(), 0);
}

#[test]
fn present_empty_is_valid_and_absent_is_not() {
    let roots = [];
    let nodes = [];
    let mut control = TestControl::default();

    let batch = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default().with_max_canonical_bytes(expected_node_bytes(0, 0)),
        &mut control,
    )
    .expect("present empty forest");
    assert_eq!(batch.canonical_node_count(), 1);
    assert_eq!(batch.reference_count(), 0);
    assert_eq!(batch.semantic_cell_count(), 0);
    assert_eq!(batch.canonical_bytes(), expected_node_bytes(0, 0));
    assert!(batch.canonical_order().is_empty());
    assert!(batch.canonical_index_by_local().is_empty());
    drop(batch);

    assert!(matches!(
        expect_semantic(compile(
            Presence::Absent,
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::RootsAbsent
    ));
    assert_eq!(control.last_work(), Some(SceneValidationWork::GraphNode));
}

#[test]
fn out_of_range_root_and_parent_are_rejected() {
    let nodes = [trs(Presence::Absent)];
    let roots = [NodeLocalId::new(1)];
    let mut control = TestControl::default();
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::RootOutOfRange {
            root_index: 0,
            root: 1,
            node_count: 1
        }
    ));

    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(2, 0))];
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::ParentOutOfRange {
            node: 1,
            parent: 2,
            node_count: 2
        }
    ));
}

#[test]
fn duplicate_roots_and_root_parent_mismatches_are_rejected() {
    let duplicate_roots = [NodeLocalId::new(0), NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&duplicate_roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::DuplicateRoot {
            root: 0,
            duplicate_index: 1
        }
    ));

    let roots = [NodeLocalId::new(0), NodeLocalId::new(1)];
    let nodes = [trs(parent(1, 0)), trs(Presence::Absent)];
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::RootHasParent { root: 0, parent: 1 }
    ));

    let roots = [];
    let nodes = [trs(Presence::Absent)];
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::MissingRoot { node: 0 }
    ));
}

#[test]
fn self_parent_and_cycles_are_rejected() {
    let roots = [NodeLocalId::new(0)];
    let self_parent = [trs(Presence::Absent), trs(parent(1, 0))];
    let mut control = TestControl::default();
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &self_parent,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::SelfParent { node: 1 }
    ));

    let cycle = [trs(Presence::Absent), trs(parent(2, 0)), trs(parent(1, 0))];
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &cycle,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::Cycle { node } if node == 1 || node == 2
    ));
}

#[test]
fn depth_limit_is_enforced_during_iterative_resolution() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(0, 0)), trs(parent(1, 0))];
    let mut control = TestControl::default();

    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default().with_max_depth(3),
            &mut control,
        )),
        NodeAuthoringSemanticError::LimitExceeded {
            limit: NodeAuthoringLimit::Depth,
            actual: 4,
            maximum: 3
        }
    ));
}

#[test]
fn depth_limits_include_the_synthetic_root() {
    let empty_roots = [];
    let empty_nodes = [];
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();

    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&empty_roots),
            &empty_nodes,
            SceneValidationLimits::default().with_max_depth(0),
            &mut control,
        )),
        NodeAuthoringSemanticError::LimitExceeded {
            limit: NodeAuthoringLimit::Depth,
            actual: 1,
            maximum: 0
        }
    ));
    drop(
        compile(
            Presence::Present(&empty_roots),
            &empty_nodes,
            SceneValidationLimits::default().with_max_depth(1),
            &mut control,
        )
        .expect("the synthetic root alone has depth one"),
    );
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default().with_max_depth(1),
            &mut control,
        )),
        NodeAuthoringSemanticError::LimitExceeded {
            limit: NodeAuthoringLimit::Depth,
            actual: 2,
            maximum: 1
        }
    ));
    drop(
        compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default().with_max_depth(2),
            &mut control,
        )
        .expect("one source root below the synthetic root has depth two"),
    );
}

#[test]
fn node_edge_semantic_reference_scratch_and_work_limits_are_typed() {
    let empty_roots = [];
    let empty_nodes = [];
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];

    let cases = [
        (
            Presence::Present(empty_roots.as_slice()),
            empty_nodes.as_slice(),
            SceneValidationLimits::default().with_max_nodes(0),
            NodeAuthoringLimit::Nodes,
        ),
        (
            Presence::Present(roots.as_slice()),
            nodes.as_slice(),
            SceneValidationLimits::default().with_max_payload_cells(11),
            NodeAuthoringLimit::SemanticCells,
        ),
        (
            Presence::Present(roots.as_slice()),
            nodes.as_slice(),
            SceneValidationLimits::default().with_max_edges(0),
            NodeAuthoringLimit::Edges,
        ),
        (
            Presence::Present(roots.as_slice()),
            nodes.as_slice(),
            SceneValidationLimits::default().with_max_references(0),
            NodeAuthoringLimit::References,
        ),
        (
            Presence::Present(roots.as_slice()),
            nodes.as_slice(),
            SceneValidationLimits::default()
                .with_max_canonical_bytes(expected_node_bytes(1, 0) - 1),
            NodeAuthoringLimit::CanonicalBytes,
        ),
        (
            Presence::Present(roots.as_slice()),
            nodes.as_slice(),
            SceneValidationLimits::default().with_max_scratch_bytes(0),
            NodeAuthoringLimit::ScratchBytes,
        ),
        (
            Presence::Present(empty_roots.as_slice()),
            empty_nodes.as_slice(),
            SceneValidationLimits::default().with_max_work(0),
            NodeAuthoringLimit::Work,
        ),
    ];

    for (roots, nodes, limits, expected_limit) in cases {
        let mut control = TestControl::default();
        assert!(matches!(
            expect_semantic(compile(roots, nodes, limits, &mut control)),
            NodeAuthoringSemanticError::LimitExceeded { limit, .. }
                if limit == expected_limit
        ));
    }
}

#[test]
fn initial_cancellation_and_control_budget_rejection_are_control_failures() {
    let roots = [];
    let nodes = [];
    let mut cancelled = TestControl {
        cancel_on_poll: Some(1),
        ..TestControl::default()
    };
    assert!(matches!(
        compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut cancelled,
        ),
        Err(NodeAuthoringFailure::Control(TestControlError::Cancelled))
    ));
    assert_eq!(cancelled.reserves, 0);
    assert_eq!(cancelled.work, 0);

    let mut budget = TestControl {
        reject_work_after: Some(0),
        ..TestControl::default()
    };
    assert!(matches!(
        compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut budget,
        ),
        Err(NodeAuthoringFailure::Control(
            TestControlError::WorkRejected
        ))
    ));
    assert_eq!(budget.reserves, 0);
}

#[test]
fn periodic_cancellation_releases_live_scratch() {
    let nodes = vec![trs(Presence::Absent); 64];
    let roots = (0_u32..64).map(NodeLocalId::new).collect::<Vec<_>>();
    let mut control = TestControl {
        cancel_on_poll: Some(2),
        ..TestControl::default()
    };

    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            compile(
                Presence::Present(&roots),
                &nodes,
                SceneValidationLimits::default(),
                &mut control,
            ),
            Err(NodeAuthoringFailure::Control(TestControlError::Cancelled))
        ));
    });
    assert_eq!(control.work, crate::SCENE_VALIDATION_POLL_INTERVAL);
    assert_eq!(control.reserves, 1);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
}

#[test]
fn final_poll_cancellation_releases_real_compiled_graph_buffers() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl {
        cancel_on_poll: Some(2),
        ..TestControl::default()
    };

    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            compile(
                Presence::Present(&roots),
                &nodes,
                SceneValidationLimits::default(),
                &mut control,
            ),
            Err(NodeAuthoringFailure::Control(TestControlError::Cancelled))
        ));
    });
    assert!(control.peak_bytes() > 0);
    assert_eq!(control.reserves, 1);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
}

#[test]
fn semantic_failure_releases_graph_scratch() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(2, 0)), trs(parent(1, 0))];
    let mut control = TestControl::default();

    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            compile(
                Presence::Present(&roots),
                &nodes,
                SceneValidationLimits::default(),
                &mut control,
            ),
            Err(NodeAuthoringFailure::Semantic(
                NodeAuthoringSemanticError::Cycle { .. }
            ))
        ));
    });
    assert_eq!(control.reserves, 1);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
}

#[test]
fn graph_scratch_peak_is_admitted_before_growth_and_all_buffers_drop() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut baseline_control = TestControl::default();
    let baseline = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut baseline_control,
    )
    .expect("baseline forest must compile");
    let peak = baseline_control.peak_bytes();
    assert!(peak >= baseline.scratch_bytes());
    assert!(baseline.scratch_bytes() > 0);
    assert_eq!(
        baseline_control.current_bytes.get(),
        baseline.scratch_bytes()
    );
    drop(baseline);
    assert_eq!(baseline_control.live.get(), 0);
    assert_eq!(baseline_control.current_bytes.get(), 0);

    let mut control = TestControl::default();
    let allocations = allocation_counter::measure(|| {
        let construction = compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default().with_max_scratch_bytes(peak),
            &mut control,
        )
        .expect("the actual graph peak must fit an inclusive scratch limit");
        assert_eq!(control.current_bytes.get(), construction.scratch_bytes());
        assert_eq!(control.live.get(), 1);
        drop(construction);
    });
    assert!(allocations.count_total > 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);

    let mut denied = TestControl::default();
    assert!(matches!(
        expect_semantic(compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default().with_max_scratch_bytes(peak - 1),
            &mut denied,
        )),
        NodeAuthoringSemanticError::LimitExceeded {
            limit: NodeAuthoringLimit::ScratchBytes,
            ..
        }
    ));
    assert_eq!(denied.reserves, 0);
}
