use std::cell::Cell;
use std::rc::Rc;

use super::build::{
    NodeBuildShape, NodeStorageBuildError, NodeStorageShape, build_nodes, measure_nodes,
};
use super::*;
use crate::canonical_scene::store::production::CanonicalAuthoringControl;
use crate::canonical_scene::store::production::input::spatial::{CameraLocalId, LightLocalId};
use crate::canonical_scene::store::production::input::{
    NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, NodeParent, Presence,
};
use crate::canonical_scene::store::typed_storage::StoredNodeIndex;
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError,
};
use crate::canonical_scene::store::typed_storage::spatial::{
    SpatialAuthoringSemanticError, SpatialStorage,
};
use crate::entity::{
    AuthoredTransform, CameraProjection, EntityNameError, LightDefinition, LightKind,
};
use crate::{Color, LocalAxes, Mat4, Quat, SceneSpace, SceneValidationLimits, Vec3};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
enum Interrupted {
    #[error("action {0}")]
    Action(u64),
    #[error("poll {0}")]
    Poll(u64),
    #[error("reserve {0}")]
    Reserve(u64),
    #[error("validate {0}")]
    Validate(u64),
    #[error("resize {0}")]
    Resize(u64),
}

// Deliberately non-Copy: graph ownership must never constrain reservation copyability.
struct Reservation {
    live: Rc<Cell<u64>>,
    bytes: Rc<Cell<u64>>,
    size: u64,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.live.set(self.live.get() - 1);
        self.bytes.set(self.bytes.get() - self.size);
    }
}

#[derive(Default)]
struct Control {
    work: u64,
    strings: u64,
    polls: u64,
    reserves: u64,
    validates: u64,
    resizes: u64,
    live: Rc<Cell<u64>>,
    bytes: Rc<Cell<u64>>,
    stop: Option<u64>,
    stop_poll: Option<u64>,
    stop_reserve: Option<u64>,
    stop_validate: Option<u64>,
    stop_resize: Option<u64>,
    peak_bytes: u64,
    released_scratch: Option<Rc<Cell<u64>>>,
}

impl Control {
    fn run<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, Interrupted> {
        if let Some(live) = &self.released_scratch {
            assert_eq!(live.get(), 0);
        }
        if self.stop == Some(self.work) {
            return Err(Interrupted::Action(self.work));
        }
        let result = action();
        self.work += 1;
        Ok(result)
    }
}

impl CanonicalAuthoringControl for Control {
    type Error = Interrupted;
    type Reservation = Reservation;

    fn poll(&mut self) -> Result<(), Self::Error> {
        self.polls += 1;
        if self.stop_poll == Some(self.polls) {
            return Err(Interrupted::Poll(self.polls));
        }
        Ok(())
    }

    fn run_unit<T>(&mut self, action: impl FnMut() -> T) -> Result<T, Self::Error> {
        self.run(action)
    }

    fn reserve_scratch(&mut self, size: u64) -> Result<Reservation, Self::Error> {
        self.reserves += 1;
        if self.stop_reserve == Some(self.reserves) {
            return Err(Interrupted::Reserve(self.reserves));
        }
        self.live.set(self.live.get() + 1);
        self.bytes.set(self.bytes.get() + size);
        self.peak_bytes = self.peak_bytes.max(self.bytes.get());
        Ok(Reservation {
            live: Rc::clone(&self.live),
            bytes: Rc::clone(&self.bytes),
            size,
        })
    }

    fn validate_scratch(&mut self, _: &Reservation) -> Result<(), Self::Error> {
        self.validates += 1;
        if self.stop_validate == Some(self.validates) {
            return Err(Interrupted::Validate(self.validates));
        }
        Ok(())
    }

