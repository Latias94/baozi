use std::sync::Arc;

use super::evaluate::polygon_arc;
use super::{Evaluated, Evaluator, Shape};
use crate::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::lower::quantize_and_heal_f32_if_needed;
use crate::material::{OriginSet, TagId};
use crate::mesh::PolyMesh;
use crate::ops::auto_uv::{auto_uv_weighted, dilation_px, existing_islands};
use crate::ops::bake_surface::SurfaceBaker;
use crate::ops::decal::Decal;
use crate::ops::surface_atlas::{Atlas, RasterMaps, buffer, delivered_triangles, interpolate_uv};
use crate::recipe::surface::{MAX_BAKE_RESOLUTION, default_chart_angle, default_gutter};
use crate::recipe::{DecalMode, NodeDef};

mod card;
mod compose;
mod group;
mod layers;
mod live;
mod materials;
mod projection;

use layers::Layers;
pub(super) use live::retain_live_atlases;
pub(super) use materials::disambiguate_material_names;
use materials::{Palette, Rebind, rebind};
use projection::ResolvedProjection;

#[derive(Clone)]
pub(super) struct SurfaceStack {
    previous: Option<Arc<Self>>,
    name: String,
    projector: Option<ResolvedProjection>,
    resolution: u32,
    authored_resolution: u32,
    gutter_px: u32,
    angle: Option<f64>,
    has_layers: bool,
    sample_packed: bool,
    len: usize,
}

impl SurfaceStack {
    fn stages(&self, ledger: &mut ModelLedger) -> Result<Vec<&Self>, ModelError> {
        let mut stages = buffer(self.len, ledger)?;
        stages.extend(std::iter::successors(Some(self), |stack| {
            stack.previous.as_deref()
        }));
        stages.reverse();
        Ok(stages)
    }
}

impl Evaluator<'_, '_> {
    pub(super) fn eval_surface(
        &mut self,
        op: &NodeDef,
        name: &str,
    ) -> Result<Evaluated, ModelError> {
        let projector = if let NodeDef::ProjectDecal { mode, lift_m, .. } = op {
            let lift = lift_m.unwrap_or(0.00005);
            if !(lift > 0.0 && lift <= 0.01) {
                return Err(invalid(
                    "decal lift_m must be finite and in (0, 0.01] meters",
                ));
            }
            let projection = self.resolve_projection(op)?;
            if *mode == DecalMode::MeshCard {
                return self.eval_decal_card(op, name, lift, &projection);
            }
            Some(projection)
        } else {
            None
        };
        let (source, resolution, authored_resolution, gutter_px, angle) = match op {
            NodeDef::AutoUv {
                source,
                angle_threshold_deg,
                resolution,
                gutter_px,
                draft_from_resolution,
            } => {
                if !(0.0..=180.0).contains(angle_threshold_deg) {
                    return Err(invalid(
                        "auto_uv angle_threshold_deg must be within 0..=180",
                    ));
                }
                (
                    source,
                    *resolution,
                    draft_from_resolution.unwrap_or(*resolution),
                    Some(*gutter_px),
                    Some(*angle_threshold_deg),
                )
            }
            NodeDef::BakeSurfaceMaps {
                source,
                resolution,
                gutter_px,
                draft_from_resolution,
                ..
            }
            | NodeDef::ProjectDecal {
                source,
                resolution,
                gutter_px,
                draft_from_resolution,
                ..
            } => (
                source,
                *resolution,
                draft_from_resolution.unwrap_or(*resolution),
                *gutter_px,
                None,
            ),
            _ => unreachable!("surface operator dispatch"),
        };
        if angle.is_none() && !(64..=MAX_BAKE_RESOLUTION).contains(&resolution) {
            return Err(invalid(format!(
                "surface texture resolution must be in 64..={MAX_BAKE_RESOLUTION}"
            )));
        }
        self.ledger
            .check_texture_dimensions(resolution, resolution)?;
        if gutter_px.is_some_and(|gutter| gutter >= resolution.div_ceil(2)) {
            return Err(invalid("surface gutter_px leaves no atlas interior"));
        }

        let input = self.eval_deferred(source)?;
        let stage = SurfaceStack {
            previous: None,
            name: name.to_owned(),
            projector,
            resolution,
            authored_resolution,
            gutter_px: gutter_px.unwrap_or_else(default_gutter),
            angle,
            has_layers: angle.is_none(),
            sample_packed: angle.is_some(),
            len: 1,
        };
        if stage.projector.is_some() && matches!(input.shape, Shape::Group(_)) {
            return self.project_atlas_group(&input, source, &stage);
        }
        let mut value = if input.surface.is_some() {
            input.as_ref().clone()
        } else {
            self.surface_geometry(&input, source)?
        };
        self.add_surface_stage(&mut value, stage, gutter_px)?;
        Ok(value)
    }

