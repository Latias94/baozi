use std::collections::BTreeMap;
use std::sync::Arc;

use baozi_core::{Material, MaterialId, NodeId, RigidBodyKind, RigidBodyPhysics, Scene};

use super::{Context, Link, SceneLowerer, invalid, node_matrix, relative_frame};
use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, invert_affine, mul, orthonormal_frame, transform_point};
use crate::physics::inertia::{self, MassProperties};
use crate::recipe::RigidBodyDef;

pub(in crate::lower::placement) struct LinkMass {
    mass_kg: Option<f64>,
    density_kg_m3: Option<f64>,
    parts: Vec<MassProperties>,
    deferred: Vec<(NodeId, usize)>,
    pub(super) metric_from_local: Mat4D,
    pub(super) fallback_density_material: Option<MaterialSlotId>,
}

pub(in crate::lower) struct PendingRigidBody {
    node: NodeId,
    link: Arc<Link>,
    mass: Option<LinkMass>,
    pivot: bool,
    depth: usize,
    path: String,
}

struct MassGeometry<'a> {
    scene: &'a Scene,
    definitions: &'a BTreeMap<usize, Arc<str>>,
    bind_frames: &'a BTreeMap<NodeId, Mat4D>,
}

impl SceneLowerer<'_> {
    pub(in crate::lower::placement) fn queue_rigid_body(
        &mut self,
        link: &Arc<Link>,
        pivot: bool,
        context: &Context<'_>,
        mass: Option<LinkMass>,
    ) -> Result<(), ModelError> {
        self.ledger
            .charge_buffer(1, size_of::<PendingRigidBody>())?;
        self.ledger.charge_memory(context.path.len())?;
        self.pending_rigid_bodies.push(PendingRigidBody {
            node: context.parent.expect("link node"),
            link: Arc::clone(link),
            mass,
            pivot,
            depth: context.depth,
            path: context.path.to_owned(),
        });
        Ok(())
    }

    pub(in crate::lower::placement) fn finish_rigid_bodies(&mut self) -> Result<(), ModelError> {
        // Jobs are queued in postorder. Descendant bodies are already marked
        // when a pivot measures its own geometry, including late-bound meshes.
        for job in std::mem::take(&mut self.pending_rigid_bodies) {
            self.control.check()?;
            let body = job.link.rigid_body.as_ref().expect("rigid body job");
            self.finish_rigid_body(job.node, body, job.mass, job.pivot, job.depth)
                .map_err(|error| error.at_node(&job.path))?;
        }
        Ok(())
    }

    fn finish_rigid_body(
        &mut self,
        node: NodeId,
        body: &RigidBodyDef,
        mass: Option<LinkMass>,
        pivot: bool,
        depth: usize,
    ) -> Result<(), ModelError> {
        let physics = if body.virtual_inertia {
            let mut physics =
                RigidBodyPhysics::new(body.kind, 1e-4, [0.0; 3], [1e-8, 1e-8, 1e-8, 0.0, 0.0, 0.0]);
            physics.virtual_inertia = true;
            physics
        } else if let Some(mut mass) = mass {
            let geometry = MassGeometry {
                scene: &self.scene,
                definitions: &self.mass_definitions,
                bind_frames: &self.mesh_bind_frames,
            };
            let parts = std::mem::take(&mut mass.deferred);
            let children = self.scene[node].children.iter().filter(|_| pivot);
            for (part, depth) in parts
                .into_iter()
                .chain(children.map(|&child| (child, depth)))
            {
                mass.collect_parts(
                    &geometry,
                    part,
                    &IDENTITY,
                    depth,
                    &mut self.ledger,
                    self.control,
                )?;
            }
            if pivot && mass.parts.is_empty() && body.kind == RigidBodyKind::Dynamic {
                let message = if body.mass_kg.is_none() {
                    "dynamic pivot is missing rigid_body.mass_kg and has no child geometry to compute mass and inertia"
                } else {
                    "dynamic pivot requires solid child geometry to compute inertia"
                };
                return Err(invalid(message));
            }
            mass.finish(body.kind, &mut self.ledger, self.control)?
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
}

impl LinkMass {
    pub(in crate::lower::placement) fn new(
        body: &RigidBodyDef,
        world: &Mat4D,
        fallback_density_material: Option<MaterialSlotId>,
    ) -> Result<Self, ModelError> {
        // Use orthonormal metric axes for the physical mass integral.
        let [up, forward] = [1, 2].map(|axis| std::array::from_fn(|row| world[row][axis]));
        let [x, y, z] = orthonormal_frame(up, forward)
            .ok_or_else(|| invalid("rigid_body frame requires orthogonal axes"))?;
        let mut metric = *world;
        for (row, values) in metric.iter_mut().take(3).enumerate() {
            values[..3].copy_from_slice(&[x[row], y[row], z[row]]);
        }
        Ok(Self {
            mass_kg: body.mass_kg,
            density_kg_m3: body.density_kg_m3,
            parts: Vec::new(),
            deferred: Vec::new(),
            metric_from_local: relative_frame(&metric, world)?,
            fallback_density_material,
        })
    }

    pub(in crate::lower::placement) fn part_density(
        &self,
        densities: impl ExactSizeIterator<Item = Option<f64>>,
        (path, mesh): (&str, Option<&str>),
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<f64>, ModelError> {
        if self.mass_kg.is_some() {
            return Ok(None);
        }
        if let Some(density) = self.density_kg_m3 {
            return Ok(Some(density));
        }
        ledger.charge_work(densities.len())?;
        let mut previous = None;
        for density in densities {
            control.check()?;
            let density = density.ok_or_else(|| invalid(format!(
                "dynamic link mesh {:?} on node {path:?} has a visual material without density_kg_m3. Specify rigid_body.mass_kg or rigid_body.density_kg_m3",
                mesh.unwrap_or(path),
            )))?;
            if previous.is_some_and(|previous| previous != density) {
                return Err(invalid(
                    "a solid in the dynamic link has ambiguous material densities; specify rigid_body.mass_kg or rigid_body.density_kg_m3",
                ));
            }
            previous = Some(density);
        }
        Ok(previous)
    }

    pub(super) fn defer_parts(
        &mut self,
        node: NodeId,
        depth: usize,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        ledger.charge_buffer(1, size_of::<(NodeId, usize)>())?;
        self.deferred.push((node, depth));
        Ok(())
    }

    fn collect_parts(
        &mut self,
        geometry: &MassGeometry<'_>,
        id: NodeId,
        parent: &Mat4D,
        depth: usize,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        control.check()?;
        ledger.check_depth(depth)?;
        ledger.charge_work(1)?;
        let node = &geometry.scene[id];
        if node.rigid_body.is_some() || node.joint.is_some() {
            return Ok(());
        }
        let local = geometry
            .bind_frames
            .get(&id)
            .copied()
            .unwrap_or_else(|| node_matrix(node));
        let frame = mul(parent, &local);
        let metric = mul(&self.metric_from_local, &frame);
        for &instance_id in &node.mesh_instances {
            let instance = &geometry.scene[instance_id];
            let mesh = &geometry.scene[instance.mesh];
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
                mesh.primitives.iter().map(|primitive| {
                    primitive_density(
                        geometry.scene,
                        primitive.material,
                        self.fallback_density_material,
                    )
                }),
                (
                    node.name.as_deref().unwrap_or("unnamed"),
                    mesh.name.as_deref(),
                ),
                ledger,
                control,
            )?;
            for &local in locals {
                let local = crate::lower::transpose(
                    &baozi_core::AuthoredTransform64::from(local).to_matrix_f64(),
                );
                let properties = inertia::from_mesh(mesh, &mul(&metric, &local), ledger, control)
                    .map_err(|error| {
                    match geometry.definitions.get(&instance_id.index()) {
                        Some(name) => error.at_definition(name.as_ref()),
                        None => error,
                    }
                })?;
                self.push(properties, density, ledger)?;
            }
        }
        for &child in &node.children {
            self.collect_parts(geometry, child, &frame, depth + 1, ledger, control)?;
        }
        Ok(())
    }

    pub(in crate::lower::placement) fn push(
        &mut self,
        mut properties: MassProperties,
        density: Option<f64>,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        if self.mass_kg.is_none() {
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
        kind: RigidBodyKind,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<RigidBodyPhysics, ModelError> {
        let properties = inertia::combine(&self.parts, ledger, control)?;
        let mass = self.mass_kg.unwrap_or(properties.volume);
        let density = self.mass_kg.map_or(1.0, |mass| mass / properties.volume);
        if !mass.is_finite() || mass <= 0.0 || !density.is_finite() || density <= 0.0 {
            return Err(invalid(
                "link mass or density exceeds the precision of the model",
            ));
        }
        Ok(RigidBodyPhysics::new(
            kind,
            mass,
            transform_point(
                &invert_affine(&self.metric_from_local)?,
                properties.center_of_mass,
            ),
            properties.inertia_tensor.map(|inertia| inertia * density),
        ))
    }
}

pub(super) fn primitive_density(
    scene: &Scene,
    material: Option<MaterialId>,
    fallback: Option<MaterialSlotId>,
) -> Option<f64> {
    let slot = material.map_or(MaterialSlotId(0), |id| MaterialSlotId(id.0));
    if slot.0 == 0
        && let Some(fallback) = fallback
    {
        return material_density(&scene.materials, fallback);
    }
    material_density(&scene.materials, slot)
}

pub(super) fn material_density(materials: &[Material], slot: MaterialSlotId) -> Option<f64> {
    materials
        .get(MaterialId::new(slot.0).index())?
        .physics?
        .density_kg_m3
}
