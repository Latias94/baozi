use std::collections::BTreeMap;
use std::sync::Arc;

use super::{Evaluated, Evaluator, Placement, Shape, union_bounds};
use crate::budget::{ModelLedger, product};
use crate::csg::{BooleanOp, CsgControl, CsgEngineKind, ManifoldSolid};
use crate::error::{DiagnosticSeverity, ModelDiagnostic, ModelError};
use crate::material::MaterialSlotId;
use crate::math::{
    IDENTITY, Mat4D, Vec3D, add, cross, det3, dot, invert_affine, mul, mul_scalar, position_key,
    sub,
};
use crate::mesh::{FaceId, VolumeSum};
use crate::recipe::NodeDef;

const DISCONNECTED_ISLANDS: &str = "geometry.disconnected_solid_islands";

impl Evaluator<'_, '_> {
    pub(super) fn evaluate_boolean(
        &mut self,
        [left_name, right_name]: [&str; 2],
        [left, right]: [&Evaluated; 2],
        op: BooleanOp,
        engine: CsgEngineKind,
        name: &str,
    ) -> Result<Evaluated, ModelError> {
        let mut cutter = self.boolean_operand(right, engine)?;
        cutter.stamp_origin(right_name, &mut self.ledger, self.control)?;
        if let Shape::Group(children) = &left.shape
            && matches!(op, BooleanOp::Difference | BooleanOp::Intersection)
        {
            let mut cut = GroupCut {
                cutter: &cutter,
                source: left_name,
                op,
                engine,
                volumes: [VolumeSum::default(), VolumeSum::default()],
            };
            let children = cut.placements(self, children, &left.mat, 1)?;
            if op == BooleanOp::Difference {
                self.warn_air_cut(name, cut.volumes.map(|sum| sum.total));
            }
            return Ok(Evaluated {
                bounds: union_bounds(children.iter().filter_map(|c| c.bounds)),
                shape: Shape::Group(children.into()),
                ..left.clone()
            });
        }
        let mut target = self.boolean_operand(left, engine)?;
        target.stamp_origin(left_name, &mut self.ledger, self.control)?;
        if op == BooleanOp::Difference {
            self.inherit_tool_material(&target, &mut cutter)?;
        }
        let solid = target.boolean(&cutter, op, engine, &mut self.ledger, self.control)?;
        if op != BooleanOp::Union || !self.is_union_fold_step(name) {
            self.diagnose_boolean(name, &target, &solid, op)?;
        }
        let bounds = solid.bounds();
        Ok(Evaluated::new(Shape::Solid(Arc::new(solid)), bounds))
    }

    pub(super) fn suppress_cutter_island_warnings(&mut self) -> Result<(), ModelError> {
        let recipe = self.recipe;
        let is_union_warning = |diagnostic: &ModelDiagnostic| {
            diagnostic.code == DISCONNECTED_ISLANDS
                && diagnostic.node.as_deref().is_some_and(|name| {
                    matches!(
                        recipe.defs.get(name),
                        Some(NodeDef::Boolean {
                            op: BooleanOp::Union,
                            ..
                        })
                    )
                })
        };
        if !self.diagnostics.iter().any(is_union_warning) {
            return Ok(());
        }
        // Reachability from the roots accounts for uses that arrived after a memoized cut.
        let before = self.ledger.usage().memory_bytes;
        let positive = super::graph::positive_uses(recipe, &mut self.ledger, self.control)?;
        self.diagnostics.retain(|diagnostic| {
            !is_union_warning(diagnostic)
                || diagnostic
                    .node
                    .as_deref()
                    .is_some_and(|name| positive.contains(name))
        });
        drop(positive);
        self.ledger
            .release_memory(self.ledger.usage().memory_bytes - before);
        Ok(())
    }

    fn is_union_fold_step(&self, name: &str) -> bool {
        // The text front end names left-fold steps using one definition site and
        // a consecutive step index. The last step can use the authored destination.
        let Some((prefix, step)) = name.rsplit_once("_bool_") else {
            return false;
        };
        let Some((owner, _)) = prefix.split_once('.') else {
            return false;
        };
        let Some(site) = prefix
            .rsplit('.')
            .next()
            .and_then(|site| site.strip_prefix("__d"))
        else {
            return false;
        };
        if site.parse::<usize>().is_err() {
            return false;
        }
        let Some(next) = step
            .parse::<usize>()
            .ok()
            .and_then(|step| step.checked_add(1))
        else {
            return false;
        };
        let continues = |key: &str| matches!(self.recipe.defs.get(key), Some(NodeDef::Boolean { op: BooleanOp::Union, left, .. }) if left == name);
        continues(owner) || continues(&format!("{prefix}_bool_{next}"))
    }

