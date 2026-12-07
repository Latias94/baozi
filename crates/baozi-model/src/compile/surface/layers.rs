use super::compose::{Style, validate_roughness};
use super::{Decal, ModelError, SurfaceBaker};
use crate::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{DiagnosticSeverity, ModelDiagnostic};
use crate::mesh::PolyMesh;
use crate::ops::surface_atlas::{SurfaceColor, SurfaceTriangle, Texel, buffer};
use crate::recipe::{NodeDef, Recipe};
use baozi_core::AlphaMode;

pub(super) struct Layers<'a> {
    ordered: Vec<Layer<'a>>,
    pub(super) bake: bool,
    pub(super) selected: Vec<bool>,
    pub(super) priorities: Vec<f64>,
    resolution: u32,
}

struct Layer<'a> {
    name: &'a str,
    style: Style<'a>,
    selected: Option<Vec<bool>>,
    hits: usize,
    glyph_height: Option<f64>,
    last_measured_triangle: Option<usize>,
}

impl<'a> Layers<'a> {
    pub(super) fn prepare(
        recipe: &'a Recipe,
        names: &[&str],
        mesh: &PolyMesh,
        (triangles, resolution): (&[SurfaceTriangle], u32),
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let mut ordered = buffer(names.len(), ledger)?;
        let mut priorities = buffer(mesh.faces.len(), ledger)?;
        priorities.resize(mesh.faces.len(), 1.0);
        let mut selected = buffer(mesh.faces.len(), ledger)?;
        selected.resize(mesh.faces.len(), false);
        let mut bake = false;
        for name in names {
            control.check()?;
            let (name, definition) = recipe
                .defs
                .get_key_value(*name)
                .expect("surface definition");
            let Some(layer) = Layer::prepare(name, definition, mesh, triangles, ledger, control)
                .map_err(|error| error.at_definition(name))?
            else {
                continue;
            };
            if let (Style::Decal(decal), Some(faces)) = (&layer.style, &layer.selected) {
                ledger.charge_work(triangles.len())?;
                for triangle in triangles {
                    control.check()?;
                    if faces[triangle.face] && decal.may_target(triangle) {
                        selected[triangle.face] = true;
                        priorities[triangle.face] = 4.0;
                    }
                }
            } else {
                bake = true;
            }
            ordered.push(layer);
        }
        Ok(Self {
            ordered,
            bake,
            selected,
            priorities,
            resolution,
        })
    }

    pub(super) fn has_decals(&self) -> bool {
        self.ordered.iter().any(|layer| layer.selected.is_some())
    }

    pub(super) fn apply(
        &mut self,
        texel: &Texel,
        (from, to): (&SurfaceTriangle, &SurfaceTriangle),
        color: &mut SurfaceColor,
        ink_material: (AlphaMode, bool),
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<bool, ModelError> {
        ledger.charge_bake_work(self.ordered.len())?;
        let mut painted = false;
        for layer in &mut self.ordered {
            if layer
                .selected
                .as_ref()
                .is_some_and(|faces| !faces[from.face])
            {
                continue;
            }
            if layer
                .style
                .apply(texel, to, color, ink_material, ledger, control)
                .map_err(|error| error.at_definition(layer.name))?
            {
                layer.hits += 1;
                if let Style::Decal(decal) = &layer.style
                    && layer.last_measured_triangle != Some(texel.triangle)
                {
                    layer.last_measured_triangle = Some(texel.triangle);
                    if let Some(height) = decal.glyph_height_pixels(to, self.resolution) {
                        layer.glyph_height =
                            Some(layer.glyph_height.map_or(height, |old| old.min(height)));
                    }
                }
                painted = true;
                color.base = color.base.map(|value| value.clamp(0.0, 1.0));
                color.orm = color.orm.map(|value| value.clamp(0.0, 1.0));
            }
        }
        Ok(painted)
    }

    pub(super) fn diagnose(&self, diagnostics: &mut Vec<ModelDiagnostic>) {
        for layer in &self.ordered {
            if layer.selected.is_none() {
                continue;
            }
            if layer.hits == 0 {
                diagnostics.push(ModelDiagnostic {
                    code: "model.decal_zero_hit".into(),
                    severity: DiagnosticSeverity::Warning,
                    message: "decal painted zero texels; check the face selector, projection bounds and opacity or increase the atlas resolution".into(),
                    node: Some(layer.name.to_owned()),
                });
            }
            if let Some(height) = layer.glyph_height.filter(|height| *height < 6.0) {
                diagnostics.push(ModelDiagnostic {
                    code: "model.decal_glyph_too_small".into(),
                    severity: DiagnosticSeverity::Warning,
                    message: format!("decal glyph height is {height:.1} px on the atlas (minimum 6 px); enlarge the label or raise its atlas resolution"),
                    node: Some(layer.name.to_owned()),
                });
            }
        }
    }
}

impl<'a> Layer<'a> {
    fn prepare(
        name: &'a str,
        definition: &'a NodeDef,
        mesh: &PolyMesh,
        triangles: &[SurfaceTriangle],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<Self>, ModelError> {
        let (style, selected) = match definition {
            NodeDef::AutoUv { .. } => return Ok(None),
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
                    mesh,
                    triangles,
                    edge_wear.as_ref(),
                    cavity_ao.as_ref(),
                    ledger,
                    control,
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
                source,
                face_selector,
                projection,
                pattern,
                ..
            } => {
                let decal = Decal::new(projection, pattern, ledger, control)?;
                let faces =
                    face_selector.select_with_origin(mesh, Some(source), ledger, control)?;
                let mut selected = buffer(mesh.faces.len(), ledger)?;
                selected.resize(mesh.faces.len(), false);
                for face in faces {
                    control.check()?;
                    selected[face.0 as usize] = true;
                }
                (Style::Decal(decal), Some(selected))
            }
            _ => unreachable!("surface layer dispatch"),
        };
        Ok(Some(Self {
            name,
            style,
            selected,
            hits: 0,
            glyph_height: None,
            last_measured_triangle: None,
        }))
    }
}
