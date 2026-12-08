use std::sync::Arc;

use baozi_core::{
    GeometryRoleFlags, KinematicJointKind, Material, MaterialId, MeshInstanceId, Node, NodeId,
    RigidBodyKind, RigidBodyPhysics, Scene,
};

use super::{
    Context, LinkGeometryRole, SceneLowerer, core_matrix, core_trs, has_scale, node_matrix,
    placement_path, placement_scale,
};
use crate::budget::{ModelLedger, overflow};
use crate::compile::{Evaluated, Link, Placement, Shape};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::extract_link_solid;
use crate::material::MaterialSlotId;
use crate::math::{
    IDENTITY, Mat4D, Vec3D, det3, dot, invert_affine, length, mul, orthonormal_frame, scale,
    transform_point, trs,
};
use crate::physics::inertia::{self, MassProperties};
use crate::recipe::{RigidBodyDef, validate_rigid_body_scale};

impl SceneLowerer<'_> {
    pub(crate) fn validate_joint_bodies(&mut self) -> Result<(), ModelError> {
        self.ledger.charge_work(self.scene.nodes.len())?;
        for node in &self.scene.nodes {
            self.control.check()?;
            let Some(joint) = node
                .joint
                .as_ref()
                .filter(|joint| joint.kind != KinematicJointKind::Fixed)
            else {
                continue;
            };
            let parent = node.parent.and_then(|id| self.scene.node(id));
            for (side, body_node) in [("parent", parent), ("child", Some(node))] {
                if !body_node
                    .and_then(|node| node.rigid_body)
                    .is_some_and(|body| body.is_valid())
                {
                    let label = body_node
                        .and_then(|node| node.name.as_deref())
                        .unwrap_or("unnamed");
                    return Err(invalid(format!(
                        "physics.joint_on_non_rigid_pivot: movable joint {:?} requires valid rigid_body on its {side} link {label:?}. Set rigid_body.virtual_inertia for a massless pivot",
                        joint.name,
                    )).at_node(node.name.as_deref().unwrap_or(&joint.name)));
                }
            }
        }
        Ok(())
    }

    pub(super) fn link_uses_authored_material(
        &mut self,
        placement: &Placement,
        link: &Link,
        depth: usize,
    ) -> Result<bool, ModelError> {
        if !matches!(placement.value.shape, Shape::Group(_))
            && placement.children.is_empty()
            && link.collision.is_none()
        {
            // Single meshes resolve the fallback against their delivered faces.
            return Ok(false);
        }
        if self.shape_uses_authored_material(&placement.value, depth)?
            || self.link_parts_use_authored_material(&placement.children, depth + 1)?
        {
            return Ok(true);
        }
        match &link.collision {
            Some(collision) => self.shape_uses_authored_material(collision, depth),
            None => Ok(false),
        }
    }

    fn link_parts_use_authored_material(
        &mut self,
        parts: &[Placement],
        depth: usize,
    ) -> Result<bool, ModelError> {
        for part in parts {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            if part.link.is_none()
                && (part.material.is_some()
                    || self.shape_uses_authored_material(&part.value, depth)?
                    || self.link_parts_use_authored_material(&part.children, depth + 1)?)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn shape_uses_authored_material(
        &mut self,
        value: &Evaluated,
        depth: usize,
    ) -> Result<bool, ModelError> {
        self.control.check()?;
        self.ledger.check_depth(depth)?;
        match &value.shape {
            Shape::Polygon(mesh, _) => {
                self.has_painted_slots(mesh.faces.iter().map(|face| face.meta.material))
            }
            Shape::Group(parts) => self.link_parts_use_authored_material(parts, depth + 1),
            Shape::Solid(solid) if self.solid_may_have_paint(solid)? => {
                // Boolean provenance includes faces that the operation removed.
                let before = self.ledger.usage().memory_bytes;
                let surface = solid.reconstruct_surface_with_control(
                    self.smooth_angle_deg,
                    self.normal_weighting,
                    &mut self.ledger,
                    self.control,
                )?;
                let painted = self
                    .has_painted_slots(surface.triangles.iter().map(|triangle| triangle.material));
                drop(surface);
                self.ledger
                    .release_memory(self.ledger.usage().memory_bytes - before);
                painted
            }
            Shape::Solid(_) | Shape::External(_) => Ok(false),
        }
    }

    pub(super) fn link_node<'a>(
        &mut self,
        placement: &Placement,
        link: &Link,
        mut context: Context<'a>,
    ) -> Result<(Context<'a>, NodeId), ModelError> {
        if context.scaled_ancestor && (link.rigid_body.is_some() || link.joint.is_some()) {
            return Err(invalid(
                "ancestors of a rigid_body or joint require unit scale [1, 1, 1]",
            ));
        }
        let mut node = Node::new();
        node.name.clone_from(&placement.name);
        node.transform_pivot = placement.pivot;
        node.is_site = link.is_site;
        if let Some(joint) = &link.joint {
            if context.parent.is_none() {
                if joint.kind != KinematicJointKind::Fixed {
                    return Err(invalid(format!(
                        "physics.joint_on_non_rigid_pivot: movable joint {:?} requires a rigid parent link",
                        joint.name
                    )));
                }
                return Err(invalid(format!(
                    "joint {:?} requires a parent link",
                    joint.name
                )));
            }
            self.ledger.charge_buffer(1, size_of::<String>() + 32)?;
            self.ledger.charge_memory(joint.name.len())?;
            if let Some(mimic) = &joint.mimic {
                self.ledger.charge_memory(mimic.joint.len())?;
            }
            if !self.joint_names.insert(joint.name.clone()) {
                return Err(ModelError::new(
                    ModelErrorKind::DuplicateName,
                    format!("duplicate joint {:?}", joint.name),
                ));
            }
            node.joint = Some(joint.clone());
        }
        let placement_frame = if let Some(mount) = &placement.mount {
            let authored = placement
                .authored
                .expect("mounted link has an authored transform");
            mul(
                &mount.frame,
                &trs(authored.translate, authored.rotate_deg, authored.scale),
            )
        } else {
            placement.mat
        };
        let relative_placement = mul(&context.pending, &placement_frame);
        let (mut frame, residual_scale) = if link.rigid_body.is_some() {
            let exact_frame = mul(&context.exact_node_frame, &relative_placement);
            let (world_frame, scales) = body_frame(exact_frame)?;
            if scales[0] < 0.0
                && let Some(joint) = &mut node.joint
            {
                // body_frame carries the reflection of the X axis in the residual.
                match joint.kind {
                    KinematicJointKind::Prismatic => joint.axis[0] = -joint.axis[0],
                    KinematicJointKind::Revolute | KinematicJointKind::Continuous => {
                        joint.axis[1] = -joint.axis[1];
                        joint.axis[2] = -joint.axis[2];
                    }
                    _ => {}
                }
            }
            (
                relative_frame(&context.exact_node_frame, &world_frame)?,
                scales,
            )
        } else {
            (relative_placement, [1.0; 3])
        };
        // The body frame keeps the original origin. Use the local offset before
        // world composition so even a distant parent preserves the authored digits.
        for (row, authored) in frame.iter_mut().zip(relative_placement).take(3) {
            row[3] = authored[3];
        }
        let direct_trs = placement.authored.filter(|authored| {
            placement.mount.is_none()
                && context.pending == IDENTITY
                && (link.rigid_body.is_none() || authored.scale.iter().all(|&s| s > 0.0))
        });
        let transform = if let Some(mut authored) = direct_trs {
            authored.translate = std::array::from_fn(|row| frame[row][3]);
            if link.rigid_body.is_some() {
                authored.scale = [1.0; 3];
            }
            core_trs(authored)?
        } else {
            core_matrix(&frame)?
        };
        node.set_transform_f64(transform);
        context.exact_node_frame = mul(&context.exact_node_frame, &node_matrix(&node));
        context.exact = mul(&context.exact, &placement.mat);
        let child_offset = placement
            .mount
            .as_ref()
            .map_or(IDENTITY, |mount| mount.child_offset);
        context.pending = mul(&scale(residual_scale.map(unit_at_roundoff)), &child_offset);
        let id = self.add_node(context.parent, node)?;
        context.parent = Some(id);
        self.register_placement(placement, id)?;
        Ok((context, id))
    }

    pub(super) fn emit_link<'a>(
        &mut self,
        placement: &Placement,
        link: &'a Link,
        context: &Context<'_>,
        anonymous: &mut usize,
    ) -> Result<Option<LinkMass<'a>>, ModelError> {
        let mut mass = link
            .rigid_body
            .as_ref()
            .filter(|body| {
                !body.virtual_inertia
                    && (body.kind == RigidBodyKind::Dynamic
                        || body.mass_kg.is_some()
                        || body.density_kg_m3.is_some())
            })
            .map(|body| LinkMass::new(body, &context.exact_node_frame))
            .transpose()?;
        let role = if link.collision.is_some() {
            LinkGeometryRole::Visual
        } else {
            LinkGeometryRole::Preserve
        };
        self.link_shape(placement, *context, role, anonymous, &mut mass)?;
        let node = context.parent.expect("link node");
        if let Some(collision) = &link.collision {
            let proxy = Placement::implicit(Arc::clone(collision), IDENTITY);
            let before = self.scene[node].mesh_instances.len();
            self.link_shape(
                &proxy,
                *context,
                LinkGeometryRole::Collision,
                &mut 0,
                &mut None,
            )?;
            if before == self.scene[node].mesh_instances.len() {
                return Err(invalid("link collision definition has no geometry"));
            }
        }
        Ok(mass)
    }

    pub(super) fn finish_link(
        &mut self,
        body: &RigidBodyDef,
        pivot: bool,
        context: &Context<'_>,
        mass: Option<LinkMass<'_>>,
    ) -> Result<(), ModelError> {
        let node = context.parent.expect("link node");
        let physics = if body.virtual_inertia {
            let mut physics =
                RigidBodyPhysics::new(body.kind, 1e-4, [0.0; 3], [1e-8, 1e-8, 1e-8, 0.0, 0.0, 0.0]);
            physics.virtual_inertia = true;
            physics
        } else if let Some(mut mass) = mass {
            if pivot {
                for &child in &self.scene[node].children {
                    mass.collect_parts(
                        &self.scene,
                        child,
                        &IDENTITY,
                        context.depth,
                        &mut self.ledger,
                        self.control,
                    )?;
                }
                if mass.parts.is_empty() && body.kind == RigidBodyKind::Dynamic {
                    let message = if body.mass_kg.is_none() {
                        "dynamic pivot is missing rigid_body.mass_kg and has no child geometry to compute mass and inertia"
                    } else {
                        "dynamic pivot requires solid child geometry to compute inertia"
                    };
                    return Err(invalid(message));
                }
            }
            mass.finish(&mut self.ledger, self.control)?
        } else {
            RigidBodyPhysics::new(body.kind, 0.0, [0.0; 3], [0.0; 6])
        };
        if !physics.is_valid() {
            return Err(invalid("link has invalid mass, center of mass or inertia"));
        }
        self.scene[node].rigid_body = Some(physics);
        self.ledger.charge_buffer(
            body.disable_collision_with.len(),
            size_of::<(NodeId, String)>(),
        )?;
        self.pending_collision_filters
            .try_reserve(body.disable_collision_with.len())
            .map_err(|_| overflow())?;
        for name in &body.disable_collision_with {
            self.control.check()?;
            self.ledger.charge_memory(name.len())?;
            self.pending_collision_filters.push((node, name.clone()));
        }
        Ok(())
    }

    fn link_shape(
        &mut self,
        placement: &Placement,
        context: Context<'_>,
        role: LinkGeometryRole,
        anonymous: &mut usize,
        mass: &mut Option<LinkMass<'_>>,
    ) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.check_depth(context.depth)?;
        let local = mul(&context.pending, &placement.value.mat);
        let material = context.inherited_material;
        if let Shape::Group(children) = &placement.value.shape {
            self.link_parts(
                children,
                Context {
                    pending: local,
                    exact: mul(&context.exact, &placement.value.mat),
                    scaled_ancestor: context.scaled_ancestor || has_scale(&placement.value.mat),
                    ..context
                },
                role,
                anonymous,
                mass,
            )?;
        } else {
            let instance = self.emit_shape(placement, &context, &local, Some(role))?;
            if let Some(mass) = mass {
                self.link_mass_part(mass, &placement.value.shape, &local, instance, material)?;
            }
        }
        Ok(())
    }

    fn link_parts(
        &mut self,
        parts: &[Placement],
        context: Context<'_>,
        role: LinkGeometryRole,
        anonymous: &mut usize,
        mass: &mut Option<LinkMass<'_>>,
    ) -> Result<(), ModelError> {
        for (index, part) in parts.iter().enumerate() {
            self.control.check()?;
            let index = if part.name.is_some() {
                index
            } else {
                let index = *anonymous;
                *anonymous += 1;
                index
            };
            let path = format!("{}/@{index}", context.path);
            let child = Context {
                path: &path,
                depth: context.depth + 1,
                ..context
            };
            if role != LinkGeometryRole::Collision && part.link.is_some() {
                self.placement(part, &child)?;
                continue;
            }
            if role != LinkGeometryRole::Collision && part.pivot {
                let first = NodeId::try_from(self.scene.nodes.len()).map_err(|_| overflow())?;
                self.placement(part, &child)?;
                if let Some(mass) = mass {
                    mass.collect_parts(
                        &self.scene,
                        first,
                        &IDENTITY,
                        child.depth,
                        &mut self.ledger,
                        self.control,
                    )?;
                }
                continue;
            }
            let path = placement_path(part.name.as_deref(), &child)?;
            let pending = mul(&context.pending, &part.mat);
            let child = Context {
                path: &path,
                pending,
                exact: mul(&context.exact, &part.mat),
                scaled_ancestor: context.scaled_ancestor || placement_scale(part),
                ..child.with_material(part)
            };
            if role != LinkGeometryRole::Collision {
                if let Some(name) = &part.name
                    && !self.folded_link_parts.contains_key(name)
                {
                    self.ledger
                        .charge_buffer(1, size_of::<(String, NodeId)>() + 32)?;
                    self.ledger.charge_memory(name.len())?;
                    self.folded_link_parts
                        .insert(name.clone(), context.parent.expect("link node"));
                }
                let world = mul(&child.exact, &part.value.mat);
                self.publish_sockets(part, &path, &world)?;
            }
            let mut nested_index = 0;
            self.link_shape(part, child, role, &mut nested_index, mass)?;
            self.link_parts(&part.children, child, role, &mut nested_index, mass)?;
        }
        Ok(())
    }

    fn link_mass_part(
        &mut self,
        mass: &mut LinkMass<'_>,
        shape: &Shape,
        local: &Mat4D,
        instance: Option<MeshInstanceId>,
        material: Option<MaterialSlotId>,
    ) -> Result<(), ModelError> {
        let metric = mul(&mass.metric_from_local, local);
        let delivered = instance.map(|id| &self.scene[id]);
        if delivered.is_some_and(|instance| !instance.collision_role.is_structural_mass()) {
            return Ok(());
        }
        let delivered = delivered.map(|instance| &self.scene[instance.mesh]);
        let mut density = if let Some(mesh) = delivered {
            mass.part_density(
                mesh.primitives.iter().map(|primitive| {
                    self.scene
                        .material(primitive.material?)?
                        .physics?
                        .density_kg_m3
                }),
                &mut self.ledger,
                self.control,
            )?
        } else {
            None
        };
        let result = match shape {
            Shape::Polygon(mesh, _) => {
                inertia::from_poly_mesh(mesh, &metric, &mut self.ledger, self.control)?
            }
            Shape::External(external) => {
                let mut structural = None;
                if external.scene.mesh_instances.iter().any(|instance| {
                    instance.collision_role.is_visual()
                        != instance.collision_role.is_structural_mass()
                }) {
                    super::super::bill_scene_clone(
                        &external.scene,
                        &mut self.ledger,
                        self.control,
                    )?;
                    let mut scene = external.scene.clone();
                    for instance in &mut scene.mesh_instances {
                        self.control.check()?;
                        let role = instance.collision_role;
                        instance.collision_role = if role.is_structural_mass() {
                            role | GeometryRoleFlags::VISUAL
                        } else {
                            role & !GeometryRoleFlags::VISUAL
                        };
                    }
                    structural = Some(scene);
                }
                let mesh = extract_link_solid(
                    structural.as_ref().unwrap_or(&external.scene),
                    &mut self.ledger,
                    self.control,
                )
                .map_err(inertia::solid_error)?;
                density = mass.part_density(
                    mesh.faces.iter().map(|face| {
                        material.map_or_else(
                            || material_density(&external.scene.materials, face.meta.material),
                            |slot| material_density(&self.scene.materials, slot),
                        )
                    }),
                    &mut self.ledger,
                    self.control,
                )?;
                inertia::from_poly_mesh(&mesh, &metric, &mut self.ledger, self.control)?
            }
            _ => {
                let Some(mesh) = delivered else { return Ok(()) };
                inertia::from_mesh(
                    mesh,
                    &mass.metric_from_local,
                    &mut self.ledger,
                    self.control,
                )?
            }
        };
        mass.push(result, density, &mut self.ledger)
    }
}

