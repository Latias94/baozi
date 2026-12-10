use std::ops::Range;
use std::sync::Arc;

use baozi_core::{GeometryRoleFlags, Node, NodeId, SceneSpace};

use super::rig::{RigScope, SkinBinding};
use super::{SceneLowerer, core_matrix, core_trs, geometry, node_matrix};
use crate::compile::{Placement, Shape};
use crate::error::{ModelError, ModelErrorKind, PLACEMENT_NAME_HINT};
use crate::external::{convert_external_material_uvs, convert_external_primitive_uvs};
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, det3, dot, invert_affine, mul};
use crate::ops::decal::card::DecalCard;
use crate::socket::Socket;

mod link;
mod live_skin;
mod mesh;

pub(super) use link::PendingRigidBody;
pub(super) use live_skin::PendingSkinBinding;
pub(super) use mesh::FaceRegions;

#[derive(Clone, Copy)]
struct Context<'a> {
    parent: Option<NodeId>,
    exact: Mat4D,
    exact_node_frame: Mat4D,
    pending: Mat4D,
    inherited_material: Option<MaterialSlotId>,
    explicit_material: bool,
    has_collision_proxy: bool,
    reconcile_mating: bool,
    scaled_ancestor: bool,
    track_mass_sources: bool,
    skin: Option<&'a SkinBinding>,
    live_skin: Option<usize>,
    skin_can_end_at_link: bool,
    path: &'a str,
    depth: usize,
}

impl Context<'_> {
    fn with_material(mut self, placement: &Placement) -> Self {
        self.inherited_material = placement.material.or(self.inherited_material);
        // Generated geometry belongs to the same authored placement.
        self.explicit_material = placement.material.is_some()
            || (placement.authored.is_none() && self.explicit_material);
        self
    }
}

fn placement_scale(placement: &Placement) -> bool {
    placement.authored.map_or_else(
        || has_scale(&placement.mat),
        |authored| authored.scale != [1.0; 3],
    )
}

