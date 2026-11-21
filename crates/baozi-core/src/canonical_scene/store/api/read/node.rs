use std::fmt;
use std::iter::FusedIterator;

use super::super::super::typed_storage::{StoredNode, StoredNodeIndex, TableRange};
use super::{ValidatedScene, checked_index};
use crate::entity::AuthoredTransform;
use crate::identity::{NodeId, SceneEntityKind, SceneLookupError};

/// One source node borrowed from an immutable Scene. The synthetic root is hidden.
#[derive(Clone, Copy)]
pub struct NodeRef<'s> {
    scene: &'s ValidatedScene,
    index: usize,
}

impl<'s> NodeRef<'s> {
    pub fn metadata_owner(self) -> super::EntityMetadataOwner {
        super::EntityMetadataOwner::new(
            self.scene,
            crate::canonical_scene::store::production::CanonicalProfileOwner::Node(
                self.index as u32 + 1,
            ),
        )
    }
    pub(super) const fn at(scene: &'s ValidatedScene, index: usize) -> Self {
        Self { scene, index }
    }

    fn row(self) -> &'s StoredNode {
        &self.scene.as_node_scene().read_nodes().nodes[self.index + 1]
    }

    pub fn id(self) -> NodeId {
        NodeId::new(self.scene.generation(), self.index as u32)
    }

    pub fn name(self) -> Option<&'s str> {
        self.row().name.map(|name| {
            name.get(&self.scene.as_node_scene().read_nodes().names)
                .expect("validated node name")
        })
    }

    /// Preserves the authored matrix or TRS representation.
    pub fn authored_transform(self) -> AuthoredTransform {
        self.scene.base_pose_transform(self.index)
    }

    /// Returns the authored parent. A Scene root has no parent.
    pub fn parent(self) -> Option<NodeRef<'s>> {
        self.row()
            .parent
            .authored_index()
            .map(|index| NodeRef::at(self.scene, index as usize))
    }

    pub fn children(self) -> NodeChildren<'s> {
        NodeChildren::new(self.scene, self.row().children)
    }

    pub fn camera(self) -> Option<super::CameraRef<'s>> {
        self.row()
            .camera
            .map(|index| super::CameraRef::at(self.scene, index as usize))
    }

    pub fn light(self) -> Option<super::LightRef<'s>> {
        self.row()
            .light
            .map(|index| super::LightRef::at(self.scene, index as usize))
    }
}

impl fmt::Debug for NodeRef<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NodeRef")
            .field("id", &self.id())
            .finish_non_exhaustive()
    }
}

/// An independent iterator over an ordered root or child range.
pub struct NodeChildren<'s> {
    scene: &'s ValidatedScene,
    cursor: std::slice::Iter<'s, StoredNodeIndex>,
}

impl<'s> NodeChildren<'s> {
    fn new(scene: &'s ValidatedScene, range: TableRange<StoredNodeIndex>) -> Self {
        Self {
            scene,
            cursor: range
                .get(&scene.as_node_scene().read_nodes().children)
                .expect("validated node child range")
                .iter(),
        }
    }
}

impl<'s> Iterator for NodeChildren<'s> {
    type Item = NodeRef<'s>;

    fn next(&mut self) -> Option<Self::Item> {
        self.cursor
            .next()
            .map(|child| NodeRef::at(self.scene, child.0 as usize - 1))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.cursor.size_hint()
    }
}

impl ExactSizeIterator for NodeChildren<'_> {}
impl FusedIterator for NodeChildren<'_> {}

impl ValidatedScene {
    /// Borrows the validated forest's source indices without resolving unrelated Scene domains.
    pub(crate) fn base_pose_children(
        &self,
        parent: Option<usize>,
    ) -> impl ExactSizeIterator<Item = NodeId> + '_ {
        let nodes = self.as_node_scene().read_nodes();
        let generation = self.generation();
        nodes.nodes[parent.map_or(0, |index| index + 1)]
            .children
            .get(&nodes.children)
            .expect("validated node child range")
            .iter()
            .map(move |child| NodeId::new(generation, child.0 - 1))
    }

    pub(crate) fn base_pose_transform(&self, node: usize) -> AuthoredTransform {
        self.as_node_scene().read_nodes().nodes[node + 1]
            .transform
            .authored()
            .expect("validated source node retains an authored transform")
    }

    /// Returns the source node count, excluding the internal synthetic root.
    pub fn node_count(&self) -> usize {
        self.as_node_scene().read_nodes().authored_node_count()
    }

    pub fn root_count(&self) -> usize {
        self.as_node_scene().read_nodes().source_root_count()
    }

    pub fn nodes(
        &self,
    ) -> impl ExactSizeIterator<Item = NodeRef<'_>> + DoubleEndedIterator + Clone {
        (0..self.node_count()).map(|index| NodeRef::at(self, index))
    }

    pub fn roots(&self) -> NodeChildren<'_> {
        NodeChildren::new(self, self.as_node_scene().read_nodes().nodes[0].children)
    }

    pub fn node(&self, id: NodeId) -> Result<NodeRef<'_>, SceneLookupError> {
        let index = checked_index(
            self,
            SceneEntityKind::Node,
            id.generation(),
            id.index(),
            self.node_count(),
        )?;
        Ok(NodeRef::at(self, index))
    }
}