fn relative_frame(parent: &Mat4D, child: &Mat4D) -> Result<Mat4D, ModelError> {
    // Subtract the origins before multiplying by the inverse linear transform.
    // This retains small translation residuals even far from the world origin.
    let mut parent = *parent;
    let mut child = *child;
    for (parent, child) in parent.iter_mut().zip(&mut child).take(3) {
        child[3] -= parent[3];
        parent[3] = 0.0;
    }
    Ok(mul(&invert_affine(&parent)?, &child))
}

fn body_frame(mut local: Mat4D) -> Result<(Mat4D, Vec3D), ModelError> {
    invert_affine(&local)?;
    let columns: [[f64; 3]; 3] =
        std::array::from_fn(|column| std::array::from_fn(|row| local[row][column]));
    let mut scales = columns.map(length);
    validate_rigid_body_scale(scales)?;
    let reflected = det3(&local) < 0.0;
    if reflected {
        scales[0] = -scales[0];
    }
    let [x, y, z] = std::array::from_fn(|i| columns[i].map(|value| value / scales[i]));
    if [dot(x, y), dot(x, z), dot(y, z)]
        .into_iter()
        .any(|value| value.abs() > 1e-6)
    {
        return Err(invalid("rigid_body frame requires orthogonal axes"));
    }
    for (row, values) in local.iter_mut().take(3).enumerate() {
        values[..3].copy_from_slice(&[x[row], y[row], z[row]]);
    }
    // Keep rigid link coordinates metric. Carry uniform scale and reflection
    // in the mesh and downstream placement transforms, leaving a proper link frame.
    Ok((local, scales))
}

