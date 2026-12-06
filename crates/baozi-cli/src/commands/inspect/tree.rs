use std::fmt::Display;
use std::io::{self, Write};

use baozi::scene::{CameraId, LightId, MeshId, MeshInstanceId, NodeId, SkinId};
use baozi::{CancellationToken, Scene};
use serde::Serialize;

use super::check_cancelled;
use crate::commands::surface_triangles;

const MAX_TREE_LEVELS: usize = 60;

pub(in crate::commands) struct SceneTree<'scene> {
    pub(in crate::commands) roots: Vec<TreeNode<'scene>>,
    pub(in crate::commands) truncated: bool,
}

#[derive(Serialize)]
pub(in crate::commands) struct TreeNode<'scene> {
    id: NodeId,
    name: Option<&'scene str>,
    visible: bool,
    effective_visible: bool,
    mesh_instances: Vec<TreeMesh<'scene>>,
    cameras: &'scene [CameraId],
    lights: &'scene [LightId],
    children: Vec<TreeNode<'scene>>,
}

#[derive(Serialize)]
struct TreeMesh<'scene> {
    id: MeshInstanceId,
    mesh: MeshId,
    name: Option<&'scene str>,
    primitives: usize,
    triangles: usize,
    skin: Option<SkinId>,
    instance_count: Option<usize>,
}

impl<'scene> SceneTree<'scene> {
    pub(in crate::commands) fn collect(
        scene: &'scene Scene,
        cancellation: &CancellationToken,
    ) -> io::Result<Self> {
        let mut builder = TreeBuilder {
            scene,
            visited: vec![false; scene.nodes.len()],
            triangle_counts: vec![None; scene.meshes.len()],
            truncated: false,
        };
        let roots = builder.nodes(&scene.roots, true, 0, cancellation)?;
        Ok(Self {
            roots,
            truncated: builder.truncated,
        })
    }

    pub(super) fn write_text(&self, scene: &Scene, out: &mut impl Write) -> io::Result<()> {
        if self.roots.is_empty() {
            writeln!(out, "  (none)")?;
        }
        write_nodes(&self.roots, scene, "", out)?;
        if self.truncated {
            writeln!(out, "  [tree truncated]")?;
        }
        Ok(())
    }
}

struct TreeBuilder<'scene> {
    scene: &'scene Scene,
    visited: Vec<bool>,
    triangle_counts: Vec<Option<usize>>,
    truncated: bool,
}

impl<'scene> TreeBuilder<'scene> {
    fn nodes(
        &mut self,
        ids: &[NodeId],
        parent_visible: bool,
        depth: usize,
        cancellation: &CancellationToken,
    ) -> io::Result<Vec<TreeNode<'scene>>> {
        if depth == MAX_TREE_LEVELS {
            self.truncated |= !ids.is_empty();
            return Ok(Vec::new());
        }
        let mut nodes = Vec::new();
        let scene = self.scene;
        for &id in ids {
            check_cancelled(cancellation)?;
            let Some(node) = scene.node(id) else {
                self.truncated = true;
                continue;
            };
            if std::mem::replace(&mut self.visited[id.index()], true) {
                self.truncated = true;
                continue;
            }
            let effective_visible = parent_visible && node.visible;
            nodes.push(TreeNode {
                id,
                name: node.name.as_deref(),
                visible: node.visible,
                effective_visible,
                mesh_instances: node
                    .mesh_instances
                    .iter()
                    .filter_map(|&id| self.mesh(id))
                    .collect(),
                cameras: &node.cameras,
                lights: &node.lights,
                children: self.nodes(&node.children, effective_visible, depth + 1, cancellation)?,
            });
        }
        Ok(nodes)
    }

    fn mesh(&mut self, id: MeshInstanceId) -> Option<TreeMesh<'scene>> {
        let instance = self.scene.mesh_instance(id)?;
        let mesh = self.scene.mesh(instance.mesh)?;
        let triangles = *self.triangle_counts[instance.mesh.index()]
            .get_or_insert_with(|| mesh.primitives.iter().map(surface_triangles).sum());
        Some(TreeMesh {
            id,
            mesh: instance.mesh,
            name: mesh.name.as_deref(),
            primitives: mesh.primitives.len(),
            triangles,
            skin: instance.skin,
            instance_count: instance.instance_transforms.as_ref().map(Vec::len),
        })
    }
}

fn write_nodes(
    nodes: &[TreeNode<'_>],
    scene: &Scene,
    prefix: &str,
    out: &mut impl Write,
) -> io::Result<()> {
    for (index, node) in nodes.iter().enumerate() {
        let last = index + 1 == nodes.len();
        let branch = if last { "└── " } else { "├── " };
        let hidden = if node.effective_visible {
            ""
        } else {
            " [hidden]"
        };
        let name = node
            .name
            .filter(|name| !name.is_empty())
            .unwrap_or("(unnamed)");
        write!(out, "{prefix}{branch}#{} {name}{hidden}", node.id)?;
        for instance in &node.mesh_instances {
            write_attachment(out, "mesh", instance.mesh, instance.name)?;
            write!(
                out,
                " (primitives: {}, triangles: {}",
                instance.primitives, instance.triangles
            )?;
            if let Some(skin) = instance.skin {
                write!(out, ", skin #{skin}")?;
            }
            if let Some(count) = instance.instance_count {
                write!(out, ", instances: {count}")?;
            }
            write!(out, ")")?;
        }
        for &id in node.cameras {
            write_attachment(
                out,
                "camera",
                id,
                scene.camera(id).and_then(|camera| camera.name.as_deref()),
            )?;
        }
        for &id in node.lights {
            write_attachment(
                out,
                "light",
                id,
                scene.light(id).and_then(|light| light.name.as_deref()),
            )?;
        }
        writeln!(out)?;
        if !node.children.is_empty() {
            let continuation = if last { "    " } else { "│   " };
            write_nodes(
                &node.children,
                scene,
                &format!("{prefix}{continuation}"),
                out,
            )?;
        }
    }
    Ok(())
}

fn write_attachment(
    out: &mut impl Write,
    kind: &str,
    id: impl Display,
    name: Option<&str>,
) -> io::Result<()> {
    write!(out, " | {kind} #{id}")?;
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        write!(out, " {name}")?;
    }
    Ok(())
}
