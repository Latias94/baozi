use std::sync::Arc;

use super::evaluate::polygon_arc;
use super::{Evaluated, Evaluator};
use crate::error::{ModelError, ModelErrorKind};
use crate::ops::auto_uv::{auto_uv, existing_islands};
use crate::ops::bake_surface::SurfaceBaker;
use crate::ops::decal::Decal;
use crate::ops::surface_atlas::{Atlas, RasterMaps, buffer, delivered_triangles, interpolate_uv};
use crate::recipe::NodeDef;
use crate::recipe::surface::{MAX_BAKE_RESOLUTION, default_chart_angle};

mod compose;
mod materials;

use compose::{Style, validate_roughness};
use materials::{Palette, Rebind, rebind};

impl Evaluator<'_, '_> {
    pub(super) fn eval_surface(
        &mut self,
        op: &NodeDef,
        name: &str,
    ) -> Result<Evaluated, ModelError> {
        let (source, resolution, gutter_px) = match op {
            NodeDef::AutoUv {
                source,
                angle_threshold_deg,
                resolution,
                gutter_px,
            } => {
                let (mesh, sockets) = self.modifier_input(source, None)?;
                let mut value = Evaluated {
                    sockets,
                    ..polygon_arc(mesh)
                };
                let mesh = self.edit_polygon(&mut value)?;
                auto_uv(
                    mesh,
                    *angle_threshold_deg,
                    *resolution,
                    *gutter_px,
                    &mut self.ledger,
                    self.control,
                )?;
                return Ok(value);
            }
            NodeDef::BakeSurfaceMaps {
                source,
                resolution,
                gutter_px,
                ..
            }
            | NodeDef::ProjectDecal {
                source,
                resolution,
                gutter_px,
                ..
            } => (source, *resolution, *gutter_px),
            _ => unreachable!("surface operator dispatch"),
        };
        if !(64..=MAX_BAKE_RESOLUTION).contains(&resolution) {
            return Err(invalid(format!(
                "surface texture resolution must be in 64..={MAX_BAKE_RESOLUTION}"
            )));
        }
        if resolution > self.ledger.budget().max_texture_dimension {
            return Err(ModelError::new(
                ModelErrorKind::BudgetExceeded,
                "surface texture resolution exceeds the texture dimension limit",
            ));
        }
        if gutter_px >= resolution.div_ceil(2) {
            return Err(invalid("surface texture gutter leaves no atlas interior"));
        }
        let (original, sockets) = self.modifier_input(source, None)?;
        let old = delivered_triangles(&original, &mut self.ledger, self.control)?;
        let (style, selected) = match op {
            NodeDef::BakeSurfaceMaps {
                edge_wear,
                cavity_ao,
                micro_roughness_noise,
                ..
            } => {
                if let Some(noise) = micro_roughness_noise {
                    validate_roughness(noise)?;
                }
                let baker = SurfaceBaker::new(
                    &original,
                    &old,
                    edge_wear.as_ref(),
                    cavity_ao.as_ref(),
                    &mut self.ledger,
                    self.control,
                )?;
                (
                    Style::Bake {
                        baker,
                        wear: *edge_wear,
                        ao: *cavity_ao,
                        noise: *micro_roughness_noise,
                    },
                    None,
                )
            }
            NodeDef::ProjectDecal {
                face_selector,
                projection,
                pattern,
                ..
            } => {
                let decal = Decal::new(projection, pattern, &mut self.ledger, self.control)?;
                let faces = face_selector.select_with_origin(
                    &original,
                    Some(source),
                    &mut self.ledger,
                    self.control,
                )?;
                if faces.is_empty() {
                    return Ok(Evaluated {
                        sockets,
                        ..polygon_arc(original)
                    });
                }
                let mut selected = buffer(original.faces.len(), &mut self.ledger)?;
                selected.resize(original.faces.len(), false);
                for face in faces {
                    self.control.check()?;
                    selected[face.0 as usize] = true;
                }
                (Style::Decal(decal), Some(selected))
            }
            _ => unreachable!("surface baker dispatch"),
        };
        // Bilinear mip 2 sampling reaches one four-pixel texel away. The base
        // texel centers extend another 1.5 pixels, plus a possible partial block
        // at the end of a non-power-of-two axis. Bound the diagonal reach.
        let mip_reach =
            (std::f64::consts::SQRT_2 * (5.5 + f64::from(resolution % 4))).ceil() as u32;
        let minimum_gap = gutter_px + mip_reach;
        let mut islands = existing_islands(
            &original,
            resolution,
            gutter_px,
            minimum_gap,
            &mut self.ledger,
            self.control,
        )?;
        let unwrapped = islands.is_none();
        let bake = selected.is_none();
        let mut value = Evaluated {
            sockets,
            ..polygon_arc(Arc::clone(&original))
        };
        let mesh = self.edit_polygon(&mut value)?;

        // Capture sampled bindings by the original material slot before changing UV0.
        let palette = Palette::new(
            &self.scene,
            &self.generated_textures,
            &old,
            bake,
            unwrapped,
            &mut self.ledger,
            self.control,
        )?;
        let mut maps = RasterMaps::new(
            resolution,
            palette.needs_orm(),
            &mut self.ledger,
            self.control,
        )?;
        let new;
        let delivered = if unwrapped {
            islands = Some(auto_uv(
                mesh,
                default_chart_angle(),
                resolution,
                gutter_px.max(minimum_gap.div_ceil(2)),
                &mut self.ledger,
                self.control,
            )?);
            new = delivered_triangles(mesh, &mut self.ledger, self.control)?;
            self.ledger.charge_work(new.len())?;
            if old.len() != new.len() {
                return Err(invalid("UV unwrapping changed delivered triangle count"));
            }
            for (a, b) in old.iter().zip(&new) {
                self.control.check()?;
                if a.positions != b.positions || a.material != b.material {
                    return Err(invalid("UV unwrapping changed delivered triangle order"));
                }
            }
            &new
        } else {
            &old
        };
        let mut painted = buffer(mesh.faces.len(), &mut self.ledger)?;
        painted.resize(mesh.faces.len(), bake);
        let atlas = Atlas {
            triangles: delivered,
            islands: islands.as_deref().expect("validated or unwrapped atlas"),
            resolution,
            gutter_px,
        };
        let control = self.control;
        maps.render(atlas, &mut self.ledger, control, |texel, ledger| {
            let from = &old[texel.triangle];
            let to = &delivered[texel.triangle];
            let uv = interpolate_uv(from.uv0, texel.weights);
            let mut color = palette.sample(from.material, uv, ledger)?;
            if selected.as_ref().is_none_or(|s| s[from.face])
                && style.apply(&texel, to, &mut color, ledger, control)?
            {
                painted[to.face] = true;
            }
            Ok(color)
        })?;
        if !bake && !painted.contains(&true) {
            return Ok(Evaluated {
                sockets: value.sockets,
                ..polygon_arc(original)
            });
        }
        let mut needs_orm = buffer(self.scene.materials.len(), &mut self.ledger)?;
        needs_orm.resize(self.scene.materials.len(), false);
        for (face, affected) in mesh.faces.iter().zip(&mut painted) {
            self.control.check()?;
            let use_orm = palette.material_orm(face.meta.material);
            needs_orm[face.meta.material.0 as usize] = use_orm;
            *affected |= unwrapped && (use_orm || palette.material_has_base(face.meta.material));
        }
        drop(palette);
        let base = self.generated_textures.register(
            &mut self.scene,
            maps.base,
            surface_name(name, ".base_color", &mut self.ledger)?,
            &mut self.ledger,
            self.control,
        )?;
        let orm = maps
            .orm
            .map(|pixels| {
                self.generated_textures.register(
                    &mut self.scene,
                    pixels,
                    surface_name(name, ".orm", &mut self.ledger)?,
                    &mut self.ledger,
                    self.control,
                )
            })
            .transpose()?;
        rebind(
            mesh,
            &mut self.scene,
            Rebind {
                base,
                orm,
                painted: &painted,
                needs_orm: &needs_orm,
            },
            &mut self.ledger,
            self.control,
        )?;
        Ok(value)
    }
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
