use std::cell::Cell;
use std::rc::Rc;

use super::build::{NodeStorageBuildError, NodeStorageShape};
use super::construction::NodeConstruction;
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
use crate::{
    Color, LocalAxes, Mat4, Quat, SceneSpace, SceneValidationLimits, SceneValidationWork, Vec3,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
enum Interrupted {
    #[error("action {0}")]
    Action(u64),
    #[error("poll {0}")]
    Poll(u64),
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
    resizes: u64,
    live: Rc<Cell<u64>>,
    bytes: Rc<Cell<u64>>,
    stop: Option<u64>,
    stop_poll: Option<u64>,
    stop_resize: Option<u64>,
    peak_bytes: u64,
}

impl Control {
    fn run<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, Interrupted> {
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

    fn run_unit<T>(
        &mut self,
        _: SceneValidationWork,
        action: impl FnMut() -> T,
    ) -> Result<T, Self::Error> {
        self.run(action)
    }

    fn reserve_scratch(&mut self, size: u64) -> Result<Reservation, Self::Error> {
        self.reserves += 1;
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

    fn run_string_unit<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, Self::Error> {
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

fn compile<'a>(
    roots: Presence<&'a [NodeLocalId]>,
    nodes: &'a [NodeAuthoringNode<'a>],
    limits: SceneValidationLimits,
    control: &mut Control,
) -> Result<NodeConstruction<'a, Reservation>, NodeAuthoringFailure<Interrupted>> {
    NodeConstruction::compile(NodeAuthoringBatch::new(roots, nodes), limits, control)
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
fn ordered_forest_compiles_a_real_breadth_first_map_kept_alive_after_writes() {
    let roots = [NodeLocalId::new(2), NodeLocalId::new(0)];
    let nodes = [
        trs(Presence::Absent),
        matrix(parent(0, 0)),
        matrix(Presence::Absent),
        trs(parent(2, 0)),
        trs(parent(1, 0)),
    ];
    let mut control = Control::default();
    let construction = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut control,
    )
    .unwrap();
    assert_eq!(construction.canonical_order(), [2, 0, 3, 1, 4]);
    assert_eq!(construction.canonical_index_by_local(), [2, 4, 1, 3, 5]);
    assert_eq!(construction.canonical_node_count(), 6);
    assert_eq!(construction.source_root_count(), 2);
    assert_eq!(construction.reference_count(), 5);
    assert_eq!(construction.edge_count(), 5);
    assert_eq!(construction.semantic_cell_count(), 32 + 30 + 10);
    assert_eq!(construction.compilation_work(), control.work);
    assert_eq!(control.bytes.get(), construction.scratch_bytes());
    assert_eq!(control.live.get(), 1);
    let mut writer = Control::default();
    let (actual, bytes, allocations) = construction.build(&spatial(), &mut writer).unwrap();
    assert_eq!(writer.work, construction.build_work());
    assert_eq!(construction.construction_work(), control.work + writer.work);
    assert_eq!(
        actual.roots().unwrap(),
        [StoredNodeIndex(1), StoredNodeIndex(2)]
    );
    assert_eq!(
        actual.nodes[1].children.get(&actual.children).unwrap(),
        [StoredNodeIndex(3)]
    );
    assert_eq!(
        actual.nodes[2].children.get(&actual.children).unwrap(),
        [StoredNodeIndex(4)]
    );
    assert_eq!(
        actual.nodes[4].children.get(&actual.children).unwrap(),
        [StoredNodeIndex(5)]
    );
    assert_eq!(
        NodeStorageShape::for_storage(&actual).unwrap(),
        construction.storage_shape()
    );
    assert_eq!(
        bytes,
        (actual.nodes.capacity() * std::mem::size_of_val(&actual.nodes[0])
            + actual.children.capacity() * std::mem::size_of::<StoredNodeIndex>()) as u64
    );
    assert_eq!(allocations, 2);
    assert_eq!(construction.canonical_index_by_local(), [2, 4, 1, 3, 5]);
    assert_eq!(control.live.get(), 1);
    drop(construction);
    assert_eq!(control.live.get(), 0);
    assert_eq!(control.bytes.get(), 0);
    assert_eq!(actual.nodes.len(), 6);
}

#[test]
fn descriptor_cells_keep_scalar_and_attachment_limits_without_scalar_work() {
    let roots = [NodeLocalId::new(0)];
    let mut work = Vec::new();
    for (node, cells) in [(trs(Presence::Absent), 12), (matrix(Presence::Absent), 18)] {
        let nodes = [node];
        let mut control = Control::default();
        let construction = compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut control,
        )
        .unwrap();
        assert_eq!(construction.semantic_cell_count(), cells);
        assert_eq!(construction.compilation_work(), 13);
        assert_eq!(construction.build_work(), 3);
        work.push(control.work);
    }
    assert_eq!(work, [13, 13]);
    let nodes = [NodeAuthoringNode::new(
        Presence::Absent,
        AuthoredTransform::identity_trs(),
        Presence::Present(CameraLocalId::new(0)),
        Presence::Present(LightLocalId::new(0)),
    )];
    let construction = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(construction.semantic_cell_count(), 10 + 2 + 2);
    assert_eq!(construction.edge_count(), 1 + 2);
    assert_eq!(construction.reference_count(), 1 + 2);
    let exact = SceneValidationLimits::default()
        .with_max_nodes(2)
        .with_max_edges(3)
        .with_max_references(3)
        .with_max_payload_cells(14)
        .with_max_canonical_bytes(construction.canonical_bytes())
        .with_max_work(construction.construction_work());
    drop(
        compile(
            Presence::Present(&roots),
            &nodes,
            exact,
            &mut Control::default(),
        )
        .unwrap(),
    );
    for (limits, expected) in [
        (exact.with_max_nodes(1), NodeAuthoringLimit::Nodes),
        (exact.with_max_edges(2), NodeAuthoringLimit::Edges),
        (exact.with_max_references(2), NodeAuthoringLimit::References),
        (
            exact.with_max_payload_cells(13),
            NodeAuthoringLimit::SemanticCells,
        ),
        (
            exact.with_max_canonical_bytes(construction.canonical_bytes() - 1),
            NodeAuthoringLimit::CanonicalBytes,
        ),
        (
            exact.with_max_work(construction.construction_work() - 1),
            NodeAuthoringLimit::Work,
        ),
    ] {
        assert!(
            matches!(compile(Presence::Present(&roots), &nodes, limits, &mut Control::default()),
            Err(NodeAuthoringFailure::Semantic(NodeAuthoringSemanticError::LimitExceeded { limit, .. })) if limit == expected)
        );
    }
}

#[test]
fn reordered_bad_names_and_attachment_ids_report_original_producer_coordinates() {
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
        let construction = compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default(),
            &mut Control::default(),
        )
        .unwrap();
        assert_eq!(construction.canonical_order(), [2, 1, 0]);
        let result = construction.build(&source_spatial, &mut Control::default());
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
    let construction = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut Control::default(),
    )
    .unwrap();
    let mut control = Control::default();
    let (actual, _, _) = construction.build(&spatial(), &mut control).unwrap();
    assert_eq!(actual.names, "子🙂".as_bytes());
    assert_eq!(actual.nodes[1].name.unwrap().get(&actual.names), Some(""));
    assert_eq!(
        actual.nodes[2].name.unwrap().get(&actual.names),
        Some("子🙂")
    );
    assert_eq!(control.strings, "子🙂".len() as u64);
    assert_eq!(control.work, construction.build_work());
    let stored_matrix = actual.nodes[1].transform.authored().unwrap();
    assert!(stored_matrix.has_same_authored_bits(nodes[1].authored_transform()));
    assert!(stored_matrix.authored_trs().is_none());
    let matrix = stored_matrix.authored_matrix().unwrap();
    assert_eq!(matrix.cols[3][0].to_bits(), (-0.0_f32).to_bits());
    let stored_trs = actual.nodes[2].transform.authored().unwrap();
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
        compile(
            Presence::Absent,
            &[],
            SceneValidationLimits::default(),
            &mut Control::default()
        ),
        Err(NodeAuthoringFailure::Semantic(
            NodeAuthoringSemanticError::RootsAbsent
        ))
    ));
    let construction = compile(
        Presence::Present(&[]),
        &[],
        SceneValidationLimits::default().with_max_depth(1),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(construction.canonical_node_count(), 1);
    assert_eq!(construction.source_root_count(), 0);
    let (actual, _, _) = construction
        .build(&spatial(), &mut Control::default())
        .unwrap();
    assert_eq!(actual.roots().unwrap(), []);
    let roots = [NodeLocalId::new(0)];
    let nodes = [trs(Presence::Absent), trs(parent(0, 0))];
    assert!(matches!(
        compile(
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
fn root_parent_cycle_and_ordinal_failures_remain_at_the_actual_compiler() {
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
        (
            roots.to_vec(),
            vec![trs(Presence::Absent), trs(parent(0, 1))],
            "ordinal",
        ),
        (
            roots.to_vec(),
            vec![trs(Presence::Absent), trs(parent(0, 0)), trs(parent(0, 0))],
            "duplicate ordinal",
        ),
    ];
    for (roots, nodes, expected) in cases {
        let mut control = Control::default();
        let Err(NodeAuthoringFailure::Semantic(error)) = compile(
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
                | (
                    "ordinal",
                    NodeAuthoringSemanticError::ChildOrdinalOutOfRange {
                        node: 1,
                        parent: 0,
                        ordinal: 1,
                        child_count: 1
                    }
                )
                | (
                    "duplicate ordinal",
                    NodeAuthoringSemanticError::DuplicateChildOrdinal {
                        parent: 0,
                        ordinal: 0,
                        first: 1,
                        duplicate: 2
                    }
                )
        );
        assert!(correct, "{expected}");
        assert_eq!(control.live.get(), 0);
        assert_eq!(control.bytes.get(), 0);
    }
}

#[test]
fn compiler_control_failures_and_every_write_boundary_release_real_buffers() {
    let roots = [NodeLocalId::new(0)];
    let nodes = [
        trs(Presence::Absent).with_name("node"),
        matrix(parent(0, 0)),
    ];
    let mut measured = Control::default();
    let construction = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut measured,
    )
    .unwrap();
    for stop in 0..construction.compilation_work() {
        let mut control = Control {
            stop: Some(stop),
            ..Control::default()
        };
        let allocations = allocation_counter::measure(|| {
            assert!(
                matches!(compile(Presence::Present(&roots), &nodes, SceneValidationLimits::default(), &mut control),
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
            matches!(compile(Presence::Present(&roots), &nodes, SceneValidationLimits::default(), &mut control),
            Err(NodeAuthoringFailure::Control(Interrupted::Poll(actual))) if actual == stop_poll)
        );
        assert_eq!(control.live.get(), 0);
    }
    for stop_resize in [1, 2] {
        let mut control = Control {
            stop_resize: Some(stop_resize),
            ..Control::default()
        };
        assert!(
            matches!(compile(Presence::Present(&roots), &nodes, SceneValidationLimits::default(), &mut control),
            Err(NodeAuthoringFailure::Control(Interrupted::Resize(actual))) if actual == stop_resize)
        );
        assert_eq!(control.live.get(), 0);
    }
    let source_spatial = spatial();
    for stop in 0..construction.build_work() {
        let mut control = Control {
            stop: Some(stop),
            ..Control::default()
        };
        let allocations = allocation_counter::measure(|| {
            assert!(
                matches!(construction.build(&source_spatial, &mut control), Err(NodeStorageBuildError::Storage(TypedStorageBuildError::Control(Interrupted::Action(actual)))) if actual == stop)
            );
        });
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
        assert_eq!(construction.canonical_index_by_local(), [1, 2]);
        assert_eq!(measured.live.get(), 1);
    }
}

#[test]
fn reversed_deep_and_wide_forests_have_linear_work_and_periodic_polling() {
    for wide in [false, true] {
        let mut previous = 0;
        for count in [512_usize, 1024] {
            let roots = [NodeLocalId::new((count - 1) as u32)];
            let nodes: Vec<_> = (0..count)
                .map(|local| {
                    if local == count - 1 {
                        trs(Presence::Absent)
                    } else if wide {
                        trs(parent((count - 1) as u32, (count - 2 - local) as u32))
                    } else {
                        trs(parent((local + 1) as u32, 0))
                    }
                })
                .collect();
            let mut control = Control::default();
            let construction = compile(
                Presence::Present(&roots),
                &nodes,
                SceneValidationLimits::default(),
                &mut control,
            )
            .unwrap();
            assert_eq!(construction.canonical_order()[0], count - 1);
            assert_eq!(construction.canonical_index_by_local()[0], count as u32);
            assert!(control.polls > 2);
            assert!(construction.compilation_work() <= 20 * count as u64);
            if previous != 0 {
                assert!(construction.compilation_work() <= 2 * previous + 2);
            }
            previous = construction.compilation_work();
        }
    }
}

#[test]
fn graph_scratch_limits_precede_growth_and_periodic_cancellation_releases_the_owner() {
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
    let construction = compile(
        Presence::Present(&roots),
        &nodes,
        SceneValidationLimits::default(),
        &mut measured,
    )
    .unwrap();
    let peak = measured.peak_bytes;
    assert!(peak >= construction.scratch_bytes());
    drop(
        compile(
            Presence::Present(&roots),
            &nodes,
            SceneValidationLimits::default().with_max_scratch_bytes(peak),
            &mut Control::default(),
        )
        .unwrap(),
    );
    let mut denied = Control::default();
    assert!(matches!(
        compile(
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
    let mut control = Control {
        stop_poll: Some(2),
        ..Control::default()
    };
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            compile(
                Presence::Present(&roots),
                &nodes,
                SceneValidationLimits::default(),
                &mut control
            ),
            Err(NodeAuthoringFailure::Control(Interrupted::Poll(2)))
        ));
    });
    assert_eq!(control.work, crate::SCENE_VALIDATION_POLL_INTERVAL);
    assert_eq!(control.live.get(), 0);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
}