    fn resize_scratch(
        &mut self,
        reservation: &mut Reservation,
        size: u64,
    ) -> Result<(), Self::Error> {
        self.resizes += 1;
        if self.stop_resize == Some(self.resizes) {
            return Err(Interrupted::Resize(self.resizes));
        }
        self.bytes.set(self.bytes.get() - reservation.size + size);
        self.peak_bytes = self.peak_bytes.max(self.bytes.get());
        reservation.size = size;
        Ok(())
    }
}

impl TypedStorageBuildControl for Control {
    type Error = Interrupted;

    fn run_unit<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, Self::Error> {
        self.run(action)
    }

    fn run_string_units<T>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> T,
    ) -> Result<T, Self::Error> {
        if bytes == 0 {
            return Ok(action());
        }
        for _ in 1..bytes {
            self.run(|| ())?;
            self.strings += 1;
        }
        let result = self.run(action)?;
        self.strings += 1;
        Ok(result)
    }
}

fn parent(node: u32, ordinal: u32) -> Presence<NodeParent> {
    Presence::Present(NodeParent::new(NodeLocalId::new(node), ordinal))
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
        AuthoredTransform::try_matrix(Mat4::IDENTITY).unwrap(),
        Presence::Absent,
        Presence::Absent,
    )
}

fn measure<'a>(
    roots: Presence<&'a [NodeLocalId]>,
    nodes: &'a [NodeAuthoringNode<'a>],
    limits: SceneValidationLimits,
    control: &mut Control,
) -> Result<NodeBuildShape, NodeAuthoringFailure<Interrupted>> {
    measure_nodes(NodeAuthoringBatch::new(roots, nodes), limits, control)
}

fn spatial() -> SpatialStorage {
    SpatialStorage {
        space: SceneSpace::STANDARD_TARGET,
        cameras: vec![
            CameraProjection::perspective(LocalAxes::STANDARD, 1.0, None, 0.1, None).unwrap(),
        ],
        lights: vec![
            LightDefinition::try_from_scaled_linear_srgb(
                LightKind::directional(),
                LocalAxes::STANDARD,
                Color::WHITE,
                1.0,
            )
            .unwrap(),
        ],
    }
}

#[test]
fn final_local_rows_keep_declared_root_and_child_order_after_graph_scratch_drops() {
    let roots = [NodeLocalId::new(2), NodeLocalId::new(1)];
    let nodes = [
        trs(parent(2, 0)),
        matrix(Presence::Absent),
        matrix(Presence::Absent),
        trs(parent(0, 0)),
        trs(parent(2, 1)),
        trs(parent(1, 0)),
    ];
    let mut control = Control::default();
    let mut measured = None;
    let allocations = allocation_counter::measure(|| {
        measured = Some(
            measure(
                Presence::Present(&roots),
                &nodes,
                SceneValidationLimits::default().with_max_depth(4),
                &mut control,
            )
            .unwrap(),
        );
    });
    let shape = measured.unwrap();
    assert_eq!(allocations.count_total, 1);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    assert_eq!(shape.canonical_node_count(), 7);
    assert_eq!(shape.authored_node_count(), 6);
    assert_eq!(shape.source_root_count(), 2);
    assert_eq!(shape.reference_count(), 6);
    assert_eq!(shape.edge_count(), 6);
    assert_eq!(shape.semantic_cell_count(), 32 + 40 + 12);
    assert_eq!(shape.scratch_bytes(), 0);
    assert_eq!(control.bytes.get(), 0);
    assert_eq!(control.live.get(), 0);
    let mut writer = Control {
        released_scratch: Some(Rc::clone(&control.live)),
        ..Control::default()
    };
    let (actual, bytes) = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        shape,
        &spatial(),
        &mut writer,
    )
    .unwrap();
    assert_eq!(writer.work, shape.build_work());
    assert_eq!(writer.work, 5 * nodes.len() as u64 + roots.len() as u64 + 2);
    assert_eq!(shape.storage_shape().work().unwrap(), 13);
    assert_eq!(
        actual.roots().unwrap(),
        [StoredNodeIndex(3), StoredNodeIndex(2)]
    );
    assert_eq!(actual.children, [3, 2, 4, 6, 1, 5].map(StoredNodeIndex));
    assert_eq!(
        actual.nodes[1].children.get(&actual.children).unwrap(),
        [StoredNodeIndex(4)]
    );
    assert_eq!(
        actual.nodes[2].children.get(&actual.children).unwrap(),
        [StoredNodeIndex(6)]
    );
    assert_eq!(
        actual.nodes[3].children.get(&actual.children).unwrap(),
        [StoredNodeIndex(1), StoredNodeIndex(5)]
    );
    assert_eq!(
        NodeStorageShape::for_storage(&actual).unwrap(),
        shape.storage_shape()
    );
    assert_eq!(
        bytes,
        (actual.nodes.capacity() * std::mem::size_of_val(&actual.nodes[0])
            + actual.children.capacity() * std::mem::size_of::<StoredNodeIndex>()) as u64
    );

    for (local, node) in nodes.iter().enumerate() {
        assert!(
            actual.nodes[local + 1]
                .transform
                .authored()
                .unwrap()
                .has_same_authored_bits(node.authored_transform())
        );
    }
    assert_eq!(actual.nodes.len(), 7);
}