    fn surface_geometry(
        &mut self,
        input: &Evaluated,
        source: &str,
    ) -> Result<Evaluated, ModelError> {
        let (mesh, sockets) = self.modifier_geometry(input, None)?;
        let decal_cards = input.rebase_decal_cards(&mut self.ledger, self.control)?;
        self.with_surface_origins(
            Evaluated {
                definition: input.definition.clone(),
                sockets,
                packed_uv: input.packed_uv,
                decal_cards,
                ..polygon_arc(mesh)
            },
            source,
        )
    }

    fn add_surface_stage(
        &mut self,
        value: &mut Evaluated,
        mut stage: SurfaceStack,
        gutter_px: Option<u32>,
    ) -> Result<(), ModelError> {
        if let Some(previous) = value.surface.take() {
            stage.resolution = stage.resolution.max(previous.resolution);
            stage.authored_resolution = stage.authored_resolution.max(previous.authored_resolution);
            stage.gutter_px = Some(previous.gutter_px)
                .max(gutter_px)
                .expect("inherited gutter");
            stage.has_layers |= previous.has_layers;
            stage.sample_packed = previous.sample_packed;
            stage.angle = stage.angle.or(previous.angle);
            stage.len += previous.len;
            stage.previous = Some(previous);
        }
        stage.authored_resolution = stage.authored_resolution.max(stage.resolution);
        self.ledger.charge_memory(size_of::<SurfaceStack>())?;
        self.ledger.charge_memory(stage.name.len())?;
        value.surface = Some(Arc::new(stage));
        Ok(())
    }

