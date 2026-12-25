use std::{collections::HashMap, fmt::Write};

use super::{Scene, arena_id};
use crate::{
    Image, MeshId, MeshInstance, MeshInstanceId, NodeId, Sampler, Texture, TextureBinding,
};

/// Scene resources referenced by a texture binding.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ResolvedTexture<'scene> {
    /// Texture selected by the binding.
    pub texture: &'scene Texture,
    /// Image selected by the texture.
    pub image: &'scene Image,
    /// Explicit sampling state, or `None` when the texture does not specify one.
    pub sampler: Option<&'scene Sampler>,
}

impl Scene {
    /// Returns reachable scene nodes in deterministic DFS pre-order starting from
    /// [`Scene::roots`] in authored sibling order.
    ///
    /// For every reachable node in a valid hierarchy, each parent appears strictly before all of
    /// its descendants (`parent < child` in the returned slice) and subtrees are contiguous.
    /// Invalid links, cycles, or nodes unreachable from `roots` are skipped.
    pub fn nodes_preorder(&self) -> Vec<NodeId> {
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut visited = vec![false; self.nodes.len()];
        let mut stack: Vec<(NodeId, Option<NodeId>)> = Vec::with_capacity(self.nodes.len());
        for &root in self.roots.iter().rev() {
            stack.push((root, None));
        }
        while let Some((id, expected_parent)) = stack.pop() {
            let Some(node) = self.node(id) else {
                continue;
            };
            if node.parent != expected_parent || visited[id.index()] {
                continue;
            }
            visited[id.index()] = true;
            order.push(id);
            for &child in node.children.iter().rev() {
                stack.push((child, Some(id)));
            }
        }
        order
    }

    /// Returns canonical node paths in [`NodeId`] order.
    ///
    /// Roots and children are numbered in authored sibling order, not arena order.
    /// A unique nonempty name contributes its escaped name. Within each sibling group,
    /// repeated names gain `#1`, `#2`, and so on. Missing or empty names contribute
    /// `#node-0`, `#node-1`, and so on, counting only anonymous siblings. `/`, `#`, and `%`
    /// in names are escaped as `%2F`, `%23`, and `%25`.
    ///
    /// Paths are stable across reimports with the same named hierarchy and sibling
    /// order. They are string keys, not filesystem paths. For an invalid hierarchy,
    /// links must agree with the node's `parent` to participate. Out-of-range and
    /// repeated links are ignored, and each unreachable node gets `/#unreachable-ID`
    /// using its arena index. These fallback keys are not stable across reindexing.
    pub fn canonical_node_paths(&self) -> Vec<String> {
        let mut paths = vec![String::new(); self.nodes.len()];
        let mut pending = Vec::new();
        self.assign_sibling_paths(&self.roots, None, &mut paths, &mut pending);
        while let Some(parent) = pending.pop() {
            self.assign_sibling_paths(
                &self[parent].children,
                Some(parent),
                &mut paths,
                &mut pending,
            );
        }
        for (index, path) in paths.iter_mut().enumerate() {
            if path.is_empty() {
                *path = format!("/#unreachable-{index}");
            }
        }
        paths
    }

    fn assign_sibling_paths(
        &self,
        siblings: &[NodeId],
        parent: Option<NodeId>,
        paths: &mut [String],
        pending: &mut Vec<NodeId>,
    ) {
        let start = pending.len();
        let mut named = HashMap::new();
        let mut anonymous = 0usize;
        let mut segment = String::new();
        for &id in siblings {
            let Some(node) = self.node(id) else { continue };
            if node.parent != parent || !paths[id.index()].is_empty() {
                continue;
            }
            segment.clear();
            if let Some(name) = node.name.as_deref().filter(|name| !name.is_empty()) {
                push_escaped_name(&mut segment, name);
                if siblings.len() > 1 {
                    let (first, count) = named.entry(name).or_insert((id, 0usize));
                    *count += 1;
                    if *count == 2 {
                        paths[first.index()].push_str("#1");
                    }
                    if *count > 1 {
                        write!(segment, "#{count}").expect("writing to String cannot fail");
                    }
                }
            } else {
                write!(segment, "#node-{anonymous}").expect("writing to String cannot fail");
                anonymous += 1;
            }
            let prefix = parent.map_or("", |parent| paths[parent.index()].as_str());
            paths[id.index()] = [prefix, "/", &segment].concat();
            pending.push(id);
        }
        pending[start..].reverse();
    }

    /// Borrows the texture, image, and optional sampler referenced by `binding`.
    ///
    /// Returns `None` if any referenced ID is out of range. A texture without an explicit
    /// sampler still resolves successfully. This does not validate the resource payloads.
    pub fn resolve_texture_binding(&self, binding: &TextureBinding) -> Option<ResolvedTexture<'_>> {
        let texture = self.texture(binding.texture)?;
        let image = self.image(texture.image)?;
        let sampler = match texture.sampler {
            Some(id) => Some(self.sampler(id)?),
            None => None,
        };
        Some(ResolvedTexture {
            texture,
            image,
            sampler,
        })
    }

    /// Iterates over the instances of `mesh` in mesh instance arena order.
    ///
    /// The iterator borrows the original instances without expanding their placement
    /// transforms. An out-of-range mesh ID yields no instances.
    pub fn mesh_instances_for_mesh(
        &self,
        mesh: MeshId,
    ) -> impl Iterator<Item = (MeshInstanceId, &MeshInstance)> {
        let instances = self
            .mesh(mesh)
            .map_or(&[][..], |_| self.mesh_instances.as_slice());
        instances
            .iter()
            .enumerate()
            .filter(move |(_, instance)| instance.mesh == mesh)
            .map(|(index, instance)| (arena_id(index), instance))
    }
}

fn push_escaped_name(segment: &mut String, name: &str) {
    for character in name.chars() {
        match character {
            '/' => segment.push_str("%2F"),
            '#' => segment.push_str("%23"),
            '%' => segment.push_str("%25"),
            _ => segment.push(character),
        }
    }
}
