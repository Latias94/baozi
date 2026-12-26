use baozi_core::{
    CancellationToken, GeometryRoleFilter, GeometryRoleFlags, MeshId, MeshInstance, MeshInstanceId,
    MetadataValue, Node, NodeId, Scene,
};

use crate::{EvalError, ScenePose, check_cancelled, checkpoint};

mod labels;
use labels::Path;
pub(crate) use labels::{Label, LabelBudget, Labels};

#[derive(Clone, Copy)]
pub(crate) struct MeshPlacements<'a> {
    pub(crate) mesh: MeshId,
    pub(crate) instance: Option<(MeshInstanceId, &'a MeshInstance)>,
}

fn mesh_sources(scene: &Scene) -> impl Iterator<Item = MeshPlacements<'_>> {
    let unplaced = if scene.mesh_instances.is_empty() {
        scene.meshes.len()
    } else {
        0
    };
    scene
        .mesh_instances_iter()
        .map(|(id, instance)| MeshPlacements {
            mesh: instance.mesh,
            instance: Some((id, instance)),
        })
        .chain(
            scene
                .meshes_iter()
                .take(unplaced)
                .map(|(id, _)| MeshPlacements {
                    mesh: id,
                    instance: None,
                }),
        )
}

pub(crate) fn contact_owner(scene: &Scene, node: NodeId) -> NodeId {
    let Some(record) = scene.node(node) else {
        return node;
    };
    if let Some(owner) = robotics_attachment_parent(record) {
        return owner;
    }
    // A referenced mesh can have a hidden placement group under its geometry attachment.
    if record.children.is_empty()
        && can_be_attachment(record)
        && let Some(owner) = record
            .parent
            .and_then(|parent| scene.node(parent))
            .and_then(robotics_attachment_parent)
    {
        return owner;
    }
    node
}

fn can_be_attachment(node: &Node) -> bool {
    !node.is_site && node.joint.is_none() && node.rigid_body.is_none()
}

fn robotics_attachment_parent(node: &Node) -> Option<NodeId> {
    // Unlike export's leaf-geometry helper, an audit can also resolve an attachment
    // with a nested mesh placement group to the same link.
    if can_be_attachment(node)
        && (matches!(
            node.metadata.get("urdf.geometry.kind"),
            Some(MetadataValue::String(kind)) if matches!(kind.as_str(), "visual" | "collision")
        ) || matches!(
            node.metadata.get("mjcf.geom.group"),
            Some(MetadataValue::Int(_))
        ))
    {
        node.parent
    } else {
        None
    }
}

#[derive(Clone, Copy)]
enum RoleSelection<'a> {
    Filter(GeometryRoleFilter),
    Contact(&'a [bool]),
}

#[derive(Clone, Copy)]
pub(crate) struct MeshSources<'a> {
    pub(crate) scene: &'a Scene,
    pose: Option<&'a ScenePose>,
    cancellation: Option<&'a CancellationToken>,
    roles: RoleSelection<'a>,
    contact_visibility: bool,
}

impl<'a> MeshSources<'a> {
    pub(crate) fn filtered(
        scene: &'a Scene,
        pose: Option<&'a ScenePose>,
        filter: GeometryRoleFilter,
        cancellation: Option<&'a CancellationToken>,
    ) -> Self {
        Self {
            scene,
            pose,
            cancellation,
            roles: RoleSelection::Filter(filter),
            contact_visibility: false,
        }
    }

    pub(crate) fn contact_filtered(
        scene: &'a Scene,
        pose: Option<&'a ScenePose>,
        filter: GeometryRoleFilter,
        cancellation: Option<&'a CancellationToken>,
    ) -> Self {
        Self {
            contact_visibility: matches!(
                filter,
                GeometryRoleFilter::CollisionOnly | GeometryRoleFilter::All
            ),
            ..Self::filtered(scene, pose, filter, cancellation)
        }
    }