    pub(super) fn materialize_surface(
        &mut self,
        pending: &Evaluated,
        name: &str,
    ) -> Result<Evaluated, ModelError> {
        let stack = pending.surface.as_ref().expect("pending surface stack");
        let Shape::Polygon(original, _) = &pending.shape else {
            unreachable!("surface stack requires a polygon mesh")
        };
        let mut value = pending.clone();
        value.surface = None;
        if original.edges().len().saturating_mul(2) == original.half_edges().len()
            && let Some(healed) =
                quantize_and_heal_f32_if_needed(original, &mut self.ledger, self.control)?
        {
            let repaired = polygon_arc(Arc::new(healed));
            value.shape = repaired.shape;
            value.bounds = repaired.bounds;
        }
        let resolution = stack.resolution;
        let gutter_px = stack.gutter_px;
        let explicit_uv = stack.angle.is_some();
        if !stack.has_layers {
            let mesh = self.edit_polygon(&mut value)?;
            auto_uv_weighted(
                mesh,
                stack.angle.unwrap_or_else(default_chart_angle),
                resolution,
                gutter_px,
                None,
                &mut self.ledger,
                self.control,
            )?;
            value.packed_uv = true;
            return Ok(value);
        }
        if !(64..=MAX_BAKE_RESOLUTION).contains(&resolution) {
            return Err(invalid(format!(
                "surface texture resolution must be in 64..={MAX_BAKE_RESOLUTION}"
            )));
        }
        let Shape::Polygon(original, _) = &value.shape else {
            unreachable!("surface repair emits a polygon mesh")
        };
        let old = delivered_triangles(original, &mut self.ledger, self.control)?;
        let mut layers = Layers::prepare(
            self.recipe,
            &stack.stages(&mut self.ledger)?,
            (original, &old),
            (stack.resolution, stack.authored_resolution),
            &mut self.assets,
            &mut self.ledger,
            self.control,
        )?;
        if !explicit_uv && !layers.bake && !layers.selected.contains(&true) {
            layers.finish(&mut self.diagnostics, &mut self.ledger);
            return Ok(value);
        }
        let mut islands = if explicit_uv {
            None
        } else {
            existing_islands(
                original,
                resolution,
                gutter_px,
                !pending.packed_uv,
                &mut self.ledger,
                self.control,
            )?
        };
        let changed_uv = islands.is_none();
        let reproject = changed_uv && !stack.sample_packed;
        let original_shape = (!explicit_uv).then(|| value.shape.clone());
        let mesh = self.edit_polygon(&mut value)?;
        let mut new = Vec::new();
        if changed_uv {
            islands = Some(auto_uv_weighted(
                mesh,
                stack.angle.unwrap_or_else(default_chart_angle),
                resolution,
                gutter_px,
                (!explicit_uv).then_some(layers.priorities.as_slice()),
                &mut self.ledger,
                self.control,
            )?);
            new = delivered_triangles(mesh, &mut self.ledger, self.control)?;
            self.ledger.charge_work(new.len())?;
            if old.len() != new.len() {
                return Err(invalid("UV unwrapping changed delivered triangle count"));
            }
            for (from, to) in old.iter().zip(&new) {
                self.control.check()?;
                if from.positions != to.positions || from.material != to.material {
                    return Err(invalid("UV unwrapping changed delivered triangle order"));
                }
            }
        }
        let delivered = if changed_uv { &new } else { &old };
        let mut active = buffer(mesh.faces.len(), &mut self.ledger)?;
        active.resize(mesh.faces.len(), false);
        let mut active_islands = buffer(delivered.len(), &mut self.ledger)?;
        active_islands.resize(delivered.len(), false);
        let islands = islands.as_deref().expect("validated or unwrapped atlas");
        for (from, to) in old.iter().zip(delivered) {
            self.control.check()?;
            active[to.face] |= layers.bake || reproject || layers.selected[from.face];
        }
        if !active.contains(&true) {
            layers.finish(&mut self.diagnostics, &mut self.ledger);
            return Ok(value);
        }
        // Shade adjacent faces sharing an island so dilation cannot smear a
        // selected face over an unselected part of a continuous UV chart.
        for (&island, triangle) in islands.iter().zip(delivered) {
            self.control.check()?;
            active_islands[island] |= active[triangle.face];
        }
        for (&island, triangle) in islands.iter().zip(delivered) {
            self.control.check()?;
            active[triangle.face] |= active_islands[island];
        }
        let has_decals = layers.has_decals();
        let palette = Palette::new(
            &self.scene,
            &self.generated_textures,
            if stack.sample_packed { delivered } else { &old },
            materials::Sampling {
                bake: layers.bake,
                reproject,
                implicit_rewrap: reproject && !explicit_uv,
                decal: has_decals,
                active_faces: (!reproject).then_some(active.as_slice()),
            },
            &mut self.ledger,
            self.control,
        )?;
        let mut maps = RasterMaps::new(
            resolution,
            palette.needs_orm(),
            &mut self.ledger,
            self.control,
        )?;
        let mut painted = buffer(mesh.faces.len(), &mut self.ledger)?;
        painted.resize(mesh.faces.len(), layers.bake);
        let atlas = Atlas {
            triangles: delivered,
            islands,
            resolution,
            dilation_px: dilation_px(resolution, gutter_px),
            active_faces: Some(&active),
        };
        let control = self.control;
        maps.render(atlas, &mut self.ledger, control, |texel, ledger| {
            let from = &old[texel.triangle];
            let to = &delivered[texel.triangle];
            let uv = interpolate_uv(
                if stack.sample_packed {
                    to.uv0
                } else {
                    from.uv0
                },
                texel.weights,
            );
            let mut color = palette.sample(from.material, uv, ledger)?;
            painted[to.face] |= layers.apply(
                &texel,
                (from, to),
                &mut color,
                palette.ink_material(from.material),
                ledger,
                control,
            )?;
            Ok(color)
        })?;
        let baked_surface = layers.bake;
        layers.finish(&mut self.diagnostics, &mut self.ledger);
        if !baked_surface && !painted.contains(&true) {
            maps.base.discard(&mut self.ledger);
            if let Some(orm) = maps.orm {
                orm.discard(&mut self.ledger);
            }
            if let Some(shape) = original_shape {
                value.shape = shape;
            }
            value.packed_uv |= explicit_uv;
            return Ok(value);
        }
        let mut needs_orm = buffer(self.scene.materials.len(), &mut self.ledger)?;
        needs_orm.resize(self.scene.materials.len(), false);
        for (face, affected) in mesh.faces.iter().zip(&mut painted) {
            self.control.check()?;
            if !reproject && !*affected {
                continue;
            }
            let use_orm = palette.material_orm(face.meta.material, *affected);
            needs_orm[face.meta.material.0 as usize] |= use_orm;
            *affected |= reproject && (use_orm || palette.material_has_base(face.meta.material));
        }
        drop(palette);
        let base = self.generated_textures.register(
            &mut self.scene,
            maps.base,
            surface_name(name, ".base_color", &mut self.ledger)?,
            &mut self.ledger,
            self.control,
        )?;
        let orm = match maps.orm {
            Some(pixels) if needs_orm.contains(&true) => Some(self.generated_textures.register(
                &mut self.scene,
                pixels,
                surface_name(name, ".orm", &mut self.ledger)?,
                &mut self.ledger,
                self.control,
            )?),
            Some(pixels) => {
                pixels.discard(&mut self.ledger);
                None
            }
            None => None,
        };
        let first_material = self.scene.materials.len();
        rebind(
            mesh,
            &mut self.scene,
            Rebind {
                base,
                orm,
                painted: &painted,
                needs_orm: &needs_orm,
                name_suffix: if has_decals { ".decal" } else { ".baked" },
            },
            &mut self.ledger,
            self.control,
        )?;
        let new_materials = first_material..self.scene.materials.len();
        self.ledger
            .charge_buffer(new_materials.len(), size_of::<usize>())?;
        self.generated_materials
            .try_reserve_exact(new_materials.len())
            .map_err(|_| crate::budget::overflow())?;
        self.generated_materials.extend(new_materials);
        value.packed_uv = true;
        Ok(value)
    }

