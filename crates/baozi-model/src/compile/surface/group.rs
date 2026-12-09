use std::sync::Arc;

use super::{Evaluated, Evaluator, ModelError, Shape, SurfaceStack, buffer};
use crate::compile::{Mount, Placement};
use crate::error::{DiagnosticSeverity, ModelDiagnostic};
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, invert_affine, mul};
use crate::mating::MatingPatch;

impl Evaluator<'_, '_> {
    pub(super) fn project_atlas_group(
        &mut self,
        group: &Evaluated,
        source: &str,
        stage: &SurfaceStack,
    ) -> Result<Evaluated, ModelError> {
        self.project_group(
            group,
            &stage.name,
            true,
            |eval, leaf, (material, explicit)| {
                let mut value = eval.surface_geometry(leaf, source)?;
                if let Some(material) = material {
                    let Shape::Polygon(mesh, _) = &value.shape else {
                        unreachable!("surface mesh")
                    };
                    eval.ledger.charge_work(mesh.faces.len())?;
                    if explicit || mesh.faces.iter().all(|face| face.meta.material.0 == 0) {
                        let mesh = eval.edit_polygon(&mut value)?;
                        for face in &mut mesh.faces {
                            eval.control.check()?;
                            face.meta.material = material;
                        }
                    }
                }
                eval.add_surface_stage(&mut value, stage.clone(), None)?;
                value = eval.materialize_surface(&value, &stage.name)?;
                let inverse = invert_affine(&leaf.mat)?;
                if inverse != IDENTITY {
                    let mesh = eval.edit_polygon(&mut value)?;
                    eval.transform_polygon(mesh, &inverse)?;
                    value.bounds = mesh.aabb();
                }
                value.sockets = Arc::clone(&leaf.sockets);
                value.decal_cards = Arc::clone(&leaf.decal_cards);
                Ok(value)
            },
        )
    }

    pub(super) fn project_group(
        &mut self,
        group: &Evaluated,
        name: &str,
        bakes_material: bool,
        project: impl FnMut(
            &mut Self,
            &Evaluated,
            (Option<MaterialSlotId>, bool),
        ) -> Result<Evaluated, ModelError>,
    ) -> Result<Evaluated, ModelError> {
        let mut projection = GroupProjection {
            project,
            bakes_material,
            hit: false,
        };
        let value = projection.value(self, group, &IDENTITY, (None, false), 1)?;
        if !projection.hit {
            self.diagnostics.push(ModelDiagnostic {
                code: "model.decal_zero_hit".into(),
                severity: DiagnosticSeverity::Warning,
                message: format!("decal node {name:?} painted zero texels across the group. Check face selection, projection bounds and opacity"),
                node: Some(name.to_owned()),
            });
            return Ok(group.clone());
        }
        Ok(value.expect("projected group"))
    }
}

struct GroupProjection<F> {
    project: F,
    bakes_material: bool,
    hit: bool,
}

impl<F> GroupProjection<F> {
    fn value<'a, 'control>(
        &mut self,
        eval: &mut Evaluator<'a, 'control>,
        value: &Evaluated,
        parent: &Mat4D,
        material: (Option<MaterialSlotId>, bool),
        depth: usize,
    ) -> Result<Option<Evaluated>, ModelError>
    where
        F: FnMut(
            &mut Evaluator<'a, 'control>,
            &Evaluated,
            (Option<MaterialSlotId>, bool),
        ) -> Result<Evaluated, ModelError>,
    {
        eval.control.check()?;
        eval.ledger.check_depth(depth)?;
        let world = mul(parent, &value.mat);
        if let Shape::Group(children) = &value.shape {
            let children = self.placements(eval, children, &world, material, depth + 1)?;
            let mut result = value.clone();
            result.shape = Shape::Group(children.into());
            return Ok(Some(result));
        }
        if value.bounds.is_none() || matches!(value.shape, Shape::External(_)) {
            return Ok(None);
        }
        let mut leaf = value.clone();
        leaf.mat = world;
        let before = eval.diagnostics.len();
        let mut output = (self.project)(eval, &leaf, material)?;
        if eval.diagnostics.len() > before
            && eval
                .diagnostics
                .last()
                .is_some_and(|d| d.code == "model.decal_zero_hit")
        {
            eval.diagnostics.pop();
            return Ok(None);
        }
        output.mat = value.mat;
        self.hit = true;
        Ok(Some(output))
    }

    fn placements<'a, 'control>(
        &mut self,
        eval: &mut Evaluator<'a, 'control>,
        children: &[Placement],
        parent: &Mat4D,
        inherited: (Option<MaterialSlotId>, bool),
        depth: usize,
    ) -> Result<Vec<Placement>, ModelError>
    where
        F: FnMut(
            &mut Evaluator<'a, 'control>,
            &Evaluated,
            (Option<MaterialSlotId>, bool),
        ) -> Result<Evaluated, ModelError>,
    {
        eval.ledger.charge_instances(children.len())?;
        let mut output = buffer(children.len(), &mut eval.ledger)?;
        for child in children {
            eval.control.check()?;
            eval.ledger.charge_buffer(1, size_of::<Evaluated>())?;
            let frame = mul(parent, &child.mat);
            let material = child.material.or(inherited.0);
            let explicit = child.material.is_some() || (child.authored.is_none() && inherited.1);
            let value = self.value(
                eval,
                &child.value,
                &frame,
                (material, explicit && !child.baked_placement_material),
                depth,
            )?;
            let children = self.placements(
                eval,
                &child.children,
                &frame,
                (material, explicit),
                depth + 1,
            )?;
            let atlas = value.is_some()
                && self.bakes_material
                && !matches!(child.value.shape, Shape::Group(_));
            if let Some(name) = &child.name {
                eval.ledger.charge_memory(name.len())?;
            }
            eval.ledger.charge_memory(
                usize::from(child.mount.is_some()) * size_of::<Mount>()
                    + usize::from(child.legacy_mate.is_some()) * size_of::<MatingPatch>(),
            )?;
            output.push(Placement {
                value: value.map_or_else(|| Arc::clone(&child.value), Arc::new),
                mat: child.mat,
                authored: child.authored,
                name: child.name.clone(),
                material: child.material,
                baked_placement_material: child.baked_placement_material || atlas,
                children,
                pivot: child.pivot,
                mount: child.mount.clone(),
                legacy_mate: child.legacy_mate.clone(),
                skin: child.skin.clone(),
                morph_weights: child.morph_weights.clone(),
                link: child.link.clone(),
                bounds: child.bounds,
            });
        }
        Ok(output)
    }
}
