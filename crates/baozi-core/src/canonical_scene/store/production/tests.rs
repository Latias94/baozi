use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

use thiserror::Error;

use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildControl;
use crate::canonical_scene::store::typed_storage::node::build::{
    NodeBuildShape, NodeStorageBuildError, build_nodes, measure_nodes,
};
use crate::canonical_scene::store::typed_storage::spatial::SpatialStorage;
use crate::canonical_scene::store::typed_storage::validation::TypedStorageValidationControl;
use crate::entity::{AuthoredTransform, AuthoredTransformKind};
use crate::math::Mat4;
use crate::provenance::{ResourceIdentity, SourceObjectKind, SourceObjectLocator};
use crate::{FormatId, SceneValidationLimits};

use super::*;

mod animation;
mod appearance;
mod cadence;
mod deformation;
mod geometry;
mod profile;
mod relation_limits;
mod scene;
mod spatial;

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
    origins: [SourceOriginAuthoring; 1],
}

impl ProfileFixture {
    fn batch(&self) -> ProfileAuthoringBatch<'_> {
        ProfileAuthoringBatch::new(
            &self.resources,
            &self.sources,
            MetadataAuthoringBatch::empty(),
        )
        .with_source_origins(&self.origins)
    }
}

fn profile_fixture(
    _spatial: SpatialAuthoringBatch<'_>,
    _nodes: NodeAuthoringBatch<'_>,
    _appearance: AppearanceAuthoringBatch<'_>,
    _geometry: GeometryAuthoringBatch<'_>,
    _deformation: DeformationAuthoringBatch<'_>,
    _animation: AnimationAuthoringBatch<'_>,
) -> ProfileFixture {
    let vocabulary = profile_fixture_vocabulary();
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
        origins: [SourceOriginAuthoring::new(
            ProfileOwner::Scene,
            SourceIdentityLocalId::new(0),
        )],
    }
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
    reserves: u64,
    resizes: u64,
    cancel_on_poll: Option<u64>,
    reject_work_after: Option<u64>,
}

impl TestControl {
    fn peak_bytes(&self) -> u64 {
        self.peak_bytes.get()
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

    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        if bytes == 0 {
            return Ok(action());
        }
        for _ in 1..bytes {
            self.run_action(|| ())?;
        }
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

    fn run_unit<R>(&mut self, action: impl FnMut() -> R) -> Result<R, Self::Error> {
        self.run_action(action)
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

fn measure_node_shape<'a>(
    roots: Presence<&'a [NodeLocalId]>,
    nodes: &'a [NodeAuthoringNode<'a>],
    limits: SceneValidationLimits,
    control: &mut TestControl,
) -> Result<NodeBuildShape, NodeAuthoringFailure<TestControlError>> {
    measure_nodes(NodeAuthoringBatch::new(roots, nodes), limits, control)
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
    result: Result<NodeBuildShape, NodeAuthoringFailure<TestControlError>>,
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
fn single_trs_measurement_releases_scratch_before_controlled_node_writes() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl::default();

    let shape = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("single TRS node must be measurable");

    assert!(control.work > 0);
    assert_eq!(shape.scratch_bytes(), 0);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);
    let spatial = empty_spatial(&mut control);
    let before_write = control.work;
    let (actual, _) = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        shape,
        &spatial,
        &mut control,
    )
    .expect("the actual node writer must accept the measured forest");
    assert_eq!(control.work - before_write, shape.build_work());
    assert_eq!(actual.authored_node_count(), 1);
    assert_eq!(
        actual.nodes[0].children.get(&actual.children).unwrap()[0].0,
        1
    );
    assert_eq!(
        actual.nodes[1].transform.authored(),
        Some(nodes[0].authored_transform())
    );
    assert_eq!(control.live.get(), 0);
}

