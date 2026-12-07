use std::{collections::HashMap, mem::size_of};

use baozi_core::MeshId;
use baozi_import::util::alloc::try_reserve_map;
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    Files, invalid,
    layer::{Specifier, Value, field, push},
    mesh,
};

use super::{Index, Projection, physics};

type Binding<'a> = (usize, mesh::MaterialBinding<'a>);

#[derive(Default)]
pub(super) struct MaterialAncestors<'a> {
    effective: HashMap<(usize, Purpose), Option<Binding<'a>>>,
    pending: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Purpose {
    Visual,
    Physics,
}

impl<'a> MaterialAncestors<'a> {
    fn resolve(
        &mut self,
        index: &Index<'a, '_>,
        start: Option<usize>,
        purpose: Purpose,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Option<Binding<'a>>, ImportError> {
        let mut inherited = None;
        for ancestor in std::iter::successors(start, |&row| index.parent(row)) {
            context.check_cancelled()?;
            if let Some(cached) = self.effective.get(&(ancestor, purpose)) {
                inherited = *cached;
                break;
            }
            push(&mut self.pending, ancestor, budget)?;
        }
        while let Some(ancestor) = self.pending.pop() {
            context.check_cancelled()?;
            let authored = match purpose {
                Purpose::Visual => mesh::material_binding(index.nth(ancestor), context)?,
                Purpose::Physics => mesh::physics_binding(index.nth(ancestor), context)?,
            };
            if !inherited.is_some_and(|(_, binding)| binding.stronger)
                && let Some(binding) = authored
            {
                inherited = Some((ancestor, binding));
            }
            if self.effective.len() == self.effective.capacity() {
                let growth = self.effective.capacity().max(4).saturating_mul(2);
                budget.charge_arrays(&[(
                    growth,
                    size_of::<((usize, Purpose), Option<Binding<'_>>)>() + 1,
                )])?;
                try_reserve_map(
                    &mut self.effective,
                    1,
                    "OpenUSD inherited material bindings",
                )?;
            }
            self.effective.insert((ancestor, purpose), inherited);
        }
        Ok(inherited)
    }
}

impl Projection<'_> {
    pub(super) fn store_mesh<'layer>(
        &mut self,
        index: &Index<'layer, '_>,
        row: usize,
        files: &Files<'_>,
        ancestors: &mut MaterialAncestors<'layer>,
        mut geometry: mesh::Geometry<'layer>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<MeshId, ImportError> {
        let double_sided = match index.nth(row).value("doubleSided") {
            Some(Value::Bool(value)) => *value,
            None | Some(Value::None) => false,
            _ => return Err(invalid("doubleSided must be a boolean")),
        };
        let inherited =
            ancestors.resolve(index, index.parent(row), Purpose::Visual, self.budget, ctx)?;
        let physical = ancestors.resolve(index, Some(row), Purpose::Physics, self.budget, ctx)?;
        let inherited_target =
            inherited.map(|(owner, binding)| (index.path(owner), binding.target));
        let strong_ancestor = inherited.is_some_and(|(_, binding)| binding.stronger);
        for (((primitive, binding), owner), subset_physics) in geometry
            .mesh
            .primitives
            .iter_mut()
            .zip(geometry.bindings)
            .zip(geometry.binding_owners)
            .zip(geometry.subset_physics)
        {
            ctx.check_cancelled()?;
            let binding = binding.filter(|_| !strong_ancestor);
            let owner_row = match owner.filter(|_| binding.is_some()) {
                Some(subset) => index.resolve_path(row, subset, ctx)?.unwrap_or(row),
                None => row,
            };
            let surface = binding
                .map(|binding| (index.path(owner_row), binding))
                .or(inherited_target);
            let mut physical_binding = physical.map(|(owner, binding)| (owner, binding.target));
            if !physical.is_some_and(|(_, binding)| binding.stronger)
                && let Some((target, subset)) = subset_physics
                && let Some(subset) = index.resolve_path(row, subset, ctx)?
            {
                physical_binding = Some((subset, target));
            }
            let physical = self.physics_target(index, physical_binding, ctx)?;
            primitive.material = self.materials.resolve(
                surface,
                physical,
                self.units,
                index,
                files,
                primitive,
                double_sided,
                &mut self.scene,
                self.budget,
                ctx,
            )?;
            if primitive.material.is_none() && double_sided {
                primitive.material = Some(
                    self.materials
                        .default_double_sided(&mut self.scene, self.budget)?,
                );
            }
        }
        let id = MeshId::try_from(self.scene.meshes.len())
            .map_err(|_| invalid("scene mesh IDs exceed u32"))?;
        push(&mut self.scene.meshes, geometry.mesh, self.budget)?;
        Ok(id)
    }

    fn physics_target(
        &mut self,
        index: &Index<'_, '_>,
        binding: Option<(usize, &str)>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<usize>, ImportError> {
        let Some((owner, path)) = binding else {
            return Ok(None);
        };
        let target = index.resolve_path(owner, path, ctx)?.filter(|&row| {
            let prim = index.nth(row);
            prim.type_name == "Material"
                && prim.specifier == Specifier::Def
                && !matches!(field(&prim.fields, "active"), Some(Value::Bool(false)))
                && physics::has_schema(prim, "PhysicsMaterialAPI")
        });
        if target.is_none() {
            physics::omit(
                &mut self.scene,
                ctx,
                index.path(owner),
                format_args!(
                    "material:binding:physics target {path} is not a resolved PhysicsMaterialAPI material"
                ),
            )?;
        }
        Ok(target)
    }
}
