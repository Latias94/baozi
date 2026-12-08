use std::sync::Arc;

use baozi_core::{
    AlphaMode, BlendMode, Material, PbrMetallicRoughness, TextureBinding, TextureRole,
};

use super::{
    Decal, Evaluated, Evaluator, ResolvedProjection, Shape, buffer, invalid, surface_name,
};
use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::{DiagnosticSeverity, ModelDiagnostic, ModelError};
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, invert_affine, mul};
use crate::ops::decal::card::{CARD_ALPHA_CUTOFF, DecalCard, PlacedDecalCard};
use crate::recipe::NodeDef;
use crate::recipe::surface::MAX_BAKE_RESOLUTION;

impl Evaluated {
    pub(in crate::compile) fn rebase_decal_cards(
        &self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Arc<[PlacedDecalCard]>, ModelError> {
        if self.decal_cards.is_empty() || self.mat == IDENTITY {
            return Ok(Arc::clone(&self.decal_cards));
        }
        let mut cards = buffer(self.decal_cards.len(), ledger)?;
        for card in self.decal_cards.iter() {
            control.check()?;
            cards.push(PlacedDecalCard {
                card: Arc::clone(&card.card),
                to_local: mul(&self.mat, &card.to_local),
            });
        }
        Ok(cards.into())
    }
}

impl Evaluator<'_, '_> {
    pub(super) fn eval_decal_card(
        &mut self,
        op: &NodeDef,
        name: &str,
        lift: f64,
        projector: &ResolvedProjection,
    ) -> Result<Evaluated, ModelError> {
        let NodeDef::ProjectDecal {
            source, resolution, ..
        } = op
        else {
            unreachable!("mesh card dispatch");
        };
        if !(64..=MAX_BAKE_RESOLUTION).contains(resolution) {
            return Err(invalid(format!(
                "mesh_card resolution must be in 64..={MAX_BAKE_RESOLUTION}"
            )));
        }
        let input = self.eval(source)?;
        if matches!(input.shape, Shape::Group(_)) {
            self.project_group(&input, name, false, |eval, leaf, _| {
                eval.project_card(leaf, op, name, lift, projector)
            })
        } else {
            self.project_card(&input, op, name, lift, projector)
        }
    }

    fn project_card(
        &mut self,
        input: &Evaluated,
        op: &NodeDef,
        name: &str,
        lift: f64,
        projector: &ResolvedProjection,
    ) -> Result<Evaluated, ModelError> {
        let NodeDef::ProjectDecal {
            source,
            resolution,
            face_selector,
            pattern,
            lift_m,
            ..
        } = op
        else {
            unreachable!("mesh card dispatch");
        };
        let (mesh, _) = self.modifier_geometry(input, None)?;
        let mut value = input.clone();
        let image = pattern
            .image_ref()
            .map(|reference| self.assets.image(reference, &mut self.ledger, self.control))
            .transpose()?;
        let decal = Decal::new(
            &projector.projection,
            pattern,
            (*resolution, image),
            &mut self.ledger,
            self.control,
        )?;
        let faces = face_selector.select_with_origin_filtered(
            &mesh,
            Some(source),
            projector.facing.as_ref(),
            &mut self.ledger,
            self.control,
        )?;
        let mut selected = buffer(mesh.faces.len(), &mut self.ledger)?;
        selected.resize(mesh.faces.len(), false);
        for face in faces {
            selected[face.0 as usize] = true;
        }
        let filtered = decal.has_filtered_alpha();
        let lift = if filtered && lift_m.is_none() {
            // Resolve coplanar default lifts in recipe order for alpha-blended cards.
            lift + 0.00001 * value.decal_cards.len() as f64
        } else {
            lift
        };
        let mut triangles =
            decal.clip_card(&mesh, &selected, lift, &mut self.ledger, self.control)?;
        if triangles.is_empty() {
            decal.discard(&mut self.ledger);
            self.card_diagnostic(
                name,
                "model.decal_zero_hit",
                "painted zero mesh-card texels. Check face selection and projection bounds",
            );
            return Ok(value);
        }
        let raster = decal.card_pixels(*resolution, &mut self.ledger, self.control)?;
        let glyph_height = decal.card_glyph_height(raster.content[1]);
        decal.discard(&mut self.ledger);
        let cutoff = if filtered { 1 } else { 128 };
        if !raster.hits_ink(&triangles, cutoff, &mut self.ledger, self.control)? {
            raster.pixels.discard(&mut self.ledger);
            self.card_diagnostic(name, "model.decal_zero_hit", "painted zero mesh-card texels. Check projection coverage and pattern opacity or increase the card resolution");
            return Ok(value);
        }
        if let Some(height) = glyph_height.filter(|height| *height < 6.0) {
            self.card_diagnostic(
                name,
                "model.decal_glyph_too_small",
                &format!("has a glyph height of {height:.1} px on the mesh card (minimum 6 px)"),
            );
        }

        raster.scale_uvs(&mut triangles, &mut self.ledger, self.control)?;
        let texture_name = surface_name(name, ".mesh_card", &mut self.ledger)?;
        let texture = self.generated_textures.register(
            &mut self.scene,
            raster.pixels,
            texture_name,
            &mut self.ledger,
            self.control,
        )?;
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
            metallic: 0.0,
            roughness: 0.65,
            ..Default::default()
        });
        material.name = Some(surface_name(name, ".ink", &mut self.ledger)?);
        material.alpha_mode = if filtered {
            AlphaMode::Blend(BlendMode::Alpha)
        } else {
            AlphaMode::Mask {
                cutoff: CARD_ALPHA_CUTOFF,
            }
        };
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        self.ledger
            .charge_memory(size_of::<Material>() + size_of::<TextureBinding>())?;
        let slot =
            MaterialSlotId(u32::try_from(self.scene.materials.len()).map_err(|_| overflow())?);
        self.scene.materials.push(material);

        let mut cards = buffer(value.decal_cards.len() + 1, &mut self.ledger)?;
        cards.extend(value.decal_cards.iter().cloned());
        self.ledger.charge_memory(size_of::<DecalCard>())?;
        cards.push(PlacedDecalCard {
            card: Arc::new(DecalCard {
                triangles,
                name: surface_name(name, ".mesh_card", &mut self.ledger)?,
                material: slot,
            }),
            to_local: invert_affine(&value.mat)?,
        });
        value.decal_cards = cards.into();
        Ok(value)
    }

    fn card_diagnostic(&mut self, name: &str, code: &str, detail: &str) {
        self.diagnostics.push(ModelDiagnostic {
            code: code.into(),
            severity: DiagnosticSeverity::Warning,
            message: format!("decal node {name:?} {detail}"),
            node: Some(name.to_owned()),
        });
    }
}