    pub(super) fn inherit_tool_material(
        &mut self,
        target: &ManifoldSolid,
        tool: &mut ManifoldSolid,
    ) -> Result<(), ModelError> {
        if target.is_empty() || tool.is_empty() {
            return Ok(());
        }
        let tool_slots = self.solid_slots(tool)?;
        if !tool_slots.contains_key(&MaterialSlotId(0)) {
            return Ok(());
        }
        let target_slots = self.solid_slots(target)?;
        let mut painted = target_slots.keys().copied().filter(|slot| slot.0 != 0);
        let Some(mut material) = painted.next() else {
            return Ok(());
        };
        if painted.next().is_some() || target_slots.contains_key(&MaterialSlotId(0)) {
            // Use surviving area, as the Boolean's provenance may retain deleted faces.
            let surface = target.to_poly_mesh(&IDENTITY, &mut self.ledger, self.control)?;
            let mut areas = BTreeMap::<MaterialSlotId, VolumeSum>::new();
            for (i, face) in surface.faces.iter().enumerate() {
                self.control.check()?;
                if face.meta.material.0 != 0 {
                    self.ledger.charge_work(face.corners.len())?;
                    let area = surface.face_area(FaceId(i as u32))?;
                    areas.entry(face.meta.material).or_default().add(area);
                }
            }
            let Some(best) = areas.into_iter().max_by(|(a, area_a), (b, area_b)| {
                area_a.total.total_cmp(&area_b.total).then_with(|| b.cmp(a))
            }) else {
                return Ok(());
            };
            material = best.0;
        }
        if tool_slots.len() == 1 {
            tool.apply_material_override(material);
        } else {
            let mut surface = tool.to_poly_mesh(&IDENTITY, &mut self.ledger, self.control)?;
            self.ledger.charge_work(surface.faces.len())?;
            for face in &mut surface.faces {
                self.control.check()?;
                if face.meta.material.0 == 0 {
                    face.meta.material = material;
                }
            }
            *tool = ManifoldSolid::from_mesh(
                &surface,
                &IDENTITY,
                None,
                &mut self.ledger,
                self.control,
            )?;
        }
        Ok(())
    }

    fn solid_slots(
        &mut self,
        solid: &ManifoldSolid,
    ) -> Result<BTreeMap<MaterialSlotId, ()>, ModelError> {
        let mut slots = BTreeMap::new();
        for run in solid.provenance().runs.values() {
            self.control.check()?;
            let mut record = |slot| -> Result<(), ModelError> {
                self.ledger
                    .charge_work(1 + slots.len().max(1).ilog2() as usize)?;
                if let std::collections::btree_map::Entry::Vacant(entry) = slots.entry(slot) {
                    self.ledger
                        .charge_memory(size_of::<MaterialSlotId>() + 32)?;
                    entry.insert(());
                }
                Ok(())
            };
            if let Some(slot) = run.material_override {
                record(slot)?;
            } else {
                for triangle in &run.leaf.triangles {
                    self.control.check()?;
                    record(triangle.meta.material)?;
                }
            }
        }
        Ok(slots)
    }

    pub(super) fn diagnose_boolean(
        &mut self,
        name: &str,
        target: &ManifoldSolid,
        result: &ManifoldSolid,
        op: BooleanOp,
    ) -> Result<(), ModelError> {
        let (after, centers) = islands(result, &mut self.ledger, self.control)?;
        if op == BooleanOp::Difference {
            let before = volume(target, &mut self.ledger, self.control)?;
            self.warn_air_cut(name, [before, after]);
        }
        if centers.len() >= 2 {
            self.geometry_warning(
                name,
                DISCONNECTED_ISLANDS,
                format!(
                    "boolean result has {} disconnected solid islands (centers: {centers:.6?})",
                    centers.len()
                ),
            );
        }
        Ok(())
    }

    fn warn_air_cut(&mut self, name: &str, [before, after]: [f64; 2]) {
        if (after - before).abs() <= 1e-12 * before.max(1e-9) {
            self.geometry_warning(
                name,
                "geometry.noop_boolean_cut",
                format!("boolean cut removed no measurable volume (before: {before:.12e} m³, after: {after:.12e} m³)"),
            );
        }
    }

    pub(super) fn geometry_warning(&mut self, name: &str, code: &str, message: String) {
        self.diagnostics.push(ModelDiagnostic {
            code: code.into(),
            severity: DiagnosticSeverity::Warning,
            message,
            node: Some(name.into()),
        });
    }
}

struct GroupCut<'a> {
    cutter: &'a ManifoldSolid,
    source: &'a str,
    op: BooleanOp,
    engine: CsgEngineKind,
    volumes: [VolumeSum; 2],
}

