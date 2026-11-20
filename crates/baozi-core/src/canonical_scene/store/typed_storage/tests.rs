use std::convert::Infallible;

use super::build::TypedStorageBuildControl;
use super::node::build::{NodeStorageShape, measure_nodes};
use super::spatial::construction::SpatialConstruction;
use super::*;
use crate::canonical_scene::store::production::{
    CanonicalAuthoringControl, NodeAuthoringBatch, NodeAuthoringNode, NodeLocalId, Presence,
    SpatialAuthoringBatch,
};
use crate::{Mat4, SceneSpace, SceneValidationLimits};

#[test]
fn ordered_typed_children_and_authored_transform_variants_remain_explicit() {
    struct ConstructionControl;

    impl CanonicalAuthoringControl for ConstructionControl {
        type Error = Infallible;

        fn poll(&mut self) -> Result<(), Self::Error> {
            Ok(())
        }

        fn run_unit<T>(&mut self, mut action: impl FnMut() -> T) -> Result<T, Self::Error> {
            Ok(action())
        }
    }

    impl TypedStorageBuildControl for ConstructionControl {
        type Error = Infallible;

        fn run_unit<T>(&mut self, action: impl FnOnce() -> T) -> Result<T, Self::Error> {
            Ok(action())
        }

        fn run_string_units<T>(
            &mut self,
            _bytes: u16,
            action: impl FnOnce() -> T,
        ) -> Result<T, Self::Error> {
            Ok(action())
        }
    }

    let limits = SceneValidationLimits::default();
    let mut control = ConstructionControl;
    let roots = [NodeLocalId::new(1), NodeLocalId::new(0)];
    let source_nodes = [
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        ),
        NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::try_matrix(Mat4::IDENTITY).unwrap(),
            Presence::Absent,
            Presence::Absent,
        )
        .with_name(""),
    ];
    let construction = measure_nodes(
        NodeAuthoringBatch::new(Presence::Present(&roots), &source_nodes),
        limits,
        &mut control,
    )
    .unwrap();
    let spatial = SpatialConstruction::measure(
        SpatialAuthoringBatch::new(&SceneSpace::UNKNOWN, &[], &[]),
        limits,
        &mut control,
    )
    .unwrap()
    .build(&mut control)
    .unwrap()
    .0;
    let (storage, bytes) = construction.build(&spatial, &mut control).unwrap();
    let shape = NodeStorageShape::for_storage(&storage).unwrap();
    assert_eq!(shape, construction.storage_shape());
    assert_eq!(
        shape
            .capacities()
            .map(|capacity| capacity.desired_capacity()),
        [3, 2, 0]
    );
    assert_eq!(
        bytes,
        (storage.nodes.capacity() * std::mem::size_of::<StoredNode>()
            + storage.children.capacity() * std::mem::size_of::<StoredNodeIndex>()) as u64
    );

    assert_eq!(
        storage.roots(),
        Some(&[StoredNodeIndex(2), StoredNodeIndex(1)][..])
    );
    assert!(matches!(
        storage.nodes[0].transform,
        StoredTransform::Synthetic
    ));
    let matrix = storage
        .source_node(1)
        .unwrap()
        .transform
        .authored()
        .unwrap();
    assert_eq!(matrix.authored_matrix(), Some(Mat4::IDENTITY));
    assert!(matrix.authored_trs().is_none());
    let trs = storage
        .source_node(0)
        .unwrap()
        .transform
        .authored()
        .unwrap();
    assert!(trs.authored_matrix().is_none());
    assert!(trs.has_same_authored_bits(AuthoredTransform::identity_trs()));
    assert_eq!(
        storage
            .source_node(1)
            .unwrap()
            .name
            .unwrap()
            .get(&storage.names),
        Some("")
    );
    assert!(storage.source_node(0).unwrap().name.is_none());
    for node in &storage.nodes[1..] {
        assert_eq!(node.children.get(&storage.children), Some(&[][..]));
    }
    assert!(storage.source_node(2).is_none());
    assert!(storage.source_node(usize::MAX).is_none());
}
