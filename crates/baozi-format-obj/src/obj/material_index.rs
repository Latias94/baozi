use super::MaterialNameId;
use crate::{mtl, parser};
use baozi_import::{ImportWorkClass, MeteredString, MeteredVec, ParseContext, ParseResult};
use std::cmp::Ordering;

const LEFT: usize = 0;
const RIGHT: usize = 1;

/// An AVL index over the append-only names, with node slots keyed by material ID.
pub(super) struct MaterialNameIndex<'session> {
    nodes: MeteredVec<'session, Node>,
    root: Option<MaterialNameId>,
}

struct Node {
    children: [Option<MaterialNameId>; 2],
    height: u8,
}

impl<'session> MaterialNameIndex<'session> {
    pub(super) fn new(context: &ParseContext<'session, '_>) -> Self {
        Self {
            nodes: context.vec("obj-material-name-index"),
            root: None,
        }
    }

    pub(super) fn get_or_insert(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        names: &mut MeteredVec<'session, MeteredString<'session>>,
        text: &str,
    ) -> ParseResult<MaterialNameId> {
        let next_id = MaterialNameId(names.len());
        let (root, id) = self.get_or_insert_at(context, names, self.root, next_id, text)?;
        self.root = Some(root);
        Ok(id)
    }

    // Returns the subtree root and the resolved name ID. Only a new ID changes the tree.
    fn get_or_insert_at(
        &mut self,
        context: &mut ParseContext<'session, '_>,
        names: &mut MeteredVec<'session, MeteredString<'session>>,
        root: Option<MaterialNameId>,
        next_id: MaterialNameId,
        text: &str,
    ) -> ParseResult<(MaterialNameId, MaterialNameId)> {
        // One step covers the node visit and its bounded link and height updates on insertion.
        context.charge(ImportWorkClass::WorkUnits, 1)?;
        let Some(root) = root else {
            let name = parser::owned_string(context, text, "obj-material-name")?;
            context.reserve(names, 1)?;
            context.reserve(&mut self.nodes, 1)?;
            names.try_push_reserved(name)?;
            self.nodes.try_push_reserved(Node {
                children: [None; 2],
                height: 1,
            })?;
            return Ok((next_id, next_id));
        };

        let name = names.as_slice()[root.index()].as_str();
        let side = match mtl::compare_str(context, text, name)? {
            Ordering::Less => LEFT,
            Ordering::Greater => RIGHT,
            Ordering::Equal => return Ok((root, root)),
        };
        let child = self.nodes.as_slice()[root.index()].children[side];
        let (child, id) = self.get_or_insert_at(context, names, child, next_id, text)?;
        if id != next_id {
            return Ok((root, id));
        }
        self.nodes.as_mut_slice()[root.index()].children[side] = Some(child);
        Ok((self.rebalance(root, side), id))
    }

    fn rebalance(&mut self, root: MaterialNameId, side: usize) -> MaterialNameId {
        let other = 1 - side;
        let children = self.nodes.as_slice()[root.index()].children;
        let child_height = self.height(children[side]);
        let other_height = self.height(children[other]);
        if child_height <= other_height + 1 {
            self.nodes.as_mut_slice()[root.index()].height = 1 + child_height.max(other_height);
            return root;
        }

        let child = children[side].expect("the heavy subtree has a root");
        let grandchildren = self.nodes.as_slice()[child.index()].children;
        if self.height(grandchildren[side]) < self.height(grandchildren[other]) {
            let child = self.promote_child(child, other);
            self.nodes.as_mut_slice()[root.index()].children[side] = Some(child);
        }
        self.promote_child(root, side)
    }

    fn promote_child(&mut self, root: MaterialNameId, side: usize) -> MaterialNameId {
        let other = 1 - side;
        let nodes = self.nodes.as_mut_slice();
        let child = nodes[root.index()].children[side].expect("a rotation requires a child");
        let middle = nodes[child.index()].children[other];
        nodes[root.index()].children[side] = middle;
        nodes[child.index()].children[other] = Some(root);
        self.update_height(root);
        self.update_height(child);
        child
    }

    fn height(&self, node: Option<MaterialNameId>) -> u8 {
        node.map_or(0, |id| self.nodes.as_slice()[id.index()].height)
    }

    fn update_height(&mut self, node: MaterialNameId) {
        let [left, right] = self.nodes.as_slice()[node.index()].children;
        let height = 1 + self.height(left).max(self.height(right));
        self.nodes.as_mut_slice()[node.index()].height = height;
    }
}