fn unit_at_roundoff(value: f64) -> f64 {
    if (value - 1.0).abs() <= 4.0 * f64::EPSILON {
        1.0
    } else {
        value
    }
}

pub(super) struct LinkMass<'a> {
    body: &'a RigidBodyDef,
    parts: Vec<MassProperties>,
    metric_from_local: Mat4D,
}

impl<'a> LinkMass<'a> {
    fn new(body: &'a RigidBodyDef, world: &Mat4D) -> Result<Self, ModelError> {
        // Use orthonormal metric axes for the physical mass integral.
        let [up, forward] = [1, 2].map(|axis| std::array::from_fn(|row| world[row][axis]));
        let [x, y, z] = orthonormal_frame(up, forward)
            .ok_or_else(|| invalid("rigid_body frame requires orthogonal axes"))?;
        let mut metric = *world;
        for (row, values) in metric.iter_mut().take(3).enumerate() {
            values[..3].copy_from_slice(&[x[row], y[row], z[row]]);
        }
        Ok(Self {
            body,
            parts: Vec::new(),
            metric_from_local: relative_frame(&metric, world)?,
        })
    }

    fn part_density(
        &self,
        densities: impl ExactSizeIterator<Item = Option<f64>>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<f64>, ModelError> {
        if self.body.mass_kg.is_some() {
            return Ok(None);
        }
        if let Some(density) = self.body.density_kg_m3 {
            return Ok(Some(density));
        }
        ledger.charge_work(densities.len())?;
        let mut previous = None;
        for density in densities {
            control.check()?;
            let density = density.ok_or_else(|| invalid(
                "dynamic link has a visual material without density_kg_m3; specify rigid_body.mass_kg or rigid_body.density_kg_m3"
            ))?;
            if previous.is_some_and(|previous| previous != density) {
                return Err(invalid(
                    "a solid in the dynamic link has ambiguous material densities; specify rigid_body.mass_kg or rigid_body.density_kg_m3",
                ));
            }
            previous = Some(density);
        }
        Ok(previous)
    }

    fn collect_parts(
        &mut self,
        scene: &Scene,
        id: NodeId,
        parent: &Mat4D,
        depth: usize,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        control.check()?;
        ledger.check_depth(depth)?;
        ledger.charge_work(1)?;
        let node = &scene[id];
        if node.rigid_body.is_some() || node.joint.is_some() {
            return Ok(());
        }
        let frame = mul(parent, &node_matrix(node));
        let metric = mul(&self.metric_from_local, &frame);
        for &id in &node.mesh_instances {
            let instance = &scene[id];
            let mesh = &scene[instance.mesh];
            if !instance.collision_role.is_structural_mass() || mesh.primitives.is_empty() {
                continue;
            }
            let locals = instance
                .instance_transforms
                .as_deref()
                .unwrap_or(&[baozi_core::AuthoredTransform::IDENTITY]);
            if locals.is_empty() {
                continue;
            }
            let density = self.part_density(
                mesh.primitives
                    .iter()
                    .map(|primitive| scene.material(primitive.material?)?.physics?.density_kg_m3),
                ledger,
                control,
            )?;
            for &local in locals {
                let local = super::super::transpose(
                    &baozi_core::AuthoredTransform64::from(local).to_matrix_f64(),
                );
                let properties = inertia::from_mesh(mesh, &mul(&metric, &local), ledger, control)?;
                self.push(properties, density, ledger)?;
            }
        }
        for &child in &node.children {
            self.collect_parts(scene, child, &frame, depth + 1, ledger, control)?;
        }
        Ok(())
    }

    fn push(
        &mut self,
        mut properties: MassProperties,
        density: Option<f64>,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        if self.body.mass_kg.is_none() {
            let density = density.ok_or_else(|| {
                invalid("dynamic link requires a material density or mass override")
            })?;
            // The parallel-axis calculation uses the same moments with mass in place of volume.
            properties.volume *= density;
            properties.inertia_tensor = properties.inertia_tensor.map(|inertia| inertia * density);
        }
        if self.parts.len() == self.parts.capacity() {
            let count = self.parts.len().max(4);
            ledger.charge_buffer(count, size_of::<MassProperties>())?;
            self.parts
                .try_reserve_exact(count)
                .map_err(|_| overflow())?;
        }
        self.parts.push(properties);
        Ok(())
    }

    fn finish(
        self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<RigidBodyPhysics, ModelError> {
        let properties = inertia::combine(&self.parts, ledger, control)?;
        let mass = self.body.mass_kg.unwrap_or(properties.volume);
        let density = self
            .body
            .mass_kg
            .map_or(1.0, |mass| mass / properties.volume);
        if !mass.is_finite() || mass <= 0.0 || !density.is_finite() || density <= 0.0 {
            return Err(invalid(
                "link mass or density exceeds the precision of the model",
            ));
        }
        Ok(RigidBodyPhysics::new(
            self.body.kind,
            mass,
            transform_point(
                &invert_affine(&self.metric_from_local)?,
                properties.center_of_mass,
            ),
            properties.inertia_tensor.map(|inertia| inertia * density),
        ))
    }
}

fn material_density(materials: &[Material], slot: MaterialSlotId) -> Option<f64> {
    materials
        .get(MaterialId::new(slot.0).index())?
        .physics?
        .density_kg_m3
}

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