impl GroupCut<'_> {
    fn placements(
        &mut self,
        eval: &mut Evaluator<'_, '_>,
        placements: &[Placement],
        parent: &Mat4D,
        depth: usize,
    ) -> Result<Vec<Placement>, ModelError> {
        if placements.is_empty() {
            return Ok(Vec::new());
        }
        eval.ledger.check_depth(depth)?;
        eval.ledger.charge_instances(placements.len())?;
        eval.ledger.charge_buffer(
            placements.len(),
            size_of::<Placement>() + size_of::<Evaluated>(),
        )?;
        let mut kept = Vec::with_capacity(placements.len());
        for placement in placements {
            eval.control.check()?;
            let matrix = mul(parent, &placement.mat);
            let mut value = placement.value.as_ref().clone();
            let source_world = mul(&matrix, &value.mat);
            let children = self.placements(eval, &placement.children, &matrix, depth + 1)?;
            let (shape, bounds) = match &value.shape {
                Shape::Group(children) => {
                    let children = self.placements(eval, children, &source_world, depth + 1)?;
                    let bounds = union_bounds(children.iter().filter_map(|c| c.bounds));
                    (Shape::Group(children.into()), bounds)
                }
                shape => self.leaf(eval, shape, &source_world)?,
            };
            let has_geometry = bounds.is_some();
            if !has_geometry && children.is_empty() {
                continue;
            }
            value.shape = shape;
            value.bounds = bounds;
            let bounds = union_bounds(
                value
                    .coarse_bounds()
                    .into_iter()
                    .chain(children.iter().filter_map(|c| c.bounds)),
            )
            .map(|b| b.transform(&placement.mat));
            kept.push(Placement {
                value: Arc::new(value),
                children,
                bounds,
                ..placement.clone()
            });
        }
        Ok(kept)
    }

    fn leaf(
        &mut self,
        eval: &mut Evaluator<'_, '_>,
        shape: &Shape,
        source_world: &Mat4D,
    ) -> Result<(Shape, Option<crate::socket::Aabb64>), ModelError> {
        let mut target = eval.place_solid(shape, &IDENTITY, None)?;
        if target.is_empty() {
            return Ok((Shape::Solid(Arc::new(target)), None));
        }
        target.stamp_origin(self.source, &mut eval.ledger, eval.control)?;
        let mut cutter = eval.place_solid(
            &Shape::Solid(Arc::new(self.cutter.clone())),
            &invert_affine(source_world)?,
            None,
        )?;
        if self.op == BooleanOp::Difference {
            eval.inherit_tool_material(&target, &mut cutter)?;
        }
        let cut = target.boolean(
            &cutter,
            self.op,
            self.engine,
            &mut eval.ledger,
            eval.control,
        )?;
        if self.op == BooleanOp::Difference {
            let scale = det3(source_world).abs();
            for (sum, solid) in self.volumes.iter_mut().zip([&target, &cut]) {
                sum.add(scale * volume(solid, &mut eval.ledger, eval.control)?);
            }
        }
        let bounds = cut.bounds();
        Ok((Shape::Solid(Arc::new(cut)), bounds))
    }
}

fn volume(
    solid: &ManifoldSolid,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<f64, ModelError> {
    let Some(bounds) = solid.bounds() else {
        return Ok(0.0);
    };
    let mut volume = VolumeSum::default();
    solid.visit_raw_triangles(&IDENTITY, ledger, control, |triangle| {
        volume.add(tetrahedron_volume(triangle, bounds.min));
    })?;
    Ok(volume.total)
}

fn islands(
    solid: &ManifoldSolid,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(f64, Vec<Vec3D>), ModelError> {
    let count = solid.geometry_counts().1;
    if count == 0 {
        return Ok((0.0, Vec::new()));
    }
    ledger.charge_buffer(count, size_of::<[Vec3D; 3]>() + size_of::<Island>())?;
    let mut triangles = Vec::with_capacity(count);
    solid.visit_raw_triangles(&IDENTITY, ledger, control, |triangle| {
        triangles.push(triangle)
    })?;
    let labels = super::components::labels(triangles.len(), ledger, control, |i| {
        triangles[i].into_iter().map(position_key)
    })?;
    let mut moments = BTreeMap::<usize, Island>::new();
    for (label, triangle) in labels.into_iter().zip(triangles) {
        control.check()?;
        ledger.charge_work(1 + count.ilog2() as usize)?;
        let island = moments.entry(label).or_insert_with(|| Island {
            origin: triangle[0],
            volume: VolumeSum::default(),
            weighted: [0.0; 3],
        });
        let volume = tetrahedron_volume(triangle, island.origin);
        island.volume.add(volume);
        let [a, b, c] = triangle.map(|p| sub(p, island.origin));
        island.weighted = add(island.weighted, mul_scalar(add(add(a, b), c), volume / 4.0));
    }
    ledger.charge_memory(product(moments.len(), size_of::<Vec3D>() + 32)?)?;
    let mut centers = Vec::new();
    let mut volume = VolumeSum::default();
    for island in moments.into_values() {
        let signed = island.volume.total;
        volume.add(signed);
        // Negative shells bound a void inside an exterior shell.
        if signed > 0.0 {
            centers.push(add(island.origin, island.weighted.map(|x| x / signed)));
        }
    }
    Ok((volume.total, centers))
}

struct Island {
    origin: Vec3D,
    volume: VolumeSum,
    weighted: Vec3D,
}

fn tetrahedron_volume([a, b, c]: [Vec3D; 3], origin: Vec3D) -> f64 {
    dot(sub(a, origin), cross(sub(b, origin), sub(c, origin))) / 6.0
}