    pub(crate) fn contact(
        scene: &'a Scene,
        pose: Option<&'a ScenePose>,
        collision_nodes: &'a [bool],
        cancellation: Option<&'a CancellationToken>,
    ) -> Self {
        Self {
            scene,
            pose,
            cancellation,
            roles: RoleSelection::Contact(collision_nodes),
            contact_visibility: true,
        }
    }

    pub(crate) fn selected(self) -> impl Iterator<Item = Result<MeshPlacements<'a>, EvalError>> {
        mesh_sources(self.scene)
            .enumerate()
            .filter_map(move |(index, source)| {
                if let Err(error) = checkpoint(self.cancellation, index) {
                    return Some(Err(error));
                }
                let filter = match self.roles {
                    RoleSelection::Filter(filter) => filter,
                    RoleSelection::Contact(nodes) => {
                        if source.instance.is_some_and(|(_, instance)| {
                            let owner = contact_owner(self.scene, instance.node);
                            // Imported robotics attachments carry the source collision roles.
                            owner != instance.node || nodes.get(owner.index()) == Some(&true)
                        }) {
                            GeometryRoleFilter::CollisionOnly
                        } else {
                            GeometryRoleFilter::StructuralVisual
                        }
                    }
                };
                source.role().matches(filter).then_some(Ok(source))
            })
    }

    pub(crate) fn with_visibility_cached(
        self,
        include_empty: bool,
        cached: bool,
    ) -> impl Iterator<Item = Result<(MeshPlacements<'a>, bool), EvalError>> {
        let mut cache = VisibilityCache::new(cached);
        self.selected().filter_map(move |source| {
            let source = match source {
                Ok(source) if !include_empty && source.count() == 0 => return None,
                Ok(source) => source,
                Err(error) => return Some(Err(error)),
            };
            Some(cache.visible(self, source).map(|visible| (source, visible)))
        })
    }

    pub(crate) fn with_visibility(
        self,
        include_empty: bool,
    ) -> impl Iterator<Item = Result<(MeshPlacements<'a>, bool), EvalError>> {
        self.with_visibility_cached(include_empty, true)
    }

    pub(crate) fn visible_cached(
        self,
        cached: bool,
    ) -> impl Iterator<Item = Result<MeshPlacements<'a>, EvalError>> {
        self.with_visibility_cached(false, cached)
            .filter_map(|item| match item {
                Ok((source, true)) => Some(Ok(source)),
                Ok((_, false)) => None,
                Err(error) => Some(Err(error)),
            })
    }

    pub(crate) fn visible(self) -> impl Iterator<Item = Result<MeshPlacements<'a>, EvalError>> {
        self.visible_cached(true)
    }
}

#[derive(Default, Clone, Copy)]
struct NodeVisibility {
    effective: Option<bool>,
    collision_leaf: Option<bool>,
}

// Each iterator belongs to exactly one scene and pose. A proxy's own hidden
// state is independent of the effective visibility of its physical owner.
struct VisibilityCache {
    cached: bool,
    nodes: Vec<NodeVisibility>,
    path: Vec<NodeId>,
}

/// Conservative upper bound for the temporary node-visibility cache and ancestor stack.
pub(crate) fn visibility_cache_bytes(scene: &Scene) -> Option<usize> {
    scene
        .nodes
        .len()
        .checked_mul(size_of::<NodeVisibility>() + size_of::<NodeId>())
}

impl VisibilityCache {
    fn new(cached: bool) -> Self {
        Self {
            cached,
            nodes: Vec::new(),
            path: Vec::new(),
        }
    }