    fn with_surface_origins(
        &mut self,
        mut value: Evaluated,
        source: &str,
    ) -> Result<Evaluated, ModelError> {
        let Shape::Polygon(mesh, _) = &value.shape else {
            unreachable!("surface operation emits a polygon")
        };
        self.ledger.charge_work(mesh.faces.len())?;
        for face in &mesh.faces {
            self.control.check()?;
            if face.meta.origins == OriginSet::Unassigned {
                let mesh = self.edit_polygon(&mut value)?;
                materialize_origins(mesh, source, &mut self.ledger, self.control)?;
                break;
            }
        }
        Ok(value)
    }
}

fn materialize_origins(
    mesh: &mut PolyMesh,
    source: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if mesh.origins.get(source).is_none() {
        ledger.charge_memory(128)?;
        ledger.charge_buffer(source.len(), 2)?;
    }
    let origin = mesh.origins.intern(source);
    ledger.charge_work(mesh.faces.len())?;
    for face in &mut mesh.faces {
        control.check()?;
        if face.meta.origins == OriginSet::Unassigned {
            let mut origins = buffer::<TagId>(1, ledger)?;
            origins.push(origin);
            face.meta.origins = OriginSet::Assigned(origins);
        }
    }
    Ok(())
}

fn surface_name(
    name: &str,
    suffix: &str,
    ledger: &mut crate::ModelLedger,
) -> Result<String, ModelError> {
    let bytes = name
        .len()
        .checked_add(suffix.len())
        .ok_or_else(crate::budget::overflow)?;
    ledger.charge_memory(bytes)?;
    let mut output = String::new();
    output
        .try_reserve_exact(bytes)
        .map_err(|e| ModelError::new(ModelErrorKind::BudgetExceeded, e.to_string()))?;
    output.push_str(name);
    output.push_str(suffix);
    Ok(output)
}

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::surface_atlas::{SurfaceColor, SurfaceTriangle};

    #[test]
    fn one_pixel_draft_gutter_keeps_adjacent_islands_separate() {
        const SIDE: u32 = 256;
        let triangle = |face, uv: [[f32; 2]; 3]| SurfaceTriangle {
            face,
            positions: [[0.0; 3]; 3],
            normal: [0.0, 0.0, 1.0],
            uv0: uv.map(|p| p.map(|x| x / SIDE as f32)),
            material: Default::default(),
        };
        // A geometric gap of over 9 pixels, with conservative texel centers
        // less than 8 pixels apart on the diagonal.
        let triangles = [
            triangle(0, [[80.01, 100.01], [80.05, 100.01], [80.01, 100.05]]),
            triangle(1, [[86.95, 105.99], [86.99, 105.95], [86.99, 105.99]]),
        ];
        for active in [[true, true], [true, false]] {
            let mut ledger = ModelLedger::new(&Default::default());
            let control = CsgControl::default();
            let mut maps = RasterMaps::new(SIDE, false, &mut ledger, control).unwrap();
            maps.render(
                Atlas {
                    triangles: &triangles,
                    islands: &[0, 1],
                    resolution: SIDE,
                    dilation_px: dilation_px(SIDE, 1),
                    active_faces: Some(&active),
                },
                &mut ledger,
                control,
                |texel, _| {
                    Ok(SurfaceColor {
                        base: [[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]][texel.triangle],
                        orm: [1.0; 3],
                    })
                },
            )
            .unwrap();
            let pixel = |x, y| maps.base.data[y * SIDE as usize + x];
            let red = [255, 0, 0, 255];
            let blue = [0, 0, 255, 255];
            assert_eq!(pixel(80, 100), red);
            assert_eq!(pixel(83, 102), red);
            if active[1] {
                assert_eq!(pixel(84, 103), blue);
                assert_eq!(pixel(86, 105), blue);
            } else {
                assert_eq!(pixel(84, 103), [0; 4]);
                assert_eq!(pixel(86, 105), [0; 4]);
            }
        }
    }
}
