use std::ops::Range;
use std::sync::Arc;

use baozi_core::{CollisionRole, MeshInstanceId, Node, NodeId};

use super::{SceneLowerer, core_matrix, core_trs, geometry, scene_error};
use crate::budget::overflow;
use crate::compile::{Placement, Shape};
use crate::error::{ModelError, ModelErrorKind};
use crate::external::core_affine_to_row_major;
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, invert_affine, mul, trs};
use crate::socket::Socket;

mod link;

#[derive(Clone, Copy)]
struct Context<'a> {
    parent: Option<NodeId>,
    exact: Mat4D,
    actual: Mat4D,
    pending: Mat4D,
    inherited_material: Option<MaterialSlotId>,
    reconcile_mating: bool,
    path: &'a str,
    depth: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LinkGeometryRole {
    Preserve,
    Visual,
    Collision,
}

impl LinkGeometryRole {
    pub(super) fn map_role(self, source: CollisionRole) -> Option<CollisionRole> {
        match self {
            Self::Preserve => Some(source),
            Self::Visual => source.is_visual().then_some(CollisionRole::Visual),
            Self::Collision => Some(CollisionRole::Collision),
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

impl SceneLowerer<'_> {
    pub(crate) fn root(&mut self, root: &Placement, index: usize) -> Result<(), ModelError> {
        let path = format!("@{index}");
        self.placement(
            root,
            &Context {
                parent: None,
                exact: IDENTITY,
                actual: IDENTITY,
                pending: IDENTITY,
                inherited_material: None,
                reconcile_mating: false,
                path: &path,
                depth: 1,
            },
        )?;
        Ok(())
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
        let material = context.inherited_material.or(placement.material);
        content.inherited_material = material;
        content.path = &path;
        content.depth += 1;
        let content_node = content.parent.expect("placement has a scene node");
        let exact_to_local = if placement.link.is_some() {
            content.pending
        } else {
            mul(&invert_affine(&content.actual)?, &content.exact)
        };
        let geometry_exact = mul(&content.exact, &placement.value.mat);
        self.publish_sockets(placement, &path, &geometry_exact)?;
        let mut anonymous_index = 0;
        if let Some(link) = &placement.link {
            self.emit_link(placement, link, &content, &mut anonymous_index)
                .map_err(|error| error.at_node(&path))?;
        } else {
            self.emit_shape(placement, &content, &geometry_exact, material, None)?;
            if let Shape::Group(children) = &placement.value.shape {
                let source = Context {
                    exact: geometry_exact,
                    pending: mul(&content.pending, &placement.value.mat),
                    reconcile_mating: content.reconcile_mating || placement.value.reconcile_mating,
                    ..content
                };
                self.children(children, &source, &mut anonymous_index, None)?;
            }
        }
        let mut nodes = PlacedNodes {
            node: content_node,
            target,
            geometry: start..self.scene.nodes.len(),
            subtree: start..self.scene.nodes.len(),
            residual: exact_to_local,
            fitted_world: content.reconcile_mating.then_some(content.actual),
        };
        self.children(
            &placement.children,
            &content,
            &mut anonymous_index,
            Some(&nodes),
        )?;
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
        if let Some(authored) = placement.authored {
            node.transform = core_trs(authored)?;
            if context.pending != IDENTITY {
                let authored = trs(authored.translate, authored.rotate_deg, authored.scale);
                context.pending = mul(
                    &invert_affine(&authored)?,
                    &mul(&context.pending, &authored),
                );
            }
        } else {
            context.pending = mul(&context.pending, &placement.mat);
        }
        context.actual = mul(
            &context.actual,
            &core_affine_to_row_major(node.transform.to_matrix()),
        );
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
                format!("duplicate placement {name:?}"),
            ));
        }
        Ok(())
    }

    fn frame_node(&mut self, context: &mut Context<'_>, matrix: &Mat4D) -> Result<(), ModelError> {
        let mut node = Node::new();
        node.transform = core_matrix(matrix)?;
        context.actual = mul(
            &context.actual,
            &core_affine_to_row_major(node.transform.to_matrix()),
        );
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

    fn emit_shape(
        &mut self,
        placement: &Placement,
        context: &Context<'_>,
        geometry_exact: &Mat4D,
        material: Option<MaterialSlotId>,
        link_role: Option<LinkGeometryRole>,
    ) -> Result<Option<MeshInstanceId>, ModelError> {
        let node = context.parent.expect("placement has a scene node");
        let actual = &context.actual;
        let mut geometry_actual = if link_role.is_some() {
            IDENTITY
        } else {
            *actual
        };
        let mut geometry_exact = *geometry_exact;
        let mut residual = mul(&invert_affine(&geometry_actual)?, &geometry_exact);
        // Pending transforms still have to be baked into the mesh. In
        // particular, implicit array offsets have no corresponding node TRS.
        let key = if placement.skin.is_none() && link_role.is_none() && context.pending == IDENTITY
        {
            self.meshes_by_source.prepare(
                &placement.value,
                material,
                &mut residual,
                &mut geometry_exact,
                &mut geometry_actual,
                &mut self.ledger,
            )?
        } else {
            None
        };
        if let Some(mesh) = key.as_ref().and_then(|key| self.meshes_by_source.get(key)) {
            return self
                .scene
                .add_mesh_instance(node, mesh)
                .map(Some)
                .map_err(scene_error);
        }
        let skin = if let Some(bind) = &placement.skin {
            let skeletons = Arc::clone(&self.skeletons);
            let skeleton = skeletons.get(&bind.skeleton).ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::UnknownReference,
                    format!("unknown skeleton {:?}", bind.skeleton),
                )
            })?;
            Some(self.skin(node, placement.name.as_deref(), bind, skeleton, actual)?)
        } else {
            None
        };
        let mut mesh = match &placement.value.shape {
            Shape::Polygon(mesh, counts) => {
                self.bill_surface(*counts)?;
                let healed = if self.validate_f32_export_precision {
                    super::quantize_and_heal_f32_if_needed(mesh, &mut self.ledger, self.control)
                        .map_err(|error| error.at_node(context.path))?
                } else {
                    None
                };
                geometry::polygon_mesh(
                    healed.as_ref().unwrap_or(mesh),
                    geometry::PolygonPlacement {
                        residual: &residual,
                        world: &geometry_exact,
                        actual: &geometry_actual,
                    },
                    material,
                    (self.smooth_angle_deg, self.normal_weighting),
                    self.control,
                    skin.as_ref().map(|(_, weights)| weights),
                    &mut self.ledger,
                )?
            }
            Shape::Solid(solid) => {
                self.bill_surface(solid.geometry_counts())?;
                let mut surface = solid
                    .transform(&geometry_exact)?
                    .reconstruct_surface_with_control(
                        self.smooth_angle_deg,
                        self.normal_weighting,
                        &mut self.ledger,
                        self.control,
                    )?;
                self.seams = self
                    .seams
                    .checked_add(surface.boolean_seam_edge_count)
                    .ok_or_else(overflow)?;
                if surface.triangles.is_empty() {
                    return if skin.is_some() {
                        Err(ModelError::new(
                            ModelErrorKind::InvalidRecipe,
                            "cannot skin an empty solid",
                        ))
                    } else {
                        Ok(None)
                    };
                }
                geometry::rebase_surface(&mut surface, &geometry_actual, self.control)?;
                let skin_geometry = skin.as_ref().map(|(_, weights)| geometry::SkinGeometry {
                    weights,
                    provenance: Some(solid.provenance()),
                    ledger: &mut self.ledger,
                });
                geometry::surface_mesh(surface, material, self.control, skin_geometry)?
            }
            Shape::Group(_) => return Ok(None),
            Shape::External(external) => {
                if let Some(role) = link_role {
                    self.external_on_link(&external.scene, node, &residual, material, role)?;
                } else {
                    self.external(&external.scene, node, &residual, material)?;
                }
                return Ok(None);
            }
        };
        if link_role.is_some() || skin.is_some() {
            mesh.name.clone_from(&placement.name);
        }
        let mesh_node = if skin.is_some() && link_role.is_none() {
            self.add_node(Some(node), Node::new())?
        } else {
            node
        };
        let instance = self.add_mesh(mesh_node, mesh)?;
        if let Some(key) = key {
            self.meshes_by_source
                .insert(key, self.scene[instance].mesh, &mut self.ledger)?;
        }
        self.scene[instance].skin = skin.map(|(id, _)| id);
        if let Some(role) = link_role {
            self.scene[instance].collision_role = role
                .map_role(CollisionRole::Visual)
                .expect("generated link geometry is retained");
        }
        Ok(Some(instance))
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