#[test]
fn valid_forest_keeps_local_node_order_and_declared_root_order() {
    let roots = [NodeLocalId::new(2), NodeLocalId::new(0)];
    let nodes = [
        trs(Presence::Absent),
        matrix(parent(0, 0)),
        matrix(Presence::Absent),
        trs(parent(2, 0)),
        trs(parent(1, 0)),
    ];
    let mut control = TestControl::default();

    let batch = measure_node_shape(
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
    assert_eq!(batch.scratch_bytes(), 0);
    assert_eq!(control.live.get(), 0);
    assert!(control.work > 0);

    let spatial = empty_spatial(&mut control);
    let (actual, _) = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        batch,
        &spatial,
        &mut control,
    )
    .expect("the final forest must build in authored order");
    let children: Vec<Vec<u32>> = actual
        .nodes
        .iter()
        .map(|node| {
            node.children
                .get(&actual.children)
                .unwrap()
                .iter()
                .map(|child| child.0)
                .collect()
        })
        .collect();
    assert_eq!(
        children,
        [vec![3, 1], vec![2], vec![5], vec![4], vec![], vec![]]
    );
    for (local, source) in nodes.iter().enumerate() {
        assert_eq!(
            actual.nodes[local + 1].transform.authored(),
            Some(source.authored_transform())
        );
    }
    assert_eq!(control.live.get(), 0);
}

#[test]
fn child_ordinals_preserve_sibling_order_independently_of_local_ids() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(0, 1)), trs(parent(0, 0))];
    let mut control = TestControl::default();

    let batch = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("ordinal-ordered siblings must validate");

    let spatial = empty_spatial(&mut control);
    let (actual, _) = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        batch,
        &spatial,
        &mut control,
    )
    .expect("sibling ordinals must determine the final child range");
    assert_eq!(
        actual.nodes[1]
            .children
            .get(&actual.children)
            .unwrap()
            .iter()
            .map(|child| child.0)
            .collect::<Vec<_>>(),
        [3, 2]
    );
}

#[test]
fn local_node_array_reordering_changes_rows_and_preserves_source_associations() {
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
    let batch_a = measure_node_shape(
        Presence::Present(&roots_a),
        &nodes_a,
        SceneValidationLimits::default(),
        &mut control_a,
    )
    .expect("first local layout must validate");
    let batch_b = measure_node_shape(
        Presence::Present(&roots_b),
        &nodes_b,
        SceneValidationLimits::default(),
        &mut control_b,
    )
    .expect("reordered local layout must validate");

    let spatial = empty_spatial(&mut control_a);
    let actual_a = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots_a), &nodes_a),
        batch_a,
        &spatial,
        &mut control_a,
    )
    .expect("first canonical tree must build")
    .0;
    let actual_b = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots_b), &nodes_b),
        batch_b,
        &spatial,
        &mut control_b,
    )
    .expect("reordered canonical tree must build")
    .0;

    assert_eq!(
        canonical_shape(&actual_a),
        [
            (vec![1], None),
            (vec![3, 2], Some(AuthoredTransformKind::Trs)),
            (vec![], Some(AuthoredTransformKind::Matrix)),
            (vec![], Some(AuthoredTransformKind::Trs)),
        ]
    );
    assert_eq!(
        canonical_shape(&actual_b),
        [
            (vec![3], None),
            (vec![], Some(AuthoredTransformKind::Matrix)),
            (vec![], Some(AuthoredTransformKind::Trs)),
            (vec![2, 1], Some(AuthoredTransformKind::Trs)),
        ]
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
    let shape = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("node measurement counts names without scanning their contents");
    assert_eq!(shape.canonical_bytes(), expected_node_bytes(3, 8));
    assert_eq!(shape.scratch_bytes(), 0);
    let spatial = empty_spatial(&mut control);
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            build_nodes(
                NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
                shape,
                &spatial,
                &mut control,
            ),
            Err(NodeStorageBuildError::Node(
                NodeAuthoringSemanticError::InvalidName { node: 0, .. }
            ))
        ));
    });
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);
}