#[test]
fn descriptor_cells_keep_scalar_and_attachment_limits_without_scalar_work() {
    let roots = [NodeLocalId::new(0)];
    let mut work = Vec::new();
    for (node, cells) in [(trs(Presence::Absent), 12), (matrix(Presence::Absent), 18)] {
        let nodes = [node];
        let mut control = Control::default();
        let shape = measure(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        )
        .unwrap();
        assert_eq!(shape.semantic_cell_count(), cells);
        assert_eq!(shape.build_work(), 8);
        work.push(control.work);
    }
    assert_eq!(work[0], work[1]);
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Present(CameraLocalId::new(0)),
        Presence::Present(LightLocalId::new(0)),
    )];
    let shape = measure(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(shape.semantic_cell_count(), 10 + 2 + 2);
    assert_eq!(shape.edge_count(), 1 + 2);
    assert_eq!(shape.reference_count(), 1 + 2);
    let (actual, _) = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        shape,
        &spatial(),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(actual.nodes[1].camera, Some(0));
    assert_eq!(actual.nodes[1].light, Some(0));
    let exact = SceneValidationLimits::default()
        .with_max_nodes(2)
        .with_max_edges(3)
        .with_max_references(3)
        .with_max_payload_cells(14)
        .with_max_canonical_bytes(shape.canonical_bytes());
    measure(
        Presence::Present(&roots),
        &nodes,
        exact,
        &mut Control::default(),
    )
    .unwrap();
    for (limits, expected) in [
        (exact.with_max_nodes(1), NodeAuthoringLimit::Nodes),
        (exact.with_max_edges(2), NodeAuthoringLimit::Edges),
        (exact.with_max_references(2), NodeAuthoringLimit::References),
        (
            exact.with_max_payload_cells(13),
            NodeAuthoringLimit::SemanticCells,
        ),
        (
            exact.with_max_canonical_bytes(shape.canonical_bytes() - 1),
            NodeAuthoringLimit::CanonicalBytes,
        ),
    ] {
        assert!(
            matches!(measure(Presence::Present(&roots), &nodes, limits, &mut Control::default()),
            Err(NodeAuthoringFailure::Semantic(NodeAuthoringSemanticError::LimitExceeded { limit, .. })) if limit == expected)
        );
    }
}