fn has_scale(matrix: &Mat4D) -> bool {
    let columns: [[f64; 3]; 3] =
        std::array::from_fn(|i| [matrix[0][i], matrix[1][i], matrix[2][i]]);
    det3(matrix) <= 0.0
        || columns.iter().enumerate().any(|(i, &a)| {
            columns[..=i].iter().enumerate().any(|(j, &b)| {
                let expected = if i == j { 1.0 } else { 0.0 };
                (dot(a, b) - expected).abs() > 64.0 * f64::EPSILON
            })
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LinkGeometryRole {
    Preserve,
    Visual,
    Collision,
}

impl LinkGeometryRole {
    pub(super) fn map_role(self, source: GeometryRoleFlags) -> Option<GeometryRoleFlags> {
        match self {
            Self::Preserve => Some(source),
            Self::Visual => source
                .is_visual()
                .then_some(source & !GeometryRoleFlags::COLLIDER),
            Self::Collision => {
                (source.is_collision() || source.is_structural_mass() || source.is_manufacturable())
                    .then_some(GeometryRoleFlags::COLLIDER_ONLY)
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct PlacedNodes {
    pub(super) node: NodeId,
    pub(super) target: NodeId,
    pub(super) geometry: Range<usize>,
    pub(super) subtree: Range<usize>,
    pub(super) residual: Mat4D,
    pub(super) fitted_world: Option<Mat4D>,
}

pub(super) struct PendingDecalCard {
    card: Arc<DecalCard>,
    mat: Mat4D,
    node: NodeId,
}

impl SceneLowerer<'_> {
    pub(crate) fn finish_decal_cards(&mut self) -> Result<(), ModelError> {
        self.emit_decal_cards()?;
        if self.scene.space == SceneSpace::BLENDER {
            // All procedural and imported surfaces are evaluated in top-left UVs.
            // Deliver the bottom-left UV parameterization specified by SceneSpace::BLENDER.
            convert_external_material_uvs(
                self.scene.space,
                &mut self.scene.materials,
                self.control,
            )?;
            for mesh in &mut self.scene.meshes {
                for primitive in &mut mesh.primitives {
                    self.control.check()?;
                    for channel in &primitive.texcoords {
                        self.ledger.charge_work(channel.values.len())?;
                    }
                    convert_external_primitive_uvs(self.scene.space, primitive, self.control)?;
                }
            }
        }
        Ok(())
    }

    fn emit_decal_cards(&mut self) -> Result<(), ModelError> {
        self.ledger.charge_work(self.decal_cards.len())?;
        for card in std::mem::take(&mut self.decal_cards) {
            self.control.check()?;
            let triangles = card.card.triangles.len();
            self.bill_surface((crate::budget::product(triangles, 3)?, triangles))?;
            let mesh = geometry::decal_mesh(&card.card, &card.mat, &mut self.ledger, self.control)?;
            let instance = self.add_mesh(card.node, mesh, false)?;
            self.scene[instance].collision_role = GeometryRoleFlags::DECAL_OVERLAY;
        }
        Ok(())
    }

    pub(crate) fn roots(&mut self, roots: &[Placement]) -> Result<(), ModelError> {
        self.collect_transfer_sources(roots)?;
        self.plan_sibling_rigs(None, roots.iter())?;
        for (index, root) in roots.iter().enumerate() {
            let path = format!("@{index}");
            self.placement(
                root,
                &Context {
                    parent: None,
                    exact: IDENTITY,
                    exact_node_frame: IDENTITY,
                    pending: IDENTITY,
                    inherited_material: None,
                    explicit_material: false,
                    has_collision_proxy: false,
                    reconcile_mating: false,
                    scaled_ancestor: false,
                    track_mass_sources: false,
                    skin: None,
                    live_skin: None,
                    skin_can_end_at_link: false,
                    path: &path,
                    depth: 1,
                },
            )?;
        }
        self.finish_live_skins()?;
        self.finish_rigid_bodies()
    }

    fn placement(
        &mut self,
        placement: &Placement,
        context: &Context<'_>,
    ) -> Result<PlacedNodes, ModelError> {
        self.control.check()?;
        self.ledger.check_depth(context.depth)?;
        let start = self.scene.nodes.len();
        let path = placement_path(placement.name.as_deref(), context)?;
        let (mut content, target) = self.placement_nodes(placement, *context).map_err(|error| {
            if placement.link.is_some() {
                error.at_node(&path)
            } else {
                error
            }
        })?;
        content = content.with_material(placement);
        if let Some(link) = &placement.link
            && !link.is_site
        {
            if (content.skin.is_some() || content.live_skin.is_some()) && placement.skin.is_none() {
                if !content.skin_can_end_at_link {
                    return Err(
                        crate::rig::invalid("a group skin cannot cross a rigid link")
                            .at_node(&path),
                    );
                }
                content.skin = None;
                content.live_skin = None;
            }
            content.has_collision_proxy = link.collision.is_some();
        }
        if !content.explicit_material
            && content.inherited_material.is_some()
            && let Some(link) = &placement.link
            && (link.rigid_body.is_some() || link.joint.is_some())
            && self
                .link_uses_authored_material(placement, link, context.depth)
                .map_err(|error| error.at_node(&path))?
        {
            content.inherited_material = None;
        }
        content.path = &path;
        content.depth += 1;
        content.scaled_ancestor |= placement_scale(placement);
        let content_node = content.parent.expect("placement has a scene node");
        let geometry_exact = mul(&content.exact, &placement.value.mat);
        self.publish_sockets(placement, &path, &geometry_exact)?;
        let scope = if placement.link.is_some() {
            RigScope::Link(content_node)
        } else if placement.mount.is_some() {
            RigScope::Siblings(self.scene[target].parent)
        } else {
            RigScope::Siblings(context.parent)
        };
        let (skin, live_skin) =
            self.placement_skin(placement, &content, scope, &context.exact_node_frame)?;
        let shape_context = Context {
            skin: if placement.skin.is_some() {
                skin.as_ref()
            } else {
                content.skin
            },
            live_skin,
            skin_can_end_at_link: placement.skin.is_none() && content.skin_can_end_at_link,
            ..content
        };
        let source_children: &[Placement] = match &placement.value.shape {
            Shape::Group(children) if placement.link.is_none() => children,
            _ => &[],
        };
        self.plan_sibling_rigs(
            Some(content_node),
            source_children.iter().chain(&placement.children),
        )?;
        let mut anonymous_index = 0;
        let mass = if let Some(link) = &placement.link {
            self.emit_link(placement, link, &shape_context, &mut anonymous_index)
                .map_err(|error| error.at_node(&path))?
        } else {
            self.emit_shape(placement, &shape_context, &geometry_exact, None)?;
            if !source_children.is_empty() {
                let source = Context {
                    exact: geometry_exact,
                    pending: mul(&content.pending, &placement.value.mat),
                    reconcile_mating: content.reconcile_mating || placement.value.reconcile_mating,
                    scaled_ancestor: content.scaled_ancestor || has_scale(&placement.value.mat),
                    ..shape_context
                };
                self.children(source_children, &source, &mut anonymous_index, None)?;
            }
            None
        };
        let mut nodes = PlacedNodes {
            node: content_node,
            target,
            geometry: start..self.scene.nodes.len(),
            subtree: start..self.scene.nodes.len(),
            residual: content.pending,
            fitted_world: content.reconcile_mating.then_some(content.exact_node_frame),
        };
        self.children(
            &placement.children,
            &Context {
                // Explicit children can own an independent rigid link. A skin
                // bound to the source group still covers its generated members.
                skin_can_end_at_link: placement.skin.is_some() || content.skin_can_end_at_link,
                track_mass_sources: content.track_mass_sources
                    || (placement.pivot && mass.is_some()),
                ..shape_context
            },
            &mut anonymous_index,
            Some(&nodes),
        )?;
        if let Some(link) = &placement.link
            && link.rigid_body.is_some()
        {
            self.queue_rigid_body(link, placement.pivot, &content, mass)?;
        }
        nodes.subtree.end = self.scene.nodes.len();
        Ok(nodes)
    }

    fn placement_nodes<'a>(
        &mut self,
        placement: &Placement,
        mut context: Context<'a>,
    ) -> Result<(Context<'a>, NodeId), ModelError> {
        if let Some(link) = &placement.link {
            return self.link_node(placement, link, context);
        }
        let exact = mul(&context.exact, &placement.mat);
        // Keep inherited transforms outside the local TRS that animation can replace.
        let needs_frame = placement.name.is_some()
            || placement.mount.is_some()
            || placement.skin.is_some()
            || placement.children.iter().any(|child| child.mount.is_some());
        if needs_frame && context.pending != IDENTITY {
            let pending = context.pending;
            self.frame_node(&mut context, &pending)?;
            context.pending = IDENTITY;
        }
        if let Some(mount) = &placement.mount {
            self.frame_node(&mut context, &mount.frame)?;
        }
        let mut node = Node::new();
        node.name.clone_from(&placement.name);
        node.transform_pivot = placement.pivot;
        if let Some(authored) = placement.authored {
            node.set_transform_f64(core_trs(authored)?);
            if context.pending != IDENTITY {
                let authored = node_matrix(&node);
                context.pending = mul(
                    &invert_affine(&authored)?,
                    &mul(&context.pending, &authored),
                );
            }
        } else {
            context.pending = mul(&context.pending, &placement.mat);
        }
        context.exact_node_frame = mul(&context.exact_node_frame, &node_matrix(&node));
        let id = self.add_node(context.parent, node)?;
        context.parent = Some(id);
        self.register_placement(placement, id)?;
        if let Some(mount) = &placement.mount
            && mount.child_offset != IDENTITY
        {
            self.frame_node(&mut context, &mount.child_offset)?;
        }
        context.exact = exact;
        Ok((context, id))
    }

    fn register_placement(&mut self, placement: &Placement, id: NodeId) -> Result<(), ModelError> {
        if let Some(name) = &placement.name
            && self.named.insert(name.clone(), id).is_some()
        {
            return Err(ModelError::new(
                ModelErrorKind::DuplicateName,
                format!("duplicate placement {name:?}. {PLACEMENT_NAME_HINT}"),
            ));
        }
        Ok(())
    }

    fn frame_node(&mut self, context: &mut Context<'_>, matrix: &Mat4D) -> Result<(), ModelError> {
        let mut node = Node::new();
        node.set_transform_f64(core_matrix(matrix)?);
        context.exact_node_frame = mul(&context.exact_node_frame, matrix);
        context.parent = Some(self.add_node(context.parent, node)?);
        Ok(())
    }

    fn children(
        &mut self,
        children: &[Placement],
        context: &Context<'_>,
        anonymous_index: &mut usize,
        parent: Option<&PlacedNodes>,
    ) -> Result<(), ModelError> {
        let mut previous: Option<PlacedNodes> = None;
        for (index, child) in children.iter().enumerate() {
            let index = if child.name.is_none() {
                let next = *anonymous_index;
                *anonymous_index += 1;
                next
            } else {
                index
            };
            let child_path = format!("{}/@{index}", context.path);
            let nodes = self.placement(
                child,
                &Context {
                    path: &child_path,
                    ..*context
                },
            )?;
            if let (Some(mount), Some(parent)) = (&child.mount, parent) {
                self.declare_mating(mount.patch, parent, parent.geometry.clone(), &nodes)?;
            }
            if let (Some(patch), Some(target)) = (&child.legacy_mate, &previous) {
                self.declare_mating(**patch, target, target.subtree.clone(), &nodes)?;
            }
            previous = Some(nodes);
        }
        Ok(())
    }

    fn publish_sockets(
        &mut self,
        placement: &Placement,
        path: &str,
        geometry_exact: &Mat4D,
    ) -> Result<(), ModelError> {
        self.ledger
            .charge_buffer(placement.value.sockets.len(), size_of::<Socket>())?;
        for (name, socket) in placement.value.sockets.iter() {
            let socket = socket.transform(geometry_exact)?;
            let socket_path = format!("{path}/{name}");
            match self.sockets.entry(socket_path) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(socket);
                }
                std::collections::btree_map::Entry::Occupied(entry) => {
                    return Err(ModelError::new(
                        ModelErrorKind::DuplicateName,
                        format!("duplicate socket path {:?}", entry.key()),
                    ));
                }
            };
        }
        Ok(())
    }
}

fn placement_path(name: Option<&str>, context: &Context<'_>) -> Result<String, ModelError> {
    let Some(name) = name else {
        return Ok(context.path.to_owned());
    };
    if name.is_empty() || name.contains('/') || name.starts_with('@') {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRecipe,
            "placement name must be nonempty, contain no slash, and not start with '@'",
        )
        .at_node(name));
    }
    Ok(if context.parent.is_none() {
        name.to_owned()
    } else {
        format!("{}/{name}", context.path)
    })
}
