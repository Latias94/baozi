use std::sync::Arc;

use baozi_core::{
    KinematicJointKind, Material, MaterialId, MeshInstanceId, Node, NodeId, RigidBodyKind,
    RigidBodyPhysics,
};

use super::{Context, LinkGeometryRole, SceneLowerer, core_matrix, core_trs, placement_path};
use crate::budget::{ModelLedger, overflow};
use crate::compile::{Link, Placement, Shape};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::{core_affine_to_row_major, extract_link_solid};
use crate::material::MaterialSlotId;
use crate::math::{
    IDENTITY, Mat4D, det3, dot, invert_affine, length, mul, orthonormal_frame, transform_point, trs,
};
use crate::physics::inertia::{self, MassProperties};
use crate::recipe::{RigidBodyDef, validate_rigid_body_scale};

impl SceneLowerer<'_> {
    pub(super) fn link_node<'a>(
        &mut self,
        placement: &Placement,
        link: &Link,
        mut context: Context<'a>,
    ) -> Result<(Context<'a>, NodeId), ModelError> {
        let mut node = Node::new();
        node.name.clone_from(&placement.name);
        if let Some(joint) = &link.joint {
            if context.parent.is_none() {
                return Err(invalid(format!(
                    "joint {:?} requires a parent link",
                    joint.name
                )));
            }
            self.ledger.charge_buffer(1, size_of::<String>() + 32)?;
            self.ledger.charge_memory(joint.name.len())?;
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
        let exact_frame = mul(&context.exact, &placement_frame);
        let world_frame = if link.rigid_body.is_some() {
            let (frame, reflected) = body_frame(exact_frame)?;
            if reflected && let Some(joint) = &mut node.joint {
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
            frame
        } else {
            exact_frame
        };
        let frame = relative_frame(&context.actual, &world_frame)?;
        let direct_trs = placement.authored.filter(|authored| {
            placement.mount.is_none()
                && context.pending == IDENTITY
                && (link.rigid_body.is_none() || authored.scale.iter().all(|&s| s > 0.0))
        });
        node.transform = if let Some(mut authored) = direct_trs {
            // Recover the joint origin even if a parent's TRS rounded away part
            // of its transform. Keep the authored rotation for animation.
            authored.translate = std::array::from_fn(|row| frame[row][3]);
            if link.rigid_body.is_some() {
                // The local scale compensates for any scale still baked into the
                // parent node's world transform, keeping the link frame metric.
                authored.scale = [length(std::array::from_fn(|row| frame[row][0])); 3];
            }
            core_trs(authored)?
        } else {
            core_matrix(&frame)?
        };
        context.actual = mul(
            &context.actual,
            &core_affine_to_row_major(node.transform.to_matrix()),
        );
        // The authored placement includes the mount's child offset and every
        // ancestor's unrounded transform. Preserve it independently of the node's
        // f32 frame, carrying any difference into geometry and child placements.
        context.exact = mul(&context.exact, &placement.mat);
        context.pending = relative_frame(&context.actual, &context.exact)?;
        let id = self.add_node(context.parent, node)?;
        context.parent = Some(id);
        self.register_placement(placement, id)?;
        Ok((context, id))
    }

    pub(super) fn emit_link(
        &mut self,
        placement: &Placement,
        link: &Link,
        context: &Context<'_>,
        anonymous: &mut usize,
    ) -> Result<(), ModelError> {
        let mut mass = link
            .rigid_body
            .filter(|body| {
                body.kind == RigidBodyKind::Dynamic
                    || body.mass_kg.is_some()
                    || body.density_kg_m3.is_some()
            })
            .map(|body| LinkMass::new(body, &context.actual))
            .transpose()?;
        let role = if link.collision.is_some() {
            LinkGeometryRole::Visual
        } else {
            LinkGeometryRole::Preserve
        };
        self.link_shape(placement, *context, role, anonymous, &mut mass)?;
        let node = context.parent.expect("link node");
        if let Some(body) = link.rigid_body {
            let physics = if let Some(mass) = mass {
                mass.finish(&mut self.ledger, self.control)?
            } else {
                RigidBodyPhysics::new(body.kind, 0.0, [0.0; 3], [0.0; 6])
            };
            if !physics.is_valid() {
                return Err(invalid("link has invalid mass, center of mass or inertia"));
            }
            self.scene[node].rigid_body = Some(physics);
        }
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
        Ok(())
    }

    fn link_shape(
        &mut self,
        placement: &Placement,
        context: Context<'_>,
        role: LinkGeometryRole,
        anonymous: &mut usize,
        mass: &mut Option<LinkMass>,
    ) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.check_depth(context.depth)?;
        let node = context.parent.expect("link node");
        let local = mul(&context.pending, &placement.value.mat);
        let material = context.inherited_material;
        if let Shape::Group(children) = &placement.value.shape {
            self.link_parts(
                children,
                Context {
                    pending: local,
                    exact: mul(&context.exact, &placement.value.mat),
                    ..context
                },
                role,
                anonymous,
                mass,
            )?;
        } else {
            let instance = self.emit_shape(
                placement,
                node,
                &context.actual,
                &local,
                material,
                Some(role),
            )?;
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
        mass: &mut Option<LinkMass>,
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
            let path = placement_path(part.name.as_deref(), &child)?;
            let pending = mul(&context.pending, &part.mat);
            let child = Context {
                path: &path,
                pending,
                exact: mul(&context.exact, &part.mat),
                inherited_material: context.inherited_material.or(part.material),
                ..child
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
        mass: &mut LinkMass,
        shape: &Shape,
        local: &Mat4D,
        instance: Option<MeshInstanceId>,
        material: Option<MaterialSlotId>,
    ) -> Result<(), ModelError> {
        let metric = mul(&mass.metric_from_local, local);
        let result = match shape {
            Shape::Polygon(mesh, _) => {
                mass.read_densities(
                    mesh.faces.iter().map(|face| {
                        material_density(
                            &self.scene.materials,
                            material.unwrap_or(face.meta.material),
                        )
                    }),
                    &mut self.ledger,
                    self.control,
                )?;
                inertia::from_poly_mesh(mesh, &metric, &mut self.ledger, self.control)?
            }
            Shape::External(external) => {
                let mesh = extract_link_solid(&external.scene, &mut self.ledger, self.control)
                    .map_err(inertia::solid_error)?;
                mass.read_densities(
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
                let Some(id) = instance else { return Ok(()) };
                let mesh = &self.scene[self.scene[id].mesh];
                mass.read_densities(
                    mesh.primitives.iter().map(|primitive| {
                        let slot = primitive
                            .material
                            .map_or(crate::external::DEFAULT_MATERIAL_SLOT, |id| {
                                MaterialSlotId(id.0)
                            });
                        material_density(&self.scene.materials, slot)
                    }),
                    &mut self.ledger,
                    self.control,
                )?;
                inertia::from_mesh(
                    mesh,
                    &mass.metric_from_local,
                    &mut self.ledger,
                    self.control,
                )?
            }
        };
        mass.push(result, &mut self.ledger)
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

fn body_frame(mut local: Mat4D) -> Result<(Mat4D, bool), ModelError> {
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
    Ok((local, reflected))
}

struct LinkMass {
    body: RigidBodyDef,
    density: Option<f64>,
    parts: Vec<MassProperties>,
    metric_from_local: Mat4D,
}

impl LinkMass {
    fn new(body: RigidBodyDef, world: &Mat4D) -> Result<Self, ModelError> {
        // Base the integration axes on the delivered transform. Orthonormalizing
        // them removes f32 scale and shear drift from the physical mass integral.
        let [up, forward] = [1, 2].map(|axis| std::array::from_fn(|row| world[row][axis]));
        let [x, y, z] = orthonormal_frame(up, forward)
            .ok_or_else(|| invalid("rigid_body frame requires orthogonal axes"))?;
        let mut metric = *world;
        for (row, values) in metric.iter_mut().take(3).enumerate() {
            values[..3].copy_from_slice(&[x[row], y[row], z[row]]);
        }
        Ok(Self {
            body,
            density: body.density_kg_m3,
            parts: Vec::new(),
            metric_from_local: relative_frame(&metric, world)?,
        })
    }

    fn read_densities(
        &mut self,
        densities: impl ExactSizeIterator<Item = Option<f64>>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        if self.body.mass_kg.is_some() || self.body.density_kg_m3.is_some() {
            return Ok(());
        }
        ledger.charge_work(densities.len())?;
        for density in densities {
            control.check()?;
            let density = density.ok_or_else(|| invalid(
                "dynamic link has a visual material without density_kg_m3; specify rigid_body.mass_kg or rigid_body.density_kg_m3"
            ))?;
            if self.density.is_some_and(|previous| previous != density) {
                return Err(invalid(
                    "dynamic link has ambiguous material densities; specify rigid_body.mass_kg or rigid_body.density_kg_m3",
                ));
            }
            self.density = Some(density);
        }
        Ok(())
    }

    fn push(
        &mut self,
        properties: MassProperties,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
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
        let (mass, density) = if let Some(mass) = self.body.mass_kg {
            (mass, mass / properties.volume)
        } else {
            let density = self.density.ok_or_else(|| {
                invalid("dynamic link requires a material density or mass override")
            })?;
            (density * properties.volume, density)
        };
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