#[test]
fn invalid_child_ordinals_are_rejected_by_the_final_adjacency_writer() {
    let single_roots = [NodeLocalId::new(0)];
    let single_nodes = [trs(Presence::Absent), trs(parent(0, 1))];
    let mut control = TestControl::default();

    let shape = measure_node_shape(
        Presence::Present(&single_roots),
        &single_nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("ordinal validation uses final child ranges");
    let spatial = empty_spatial(&mut control);
    assert!(matches!(
        build_nodes(
            NodeAuthoringBatch::new(Presence::Present(&single_roots), &single_nodes),
            shape,
            &spatial,
            &mut control,
        ),
        Err(NodeStorageBuildError::Node(
            NodeAuthoringSemanticError::ChildOrdinalOutOfRange {
                node: 1,
                parent: 0,
                ordinal: 1,
                child_count: 1
            }
        ))
    ));

    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(0, 0)), trs(parent(0, 0))];
    let shape = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("duplicate slots are checked while writing final adjacency");
    assert!(matches!(
        build_nodes(
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
            shape,
            &spatial,
            &mut control,
        ),
        Err(NodeStorageBuildError::Node(
            NodeAuthoringSemanticError::DuplicateChildOrdinal {
                parent: 0,
                ordinal: 0,
                first: 1,
                duplicate: 2
            }
        ))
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
    let trs_batch =
        measure_node_shape(Presence::Present(&roots), &trs_nodes, limits, &mut control).unwrap();
    let matrix_batch = measure_node_shape(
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
    assert_eq!(control.live.get(), 0);
    assert!(matches!(
        expect_semantic(measure_node_shape(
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

    let batch = measure_node_shape(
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
    assert_eq!(batch.authored_node_count(), 0);
    assert_eq!(batch.source_root_count(), 0);
    assert_eq!(batch.scratch_bytes(), 0);
    assert_eq!(control.reserves, 0);
    assert_eq!(control.live.get(), 0);

    assert!(matches!(
        expect_semantic(measure_node_shape(
            Presence::Absent,
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::RootsAbsent
    ));
}

#[test]
fn out_of_range_root_and_parent_are_rejected() {
    let nodes = [trs(Presence::Absent)];
    let roots = [NodeLocalId::new(1)];
    let mut control = TestControl::default();
    assert!(matches!(
        expect_semantic(measure_node_shape(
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
        expect_semantic(measure_node_shape(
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
        expect_semantic(measure_node_shape(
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
        expect_semantic(measure_node_shape(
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
        expect_semantic(measure_node_shape(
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
        expect_semantic(measure_node_shape(
            Presence::Present(&roots),
            &self_parent,
            SceneValidationLimits::default(),
            &mut control,
        )),
        NodeAuthoringSemanticError::SelfParent { node: 1 }
    ));

    let cycle = [trs(Presence::Absent), trs(parent(2, 0)), trs(parent(1, 0))];
    assert!(matches!(
        expect_semantic(measure_node_shape(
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
        expect_semantic(measure_node_shape(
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
        expect_semantic(measure_node_shape(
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
    measure_node_shape(
        Presence::Present(&empty_roots),
        &empty_nodes,
        SceneValidationLimits::default().with_max_depth(1),
        &mut control,
    )
    .expect("the synthetic root alone has depth one");
    assert!(matches!(
        expect_semantic(measure_node_shape(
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
    measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default().with_max_depth(2),
        &mut control,
    )
    .expect("one source root below the synthetic root has depth two");
}

#[test]
fn node_edge_semantic_reference_and_scratch_limits_are_typed() {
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
    ];

    for (roots, nodes, limits, expected_limit) in cases {
        let mut control = TestControl::default();
        assert!(matches!(
            expect_semantic(measure_node_shape(roots, nodes, limits, &mut control)),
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
        measure_node_shape(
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
        measure_node_shape(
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
fn measurement_poll_cancellation_releases_real_graph_scratch() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut control = TestControl {
        cancel_on_poll: Some(2),
        ..TestControl::default()
    };

    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            measure_node_shape(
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
            measure_node_shape(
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
fn graph_scratch_peak_is_admitted_and_released_before_measurement_returns() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent)];
    let mut baseline_control = TestControl::default();
    let baseline = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut baseline_control,
    )
    .expect("baseline forest must be measurable");
    let peak = baseline_control.peak_bytes();
    assert!(peak > 0);
    assert_eq!(baseline.scratch_bytes(), 0);
    assert_eq!(baseline_control.live.get(), 0);
    assert_eq!(baseline_control.current_bytes.get(), 0);

    let mut control = TestControl::default();
    let allocations = allocation_counter::measure(|| {
        let construction = measure_node_shape(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default().with_max_scratch_bytes(peak),
            &mut control,
        )
        .expect("the actual graph peak must fit an inclusive scratch limit");
        assert_eq!(construction.scratch_bytes(), 0);
        assert_eq!(control.current_bytes.get(), 0);
        assert_eq!(control.live.get(), 0);
    });
    assert!(allocations.count_total > 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.current_bytes.get(), 0);

    let mut denied = TestControl::default();
    assert!(matches!(
        expect_semantic(measure_node_shape(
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