#[test]
fn non_topological_bad_names_and_attachment_ids_report_original_producer_coordinates() {
    let roots = [NodeLocalId::new(2)];
    let source_spatial = spatial();
    for failure in 0..3 {
        let bad = match failure {
            0 => trs(parent(2, 1)).with_name("a\nb"),
            1 => NodeAuthoringNode::new(
                parent(2, 1),
                AuthoredTransform::identity_trs(),
                Presence::Present(CameraLocalId::new(1)),
                Presence::Absent,
            ),
            _ => NodeAuthoringNode::new(
                parent(2, 1),
                AuthoredTransform::identity_trs(),
                Presence::Absent,
                Presence::Present(LightLocalId::new(1)),
            ),
        };
        let nodes = [bad, trs(parent(2, 0)), trs(Presence::Absent)];
        let shape = measure(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut Control::default(),
        )
        .unwrap();
        let result = build_nodes(
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
            shape,
            &source_spatial,
            &mut Control::default(),
        );
        match failure {
            0 => assert!(matches!(
                result,
                Err(NodeStorageBuildError::Node(
                    NodeAuthoringSemanticError::InvalidName {
                        node: 0,
                        cause: EntityNameError::ControlCharacter { offset: 1 }
                    }
                ))
            )),
            1 => assert!(matches!(
                result,
                Err(NodeStorageBuildError::Spatial(
                    SpatialAuthoringSemanticError::CameraOutOfRange {
                        node: 0,
                        camera: 1,
                        camera_count: 1
                    }
                ))
            )),
            _ => assert!(matches!(
                result,
                Err(NodeStorageBuildError::Spatial(
                    SpatialAuthoringSemanticError::LightOutOfRange {
                        node: 0,
                        light: 1,
                        light_count: 1
                    }
                ))
            )),
        }
    }
}

#[test]
fn writer_preserves_closed_matrix_trs_and_utf8_name_bits() {
    let roots = [NodeLocalId::new(1)];
    let authored = AuthoredTransform::try_trs(
        Vec3::new(-0.0, f32::from_bits(1), 2.0),
        Quat::from_xyzw(-0.0, 0.0, -0.0, -1.0),
        Vec3::new(-2.0, -0.0, 3.0),
    )
    .unwrap();
    let mut authored_matrix = Mat4::IDENTITY;
    authored_matrix.cols[1][0] = 2.0;
    authored_matrix.cols[2][2] = 0.0;
    authored_matrix.cols[3][0] = -0.0;
    let nodes = [
        NodeAuthoringNode::new(parent(1, 0), authored, Presence::Absent, Presence::Absent)
            .with_name("子🙂"),
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::try_matrix(authored_matrix).unwrap(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name(""),
    ];
    let shape = measure(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut Control::default(),
    )
    .unwrap();
    let mut control = Control::default();
    let (actual, _) = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
        shape,
        &spatial(),
        &mut control,
    )
    .unwrap();
    assert_eq!(actual.names, "子🙂".as_bytes());
    assert_eq!(actual.nodes[2].name.unwrap().get(&actual.names), Some(""));
    assert_eq!(
        actual.nodes[1].name.unwrap().get(&actual.names),
        Some("子🙂")
    );
    assert_eq!(control.strings, "子🙂".len() as u64);
    assert_eq!(control.work, shape.build_work());
    let stored_matrix = actual.nodes[2].transform.authored().unwrap();
    assert!(stored_matrix.has_same_authored_bits(nodes[1].authored_transform()));
    assert!(stored_matrix.authored_trs().is_none());
    let matrix = stored_matrix.authored_matrix().unwrap();
    assert_eq!(matrix.cols[3][0].to_bits(), (-0.0_f32).to_bits());
    let stored_trs = actual.nodes[1].transform.authored().unwrap();
    assert!(stored_trs.has_same_authored_bits(authored));
    assert!(stored_trs.authored_matrix().is_none());
    let trs = stored_trs.authored_trs().unwrap();
    let translation = trs.translation();
    let scale = trs.scale();
    assert_eq!(translation.x.to_bits(), (-0.0_f32).to_bits());
    assert_eq!(translation.y.to_bits(), 1);
    assert_eq!(scale, Vec3::new(-2.0, 0.0, 3.0));
}

