use std::ops::Range;
use std::sync::Arc;

use baozi_core::{CollisionRole, MeshInstanceId, Node, NodeId, SceneSpace};

use super::{SceneLowerer, core_matrix, core_trs, geometry, node_matrix, scene_error};
use crate::budget::overflow;
use crate::compile::{Placement, Shape};
use crate::csg::ManifoldSolid;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{
    convert_external_material_uvs, convert_external_primitive_uvs, scene_space_matrix,
};
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, det3, dot, invert_affine, mul};
use crate::ops::decal::card::DecalCard;
use crate::ops::surface_atlas::buffer;
use crate::socket::Socket;

mod link;

#[derive(Clone, Copy)]
struct Context<'a> {
    parent: Option<NodeId>,
    exact: Mat4D,
    exact_node_frame: Mat4D,
    pending: Mat4D,
    inherited_material: Option<MaterialSlotId>,
    explicit_material: bool,
    reconcile_mating: bool,
    scaled_ancestor: bool,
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
        if self.decal_cards.is_empty() {
            return Ok(());
        }
        let count = self.scene.nodes.len();
        self.ledger.charge_work(count)?;
        self.ledger
            .charge_work(crate::budget::product(self.scene.mesh_instances.len(), 2)?)?;
        self.ledger.charge_work(self.decal_cards.len())?;
        let mut links = buffer(count, &mut self.ledger)?;
        links.resize(count, None);
        let mut owners = buffer(count, &mut self.ledger)?;
        owners.resize(count, NodeId::new(0));
        let mut order = buffer(count, &mut self.ledger)?;
        order.extend_from_slice(&self.scene.roots);
        let mut next = 0;
        while let Some(&id) = order.get(next) {
            self.control.check()?;
            next += 1;
            let node = &self.scene[id];
            let owner = baozi_core::physics::robotics_geometry_parent(node).unwrap_or(id);
            links[id.index()] = if node.rigid_body.is_some() || node.joint.is_some() {
                Some(id)
            } else {
                node.parent.and_then(|parent| links[parent.index()])
            };
            owners[id.index()] = links[id.index()].unwrap_or(owner);
            order.extend_from_slice(&node.children);
        }
        let mut has_collision = buffer(count, &mut self.ledger)?;
        has_collision.resize(count, false);
        for instance in &self.scene.mesh_instances {
            self.control.check()?;
            has_collision[owners[instance.node.index()].index()] |=
                instance.collision_role.is_collision();
        }
        let mut promote = buffer(count, &mut self.ledger)?;
        promote.resize(count, false);
        for card in &self.decal_cards {
            self.control.check()?;
            let owner = owners[card.node.index()].index();
            promote[owner] = !has_collision[owner];
        }
        // Contact analysis falls back to visual geometry for owners with no collider.
        // Make that same physical geometry explicit before attaching visual cards.
        for instance in &mut self.scene.mesh_instances {
            self.control.check()?;
            if promote[owners[instance.node.index()].index()]
                && instance.collision_role == CollisionRole::Visual
            {
                instance.collision_role = CollisionRole::VisualAndCollision;
            }
        }
        for card in std::mem::take(&mut self.decal_cards) {
            self.control.check()?;
            let triangles = card.card.triangles.len();
            self.bill_surface((crate::budget::product(triangles, 3)?, triangles))?;
            let mesh = geometry::decal_mesh(&card.card, &card.mat, &mut self.ledger, self.control)?;
            self.add_mesh(card.node, mesh)?;
        }
        Ok(())
    }

    pub(crate) fn root(&mut self, root: &Placement, index: usize) -> Result<(), ModelError> {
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
                reconcile_mating: false,
                scaled_ancestor: false,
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
        content = content.with_material(placement);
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
        let mut anonymous_index = 0;
        let mass = if let Some(link) = &placement.link {
            self.emit_link(placement, link, &content, &mut anonymous_index)
                .map_err(|error| error.at_node(&path))?
        } else {
            self.emit_shape(placement, &content, &geometry_exact, None)?;
            if let Shape::Group(children) = &placement.value.shape {
                let source = Context {
                    exact: geometry_exact,
                    pending: mul(&content.pending, &placement.value.mat),
                    reconcile_mating: content.reconcile_mating || placement.value.reconcile_mating,
                    scaled_ancestor: content.scaled_ancestor || has_scale(&placement.value.mat),
                    ..content
                };
                self.children(children, &source, &mut anonymous_index, None)?;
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
            &content,
            &mut anonymous_index,
            Some(&nodes),
        )?;
        if let Some(body) = placement
            .link
            .as_ref()
            .and_then(|link| link.rigid_body.as_ref())
        {
            self.finish_link(body, placement.pivot, &content, mass)
                .map_err(|error| error.at_node(&path))?;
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
                format!("duplicate placement {name:?}"),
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

    fn emit_shape(
        &mut self,
        placement: &Placement,
        context: &Context<'_>,
        geometry_exact: &Mat4D,
        link_role: Option<LinkGeometryRole>,
    ) -> Result<Option<MeshInstanceId>, ModelError> {
        let material = context.inherited_material;
        let inherited = !context.explicit_material && material.is_some();
        let material = if let Shape::Polygon(mesh, _) = &placement.value.shape {
            self.material_for_unpainted(
                material,
                inherited,
                mesh.faces.iter().map(|face| face.meta.material),
            )?
        } else {
            material
        };
        let needs_surface_material = match &placement.value.shape {
            Shape::Solid(solid) if inherited => self.solid_may_have_paint(solid)?,
            _ => false,
        };
        let node = context.parent.expect("placement has a scene node");
        let actual = &context.exact_node_frame;
        let mut geometry_actual = if link_role.is_some() {
            IDENTITY
        } else {
            *actual
        };
        let mut geometry_exact = *geometry_exact;
        let mut residual = if link_role.is_some() {
            geometry_exact
        } else {
            mul(&context.pending, &placement.value.mat)
        };
        if link_role != Some(LinkGeometryRole::Collision) && !placement.value.decal_cards.is_empty()
        {
            if placement.skin.is_some() {
                return Err(ModelError::new(
                    ModelErrorKind::InvalidRecipe,
                    "mesh_card decals require an unskinned placement",
                ));
            }
            for card in placement.value.decal_cards.iter() {
                self.control.check()?;
                if self.decal_cards.len() == self.decal_cards.capacity() {
                    let grow = self.decal_cards.len().max(4);
                    self.ledger
                        .charge_buffer(grow, size_of::<PendingDecalCard>())?;
                    self.decal_cards
                        .try_reserve_exact(grow)
                        .map_err(|_| overflow())?;
                }
                self.decal_cards.push(PendingDecalCard {
                    card: Arc::clone(&card.card),
                    mat: mul(&residual, &card.to_local),
                    node,
                });
            }
        }
        // Pending transforms still have to be baked into the mesh. In
        // particular, implicit array offsets have no corresponding node TRS.
        // A potentially painted solid needs its surviving faces before choosing
        // whether to apply an inherited slot or keep the surface materials.
        let key = if placement.skin.is_none()
            && link_role.is_none()
            && context.pending == IDENTITY
            && !needs_surface_material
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
                let material = self.material_for_unpainted(
                    material,
                    needs_surface_material,
                    surface.triangles.iter().map(|triangle| triangle.material),
                )?;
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
                let residual = if self.scene.space == SceneSpace::BLENDER {
                    mul(
                        &residual,
                        &invert_affine(&scene_space_matrix(self.scene.space)?)?,
                    )
                } else {
                    residual
                };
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

    fn material_for_unpainted(
        &mut self,
        material: Option<MaterialSlotId>,
        inherited: bool,
        slots: impl ExactSizeIterator<Item = MaterialSlotId>,
    ) -> Result<Option<MaterialSlotId>, ModelError> {
        if inherited && self.has_painted_slots(slots)? {
            return Ok(None);
        }
        Ok(material)
    }

    fn has_painted_slots(
        &mut self,
        slots: impl ExactSizeIterator<Item = MaterialSlotId>,
    ) -> Result<bool, ModelError> {
        self.ledger.charge_work(slots.len())?;
        for (index, slot) in slots.enumerate() {
            if index.is_multiple_of(256) {
                self.control.check()?;
            }
            if slot != MaterialSlotId::default() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn solid_may_have_paint(&mut self, solid: &ManifoldSolid) -> Result<bool, ModelError> {
        if solid.is_empty() {
            return Ok(false);
        }
        self.ledger.charge_work(solid.provenance().runs.len())?;
        for run in solid.provenance().runs.values() {
            self.control.check()?;
            let painted = match run.material_override {
                Some(slot) => slot != MaterialSlotId::default(),
                None => self.has_painted_slots(
                    run.leaf
                        .triangles
                        .iter()
                        .map(|triangle| triangle.meta.material),
                )?,
            };
            if painted {
                return Ok(true);
            }
        }
        Ok(false)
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
