use std::collections::BTreeMap;
use std::sync::Arc;

use baozi_core::{Material, MaterialId, NodeId, RigidBodyPhysics, Scene};

use super::{invalid, node_matrix, relative_frame};
use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::material::MaterialSlotId;
use crate::math::{Mat4D, invert_affine, mul, orthonormal_frame, transform_point};
use crate::physics::inertia::{self, MassProperties};
use crate::recipe::RigidBodyDef;

pub(in crate::lower::placement) struct LinkMass<'a> {
    body: &'a RigidBodyDef,
    pub(super) parts: Vec<MassProperties>,
    pub(super) metric_from_local: Mat4D,
    pub(super) fallback_density_material: Option<MaterialSlotId>,
}

impl<'a> LinkMass<'a> {
    pub(in crate::lower::placement) fn new(
        body: &'a RigidBodyDef,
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
            body,
            parts: Vec::new(),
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

    pub(in crate::lower::placement) fn collect_parts(
        &mut self,
        (scene, definitions): (&Scene, &BTreeMap<usize, Arc<str>>),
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
        for &instance_id in &node.mesh_instances {
            let instance = &scene[instance_id];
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
                mesh.primitives.iter().map(|primitive| {
                    primitive_density(scene, primitive.material, self.fallback_density_material)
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
                    .map_err(|error| match definitions.get(&instance_id.index()) {
                    Some(name) => error.at_definition(name.as_ref()),
                    None => error,
                })?;
                self.push(properties, density, ledger)?;
            }
        }
        for &child in &node.children {
            self.collect_parts(
                (scene, definitions),
                child,
                &frame,
                depth + 1,
                ledger,
                control,
            )?;
        }
        Ok(())
    }

    pub(in crate::lower::placement) fn push(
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

    pub(in crate::lower::placement) fn finish(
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