#[test]
fn explicit_empty_roots_and_synthetic_depth_are_preserved() {
    assert!(matches!(
        measure(
            Presence::Absent,
            &[],
            SceneValidationLimits::default(),
            &mut Control::default()
        ),
        Err(NodeAuthoringFailure::Semantic(
            NodeAuthoringSemanticError::RootsAbsent
        ))
    ));
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        measure(
            Presence::Present(&[]),
            &[],
            SceneValidationLimits::default()
                .with_max_depth(1)
                .with_max_scratch_bytes(0),
            &mut control,
        )
        .unwrap();
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(control.reserves, 0);
    let shape = measure(
        Presence::Present(&[]),
        &[],
        SceneValidationLimits::default().with_max_depth(1),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(shape.canonical_node_count(), 1);
    assert_eq!(shape.source_root_count(), 0);
    let (actual, _) = build_nodes(
        NodeAuthoringBatch::new(Presence::Present(&[]), &[]),
        shape,
        &spatial(),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(actual.roots().unwrap(), []);
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(0, 0))];
    measure(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default().with_max_depth(3),
        &mut Control::default(),
    )
    .unwrap();
    assert!(matches!(
        measure(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default().with_max_depth(2),
            &mut Control::default()
        ),
        Err(NodeAuthoringFailure::Semantic(
            NodeAuthoringSemanticError::LimitExceeded {
                limit: NodeAuthoringLimit::Depth,
                actual: 3,
                maximum: 2
            }
        ))
    ));
}

#[test]
fn root_parent_and_disconnected_cycle_failures_remain_in_graph_validation() {
    let roots = [NodeLocalId::new(0)];
    let cases = [
        (
            vec![NodeLocalId::new(2)],
            vec![trs(Presence::Absent)],
            "root",
        ),
        (
            vec![NodeLocalId::new(0), NodeLocalId::new(0)],
            vec![trs(Presence::Absent)],
            "duplicate root",
        ),
        (
            roots.to_vec(),
            vec![trs(Presence::Absent), trs(Presence::Absent)],
            "missing root",
        ),
        (
            roots.to_vec(),
            vec![trs(parent(1, 0)), trs(Presence::Absent)],
            "root parent",
        ),
        (
            roots.to_vec(),
            vec![trs(Presence::Absent), trs(parent(2, 0))],
            "parent bounds",
        ),
        (
            roots.to_vec(),
            vec![trs(Presence::Absent), trs(parent(1, 0))],
            "self parent",
        ),
        (
            roots.to_vec(),
            vec![trs(Presence::Absent), trs(parent(2, 0)), trs(parent(1, 0))],
            "cycle",
        ),
    ];
    for (roots, nodes, expected) in cases {
        let mut control = Control::default();
        let Err(NodeAuthoringFailure::Semantic(error)) = measure(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        ) else {
            panic!("{expected}")
        };
        let correct = matches!(
            (expected, error),
            (
                "root",
                NodeAuthoringSemanticError::RootOutOfRange { root: 2, .. }
            ) | (
                "duplicate root",
                NodeAuthoringSemanticError::DuplicateRoot {
                    root: 0,
                    duplicate_index: 1
                }
            ) | (
                "missing root",
                NodeAuthoringSemanticError::MissingRoot { node: 1 }
            ) | (
                "root parent",
                NodeAuthoringSemanticError::RootHasParent { root: 0, parent: 1 }
            ) | (
                "parent bounds",
                NodeAuthoringSemanticError::ParentOutOfRange {
                    node: 1,
                    parent: 2,
                    ..
                }
            ) | (
                "self parent",
                NodeAuthoringSemanticError::SelfParent { node: 1 }
            ) | ("cycle", NodeAuthoringSemanticError::Cycle { .. })
        );
        assert!(correct, "{expected}");
        assert_eq!(control.live.get(), 0);
        assert_eq!(control.bytes.get(), 0);
    }
}

