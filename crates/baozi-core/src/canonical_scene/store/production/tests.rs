use std::sync::OnceLock;

use thiserror::Error;

use crate::canonical_scene::store::typed_storage::build::TypedStorageBuildControl;
use crate::canonical_scene::store::typed_storage::node::build::{
    NodeConstruction, NodeStorageBuildError, measure_nodes,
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
    _geometry: &GeometryAuthoringBatch<'_, '_>,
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

#[derive(Default)]
struct TestControl {
    polls: u64,
    work: u64,
    cancel_on_poll: Option<u64>,
    reject_work_after: Option<u64>,
}

impl TestControl {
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
}

fn measure_node_shape<'a>(
    roots: Presence<&'a [NodeLocalId]>,
    nodes: &'a [NodeAuthoringNode<'a>],
    limits: SceneValidationLimits,
    control: &mut TestControl,
) -> Result<NodeConstruction<'a>, NodeAuthoringFailure<TestControlError>> {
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
    result: Result<NodeConstruction<'_>, NodeAuthoringFailure<TestControlError>>,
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
fn single_trs_builds_its_final_rows() {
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
    let spatial = empty_spatial(&mut control);
    let before_write = control.work;
    let (actual, _) = shape
        .build(&spatial, &mut control)
        .expect("the actual node writer must accept the measured forest");
    assert_eq!(control.work - before_write, 4);
    assert_eq!(actual.authored_node_count(), 1);
    assert_eq!(
        actual.nodes[0].children.get(&actual.children).unwrap()[0].0,
        1
    );
    assert_eq!(
        actual.nodes[1].transform.authored(),
        Some(nodes[0].authored_transform())
    );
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
    assert!(control.work > 0);

    let spatial = empty_spatial(&mut control);
    let (actual, _) = batch
        .build(&spatial, &mut control)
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
    let (actual, _) = batch
        .build(&spatial, &mut control)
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
    let spatial = empty_spatial(&mut control);
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            shape.build(&spatial, &mut control),
            Err(NodeStorageBuildError::Node(
                NodeAuthoringSemanticError::InvalidName { node: 0, .. }
            ))
        ));
    });
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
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
        shape.build(&spatial, &mut control),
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
        shape.build(&spatial, &mut control),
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
fn matrix_and_trs_variants_keep_their_semantic_cell_counts() {
    let roots = [NodeLocalId::new(0)];
    let trs_nodes = [trs(Presence::Absent)];
    let matrix_nodes = [matrix(Presence::Absent)];
    let limits = SceneValidationLimits::default();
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
    assert_eq!(trs_batch.semantic_cell_count(), 10 + 2);
    assert_eq!(matrix_batch.semantic_cell_count(), 16 + 2);
}

#[test]
fn present_empty_is_valid_and_absent_is_not() {
    let roots = [];
    let nodes = [];
    let mut control = TestControl::default();

    let batch = measure_node_shape(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .expect("present empty forest");
    assert_eq!(batch.canonical_node_count(), 1);
    assert_eq!(batch.reference_count(), 0);
    assert_eq!(batch.semantic_cell_count(), 0);
    assert_eq!(batch.authored_node_count(), 0);
    assert_eq!(batch.source_root_count(), 0);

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
fn node_edge_semantic_and_reference_limits_are_typed() {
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
}