    fn visible(
        &mut self,
        sources: MeshSources<'_>,
        source: MeshPlacements<'_>,
    ) -> Result<bool, EvalError> {
        let Some((_, instance)) = source.instance else {
            return Ok(true);
        };
        let scene = sources.scene;
        check_cancelled(sources.cancellation)?;
        if self.cached && self.nodes.is_empty() {
            self.nodes.try_reserve_exact(scene.nodes.len())?;
            self.nodes
                .resize(scene.nodes.len(), NodeVisibility::default());
        }
        let root = if sources.contact_visibility && source.role().is_collision() {
            source
                .collision_visibility_root(
                    scene,
                    sources.pose,
                    sources.cancellation,
                    &mut self.nodes,
                )?
                .unwrap_or(instance.node)
        } else {
            instance.node
        };
        if !self.cached {
            for ancestor in MeshPlacements::ancestors(Some(root), scene, sources.cancellation) {
                let (id, node) = ancestor?;
                if !sources
                    .pose
                    .map_or(node.visible, |pose| pose.local_visibility()[id.index()])
                {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        self.path.clear();
        let mut visible = true;
        for ancestor in MeshPlacements::ancestors(Some(root), scene, sources.cancellation) {
            let (id, node) = ancestor?;
            if let Some(cached) = self.nodes[id.index()].effective {
                visible = cached;
                break;
            }
            self.path.try_reserve(1)?;
            self.path.push(id);
            if !sources
                .pose
                .map_or(node.visible, |pose| pose.local_visibility()[id.index()])
            {
                visible = false;
                break;
            }
        }
        for (index, id) in self.path.iter().enumerate() {
            checkpoint(sources.cancellation, index)?;
            self.nodes[id.index()].effective = Some(visible);
        }
        Ok(visible)
    }
}

/// A visible mesh source as `(mesh, instance, placement_count)`.
pub type VisibleMeshSource = (MeshId, Option<MeshInstanceId>, usize);

/// Iterates over visible mesh sources with a visual role in source order.
/// When the scene has no mesh instances, each authored mesh contributes one unplaced occurrence.
/// Pass a pose sampled from the same scene, or `None` to use authored visibility.
pub fn visible_mesh_placements<'a>(
    scene: &'a Scene,
    pose: Option<&'a ScenePose>,
    cancellation: Option<&'a CancellationToken>,
) -> Result<impl Iterator<Item = Result<VisibleMeshSource, EvalError>> + 'a, EvalError> {
    if let Some(pose) = pose {
        pose.check_scene_match(scene)?;
    }
    let sources = MeshSources::filtered(scene, pose, GeometryRoleFilter::VisualOnly, cancellation);
    Ok(sources.visible().map(|source| {
        let source = source?;
        Ok((
            source.mesh,
            source.instance.map(|(id, _)| id),
            source.count(),
        ))
    }))
}

/// Lists sorted, exact focus labels for the scene's visible visual mesh placements.
///
/// Uses authored visibility and the same paths and disambiguation as the preview.
/// `max_memory_bytes` bounds the combined label table and returned strings.
///
/// # Errors
///
/// Returns [`EvalError::LimitExceeded`] if the labels exceed the memory budget,
/// or an evaluation error for invalid ancestry, failed allocation, or cancellation.
pub fn visible_occurrence_labels(
    scene: &Scene,
    max_memory_bytes: usize,
    cancellation: Option<&CancellationToken>,
) -> Result<Vec<String>, EvalError> {
    const LIMIT: EvalError = EvalError::LimitExceeded("mesh occurrence label bytes");
    check_cancelled(cancellation)?;
    let sources = MeshSources::filtered(scene, None, GeometryRoleFilter::VisualOnly, cancellation);
    let mut budget = LabelBudget::default();
    let mut remaining = max_memory_bytes;
    for source in sources.visible() {
        budget.add(scene, source?, cancellation)?;
        remaining = budget
            .bytes()
            .and_then(|bytes| {
                bytes.checked_add(budget.occurrences.checked_mul(size_of::<String>())?)
            })
            .and_then(|bytes| max_memory_bytes.checked_sub(bytes))
            .ok_or(LIMIT)?;
    }
    let labels = Labels::build(sources, budget, |_| true)?;
    let mut result = Vec::new();
    result.try_reserve_exact(labels.iter().len())?;
    for (index, (_, label)) in labels.iter().enumerate() {
        checkpoint(cancellation, index)?;
        remaining = remaining.checked_sub(label.len()).ok_or(LIMIT)?;
        result.push(label.to_owned()?);
    }
    check_cancelled(cancellation)?;
    Ok(result)
}

impl MeshPlacements<'_> {
    pub(crate) fn role(self) -> GeometryRoleFlags {
        self.instance
            .map_or_else(GeometryRoleFlags::default, |(_, instance)| {
                instance.collision_role
            })
    }