#[test]
fn final_adjacency_rejects_out_of_range_and_duplicate_child_ordinals() {
    let roots = [NodeLocalId::new(0)];
    let cases = [
        vec![trs(Presence::Absent), trs(parent(0, 1))],
        vec![trs(Presence::Absent), trs(parent(0, 0)), trs(parent(0, 0))],
    ];
    let source_spatial = spatial();
    for (case, nodes) in cases.iter().enumerate() {
        let mut control = Control::default();
        let input = NodeAuthoringBatch::new(Presence::Present(&roots), nodes);
        let shape = measure_nodes(input, SceneValidationLimits::default(), &mut control).unwrap();
        assert_eq!(control.live.get(), 0);
        let mut writer = Control::default();
        let allocations = allocation_counter::measure(|| {
            let Err(NodeStorageBuildError::Node(error)) =
                build_nodes(input, shape, &source_spatial, &mut writer)
            else {
                panic!("invalid ordinal case {case}")
            };
            assert!(matches!(
                (case, error),
                (
                    0,
                    NodeAuthoringSemanticError::ChildOrdinalOutOfRange {
                        node: 1,
                        parent: 0,
                        ordinal: 1,
                        child_count: 1
                    }
                ) | (
                    1,
                    NodeAuthoringSemanticError::DuplicateChildOrdinal {
                        parent: 0,
                        ordinal: 0,
                        first: 1,
                        duplicate: 2
                    }
                )
            ));
        });
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
    }
}

