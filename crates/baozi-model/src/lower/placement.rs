use std::ops::Range;
use std::sync::Arc;

use baozi_core::{Node, NodeId};

use super::{SceneLowerer, core_matrix, core_trs, geometry};
use crate::budget::overflow;
use crate::compile::{Placement, Shape};
use crate::error::{ModelError, ModelErrorKind};
use crate::external::core_affine_to_row_major;
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, invert_affine, mul, trs};
use crate::socket::Socket;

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
        let (mut content, target) = self.placement_nodes(placement, *context)?;
        let material = context.inherited_material.or(placement.material);
        content.inherited_material = material;
        content.path = &path;
        content.depth += 1;
        let content_node = content.parent.expect("placement has a scene node");
        let exact_to_local = mul(&invert_affine(&content.actual)?, &content.exact);
        let geometry_exact = mul(&content.exact, &placement.value.mat);
        self.publish_sockets(placement, &path, &geometry_exact)?;
        self.emit_shape(
            placement,
            content_node,
            &content.actual,
            &geometry_exact,
            material,
        )?;

        let mut anonymous_index = 0;
        if let Shape::Group(children) = &placement.value.shape {
            let source = Context {
                exact: geometry_exact,
                pending: mul(&content.pending, &placement.value.mat),
                reconcile_mating: content.reconcile_mating || placement.value.reconcile_mating,
                ..content
            };
            self.children(children, &source, &mut anonymous_index, None)?;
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
        if let Some(name) = &placement.name
            && self.named.insert(name.clone(), id).is_some()
        {
            return Err(ModelError::new(
                ModelErrorKind::DuplicateName,
                format!("duplicate placement {name:?}"),
            ));
        }
        if let Some(mount) = &placement.mount
            && mount.child_offset != IDENTITY
        {
            self.frame_node(&mut context, &mount.child_offset)?;
        }
        context.exact = exact;
        Ok((context, id))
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
        node: NodeId,
        actual: &Mat4D,
        geometry_exact: &Mat4D,
        material: Option<MaterialSlotId>,
    ) -> Result<(), ModelError> {
        let residual = mul(&invert_affine(actual)?, geometry_exact);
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
                geometry::polygon_mesh(
                    mesh,
                    geometry::PolygonPlacement {
                        residual: &residual,
                        world: geometry_exact,
                        actual,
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
                    .transform(geometry_exact)?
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
                        Ok(())
                    };
                }
                geometry::rebase_surface(&mut surface, actual, self.control)?;
                let skin_geometry = skin.as_ref().map(|(_, weights)| geometry::SkinGeometry {
                    weights,
                    provenance: Some(solid.provenance()),
                    ledger: &mut self.ledger,
                });
                geometry::surface_mesh(surface, material, self.control, skin_geometry)?
            }
            Shape::Group(_) => return Ok(()),
            Shape::External(external) => {
                return self.external(&external.scene, node, &residual, material);
            }
        };
        if let Some((skin_id, _)) = skin {
            mesh.name.clone_from(&placement.name);
            let mesh_node = self.add_node(Some(node), Node::new())?;
            let instance = self.add_mesh(mesh_node, mesh)?;
            self.scene[instance].skin = Some(skin_id);
        } else {
            self.add_mesh(node, mesh)?;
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