    pub(crate) fn count(self) -> usize {
        self.instance
            .and_then(|(_, instance)| instance.instance_transforms.as_ref())
            .map_or(1, Vec::len)
    }

    fn collision_visibility_root(
        self,
        scene: &Scene,
        pose: Option<&ScenePose>,
        cancellation: Option<&CancellationToken>,
        cache: &mut [NodeVisibility],
    ) -> Result<Option<NodeId>, EvalError> {
        let Some((_, instance)) = self.instance else {
            return Ok(None);
        };
        let owner = contact_owner(scene, instance.node);
        if owner != instance.node {
            return Ok(Some(owner));
        }
        let node = scene.node(instance.node).ok_or(EvalError::InvalidData(
            "mesh occurrence ancestry references an unknown node",
        ))?;
        // A collision-only leaf is a proxy attachment. Physical link nodes, roots,
        // and nodes carrying visual geometry retain their own visibility.
        if pose.map_or(node.visible, |pose| {
            pose.local_visibility()[instance.node.index()]
        }) || self.role().is_visual()
            || node.parent.is_none()
            || !node.children.is_empty()
            || !can_be_attachment(node)
        {
            return Ok(None);
        }
        if let Some(value) = cache
            .get(instance.node.index())
            .and_then(|n| n.collision_leaf)
        {
            return Ok(if value { node.parent } else { None });
        }
        for (index, &id) in node.mesh_instances.iter().enumerate() {
            checkpoint(cancellation, index)?;
            let role = scene
                .mesh_instance(id)
                .ok_or(EvalError::InvalidData(
                    "unknown mesh instance on collision attachment",
                ))?
                .collision_role;
            if role.is_visual() || !role.is_collision() {
                if let Some(slot) = cache.get_mut(instance.node.index()) {
                    slot.collision_leaf = Some(false);
                }
                return Ok(None);
            }
        }
        if let Some(slot) = cache.get_mut(instance.node.index()) {
            slot.collision_leaf = Some(true);
        }
        Ok(node.parent)
    }

    fn ancestors<'a, 'control>(
        mut next: Option<NodeId>,
        scene: &'a Scene,
        cancellation: Option<&'control CancellationToken>,
    ) -> impl Iterator<Item = Result<(NodeId, &'a baozi_core::Node), EvalError>> + use<'a, 'control>
    {
        let mut depth = 0;
        std::iter::from_fn(move || {
            let id = next.take()?;
            let result = checkpoint(cancellation, depth).and_then(|()| {
                if depth == scene.nodes.len() {
                    return Err(EvalError::InvalidData("cyclic mesh occurrence ancestry"));
                }
                let node = scene.node(id).ok_or(EvalError::InvalidData(
                    "mesh occurrence ancestry references an unknown node",
                ))?;
                next = node.parent;
                depth += 1;
                Ok((id, node))
            });
            Some(result)
        })
    }

    fn names<'a, 'control>(
        self,
        scene: &'a Scene,
        cancellation: Option<&'control CancellationToken>,
    ) -> impl Iterator<Item = Result<&'a str, EvalError>> + use<'a, 'control> {
        Self::ancestors(
            self.instance.map(|(_, instance)| instance.node),
            scene,
            cancellation,
        )
        .filter_map(|ancestor| match ancestor {
            Ok((_, node)) => node.name.as_deref().filter(|name| !name.is_empty()).map(Ok),
            Err(error) => Some(Err(error)),
        })
    }