#[test]
fn numeric_capacity_shape_does_not_replace_actual_root_and_parent_write_checks() {
    let roots = [NodeLocalId::new(0)];
    let good = [trs(Presence::Absent), trs(parent(0, 0)), trs(parent(0, 1))];
    let shape = measure(
        Presence::Present(&roots),
        &good,
        SceneValidationLimits::default(),
        &mut Control::default(),
    )
    .unwrap();
    let cases = [
        ([NodeLocalId::new(3)], good, "root bounds"),
        (
            roots,
            [
                trs(Presence::Absent),
                trs(Presence::Absent),
                trs(parent(0, 0)),
            ],
            "missing root",
        ),
        (
            roots,
            [trs(parent(1, 0)), trs(Presence::Absent), trs(parent(1, 1))],
            "root parent",
        ),
        (
            roots,
            [trs(Presence::Absent), trs(parent(3, 0)), trs(parent(0, 0))],
            "parent bounds",
        ),
        (
            roots,
            [trs(Presence::Absent), trs(parent(1, 0)), trs(parent(0, 0))],
            "self parent",
        ),
    ];
    for (roots, nodes, expected) in cases {
        let Err(NodeStorageBuildError::Node(error)) = build_nodes(
            NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
            shape,
            &spatial(),
            &mut Control::default(),
        ) else {
            panic!("{expected}")
        };
        assert!(matches!(
            (expected, error),
            (
                "root bounds",
                NodeAuthoringSemanticError::RootOutOfRange { root: 3, .. }
            ) | (
                "missing root",
                NodeAuthoringSemanticError::MissingRoot { node: 1 }
            ) | (
                "root parent",
                NodeAuthoringSemanticError::RootHasParent { root: 0, parent: 1 }
            ) | (
                "parent bounds",
                NodeAuthoringSemanticError::ParentOutOfRange {
                    node: 1,
                    parent: 3,
                    ..
                }
            ) | (
                "self parent",
                NodeAuthoringSemanticError::SelfParent { node: 1 }
            )
        ));
    }

    let good_roots = [NodeLocalId::new(0), NodeLocalId::new(1)];
    let nodes = [
        trs(Presence::Absent),
        trs(Presence::Absent),
        trs(parent(0, 0)),
    ];
    let shape = measure(
        Presence::Present(&good_roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut Control::default(),
    )
    .unwrap();
    let duplicate = [NodeLocalId::new(0), NodeLocalId::new(0)];
    assert!(matches!(
        build_nodes(
            NodeAuthoringBatch::new(Presence::Present(&duplicate), &nodes),
            shape,
            &spatial(),
            &mut Control::default(),
        ),
        Err(NodeStorageBuildError::Node(
            NodeAuthoringSemanticError::DuplicateRoot {
                root: 0,
                duplicate_index: 1,
            }
        ))
    ));
}

#[test]
fn final_owner_and_numeric_shape_outlive_the_original_batch() {
    let (actual, shape) = {
        let name = String::from("owned 子🙂");
        let roots = [NodeLocalId::new(0)];
        let nodes = [NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name(&name)];
        let input = NodeAuthoringBatch::new(Presence::Present(&roots), &nodes);
        let shape = measure_nodes(
            input,
            SceneValidationLimits::default(),
            &mut Control::default(),
        )
        .unwrap();
        let (actual, _) = build_nodes(input, shape, &spatial(), &mut Control::default()).unwrap();
        (actual, shape)
    };
    assert_eq!(
        actual.nodes[1].name.unwrap().get(&actual.names),
        Some("owned 子🙂")
    );
    assert_eq!(actual.roots().unwrap(), [StoredNodeIndex(1)]);
    assert_eq!(shape.authored_node_count(), 1);
    assert_eq!(shape.scratch_bytes(), 0);
}

#[test]
fn measurement_control_failures_and_every_write_boundary_release_real_buffers() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [
        trs(Presence::Absent).with_name("node"),
        matrix(parent(0, 0)),
    ];
    let mut measured = Control::default();
    let shape = measure(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut measured,
    )
    .unwrap();
    for stop in 0..measured.work {
        let mut control = Control {
            stop: Some(stop),
            ..Control::default()
        };
        let allocations = allocation_counter::measure(|| {
            assert!(
                matches!(measure(Presence::Present(&roots), &nodes, SceneValidationLimits::default(), &mut control),
                Err(NodeAuthoringFailure::Control(Interrupted::Action(actual))) if actual == stop)
            );
        });
        assert_eq!(control.live.get(), 0);
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
    }
    for stop_poll in 1..=measured.polls {
        let mut control = Control {
            stop_poll: Some(stop_poll),
            ..Control::default()
        };
        assert!(
            matches!(measure(Presence::Present(&roots), &nodes, SceneValidationLimits::default(), &mut control),
            Err(NodeAuthoringFailure::Control(Interrupted::Poll(actual))) if actual == stop_poll)
        );
        assert_eq!(control.live.get(), 0);
    }
    for stop_resize in 1..=measured.resizes {
        let mut control = Control {
            stop_resize: Some(stop_resize),
            ..Control::default()
        };
        assert!(
            matches!(measure(Presence::Present(&roots), &nodes, SceneValidationLimits::default(), &mut control),
            Err(NodeAuthoringFailure::Control(Interrupted::Resize(actual))) if actual == stop_resize)
        );
        assert_eq!(control.live.get(), 0);
    }
    for (stop_reserve, stop_validate, expected) in [
        (Some(1), None, Interrupted::Reserve(1)),
        (None, Some(1), Interrupted::Validate(1)),
    ] {
        let mut control = Control {
            stop_reserve,
            stop_validate,
            ..Control::default()
        };
        let allocations = allocation_counter::measure(|| {
            let Err(NodeAuthoringFailure::Control(error)) = measure(
                Presence::Present(&roots),
                &nodes,
                SceneValidationLimits::default(),
                &mut control,
            ) else {
                panic!("scratch control failure must be preserved")
            };
            assert_eq!(error, expected);
        });
        assert_eq!(control.live.get(), 0);
        assert_eq!(control.bytes.get(), 0);
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
    }
    let source_spatial = spatial();
    for stop in 0..shape.build_work() {
        let mut control = Control {
            stop: Some(stop),
            ..Control::default()
        };
        let allocations = allocation_counter::measure(|| {
            assert!(
                matches!(build_nodes(NodeAuthoringBatch::new(Presence::Present(&roots), &nodes), shape, &source_spatial, &mut control), Err(NodeStorageBuildError::Storage(TypedStorageBuildError::Control(Interrupted::Action(actual)))) if actual == stop)
            );
        });
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
        assert_eq!(measured.live.get(), 0);
        assert_eq!(measured.bytes.get(), 0);
    }
}

#[test]
fn parent_chains_stars_and_all_root_forests_have_bounded_linear_work() {
    for mode in 0..3 {
        let mut previous = 0;
        for count in [512_usize, 1024] {
            let roots: Vec<_> = if mode == 2 {
                (0..count)
                    .rev()
                    .map(|local| NodeLocalId::new(local as u32))
                    .collect()
            } else {
                vec![NodeLocalId::new((count - 1) as u32)]
            };
            let nodes: Vec<_> = (0..count)
                .map(|local| {
                    if mode == 2 || local == count - 1 {
                        trs(Presence::Absent)
                    } else if mode == 1 {
                        trs(parent((count - 1) as u32, (count - 2 - local) as u32))
                    } else {
                        trs(parent((local + 1) as u32, 0))
                    }
                })
                .collect();
            let mut control = Control::default();
            let shape = measure(
                Presence::Present(&roots),
                &nodes,
                SceneValidationLimits::default(),
                &mut control,
            )
            .unwrap();
            assert!(control.work <= 20 * count as u64);
            if previous != 0 {
                assert!(control.work <= 2 * previous + 2);
            }
            previous = control.work;
            let mut writer = Control::default();
            let (actual, _) = build_nodes(
                NodeAuthoringBatch::new(Presence::Present(&roots), &nodes),
                shape,
                &spatial(),
                &mut writer,
            )
            .unwrap();
            assert_eq!(writer.work, 5 * count as u64 + roots.len() as u64 + 2);
            assert_eq!(writer.work, shape.build_work());
            let expected_roots: Vec<_> = roots
                .iter()
                .map(|root| StoredNodeIndex(root.index() + 1))
                .collect();
            assert_eq!(actual.roots().unwrap(), expected_roots);
            if mode == 2 {
                assert!(actual.nodes[1..].iter().all(|row| row.children.is_empty()));
            } else if mode == 1 {
                assert_eq!(actual.nodes[count].children.len(), count - 1);
                assert_eq!(actual.children[1], StoredNodeIndex((count - 1) as u32));
                assert_eq!(actual.children[count - 1], StoredNodeIndex(1));
            } else {
                for local in 1..count {
                    assert_eq!(
                        actual.nodes[local + 1]
                            .children
                            .get(&actual.children)
                            .unwrap(),
                        [StoredNodeIndex(local as u32)]
                    );
                }
            }
        }
    }
}

#[test]
fn graph_scratch_limits_precede_growth() {
    let roots = [NodeLocalId::new(511)];
    let nodes: Vec<_> = (0..512)
        .map(|local| {
            if local == 511 {
                trs(Presence::Absent)
            } else {
                trs(parent(local + 1, 0))
            }
        })
        .collect();
    let mut measured = Control::default();
    let shape = measure(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut measured,
    )
    .unwrap();
    let peak = measured.peak_bytes;
    assert!(peak > 0);
    assert_eq!(shape.scratch_bytes(), 0);
    measure(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default().with_max_scratch_bytes(peak),
        &mut Control::default(),
    )
    .unwrap();
    let mut denied = Control::default();
    assert!(matches!(
        measure(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default().with_max_scratch_bytes(peak - 1),
            &mut denied
        ),
        Err(NodeAuthoringFailure::Semantic(
            NodeAuthoringSemanticError::LimitExceeded {
                limit: NodeAuthoringLimit::ScratchBytes,
                ..
            }
        ))
    ));
    assert_eq!(denied.reserves, 0);
    assert_eq!(measured.live.get(), 0);
    assert_eq!(measured.bytes.get(), 0);
}