    pub(crate) fn has_node_name(
        self,
        scene: &Scene,
        wanted: &str,
        cancellation: Option<&CancellationToken>,
    ) -> Result<bool, EvalError> {
        for name in self.names(scene, cancellation) {
            if name? == wanted {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn path<'a>(
        self,
        scene: &'a Scene,
        cancellation: Option<&CancellationToken>,
    ) -> Result<Path<'a>, EvalError> {
        let mut names = self.names(scene, cancellation);
        let Some(leaf) = names.next().transpose()? else {
            return Ok(Path::Mesh(self.mesh.index()));
        };
        let Some(parent) = names.next().transpose()? else {
            return Ok(Path::Borrowed(leaf));
        };
        let length = names.try_fold(join_length(leaf.len(), parent.len())?, |len, name| {
            join_length(len, name?.len())
        })?;
        Ok(Path::Joined(length))
    }
}

fn join_length(left: usize, right: usize) -> Result<usize, EvalError> {
    left.checked_add(right)
        .and_then(|size| size.checked_add(1))
        .ok_or(EvalError::LimitExceeded("mesh occurrence label bytes"))
}

#[cfg(test)]
mod visibility_tests {
    use super::*;
    use baozi_core::{CollisionRole, LogicalMesh};

    #[test]
    fn deep_visibility_is_iterative_and_recomputed_for_each_traversal() {
        let mut scene = Scene::new();
        let mesh = scene.add_mesh(LogicalMesh::new(vec![]));
        let root = scene.add_root_node(Node::new());
        let mut last = root;
        for _ in 0..10000 {
            last = scene.add_child_node(last, Node::new()).unwrap();
            scene.add_mesh_instance(last, mesh).unwrap();
        }
        let count = |scene: &Scene| {
            visible_mesh_placements(scene, None, None)
                .unwrap()
                .try_fold(0, |n, item| item.map(|_| n + 1))
        };
        assert_eq!(count(&scene).unwrap(), 10000);
        scene[root].visible = false;
        assert_eq!(count(&scene).unwrap(), 0);
        scene[root].visible = true;
        scene[root].parent = Some(last);
        assert!(matches!(
            count(&scene),
            Err(EvalError::InvalidData("cyclic mesh occurrence ancestry"))
        ));
        scene[root].parent = Some(NodeId(u32::MAX));
        assert!(matches!(count(&scene), Err(EvalError::InvalidData(_))));
    }

    #[test]
    fn hidden_leaf_with_many_collision_placements_checks_every_role() {
        let mut scene = Scene::new();
        let mesh = scene.add_mesh(LogicalMesh::new(vec![]));
        let root = scene.add_root_node(Node::new());
        let leaf = scene.add_child_node(root, Node::new()).unwrap();
        scene[leaf].visible = false;
        for _ in 0..5000 {
            let id = scene.add_mesh_instance(leaf, mesh).unwrap();
            scene[id].collision_role = CollisionRole::Collision;
        }
        let count = |scene: &Scene| {
            MeshSources::contact_filtered(scene, None, GeometryRoleFilter::CollisionOnly, None)
                .visible()
                .try_fold(0, |n, item| item.map(|_| n + 1))
        };
        assert_eq!(count(&scene).unwrap(), 5000);
        scene[leaf].mesh_instances.push(MeshInstanceId(u32::MAX));
        assert!(matches!(count(&scene), Err(EvalError::InvalidData(_))));
        scene[leaf].mesh_instances.pop();
        scene.add_mesh_instance(leaf, mesh).unwrap();
        assert_eq!(count(&scene).unwrap(), 0);
    }
}
