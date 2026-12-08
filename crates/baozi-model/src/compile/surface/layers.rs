use super::compose::{Style, validate_roughness};
use super::{Decal, ModelError, SurfaceBaker, SurfaceStack};
use crate::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{DiagnosticSeverity, ModelDiagnostic};
use crate::mesh::PolyMesh;
use crate::ops::surface_atlas::{SurfaceColor, SurfaceTriangle, Texel, buffer};
use crate::recipe::{DecalPattern, NodeDef, Recipe};
use crate::texture::external::BuildAssets;
use baozi_core::AlphaMode;

pub(super) struct Layers<'a> {
    ordered: Vec<Layer<'a>>,
    pub(super) bake: bool,
    pub(super) selected: Vec<bool>,
    pub(super) priorities: Vec<f64>,
    resolution: u32,
    authored_resolution: u32,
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
        stages: &[&'a SurfaceStack],
        (mesh, triangles): (&PolyMesh, &[SurfaceTriangle]),
        (resolution, authored_resolution): (u32, u32),
        assets: &mut BuildAssets<'_>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let mut ordered = buffer(stages.len(), ledger)?;
        let mut priorities = buffer(mesh.faces.len(), ledger)?;
        priorities.resize(mesh.faces.len(), 1.0);
        let mut selected = buffer(mesh.faces.len(), ledger)?;
        selected.resize(mesh.faces.len(), false);
        let mut bake = false;
        for stage in stages {
            control.check()?;
            let (name, definition) = recipe
                .defs
                .get_key_value(&stage.name)
                .expect("surface definition");
            let Some(layer) = Layer::prepare(
                (name, definition, stage),
                mesh,
                triangles,
                assets,
                ledger,
                control,
            )
            .map_err(|error| error.at_definition(name))?
            else {
                continue;
            };
            if let (Style::Decal { decal, .. }, Some(faces)) = (&layer.style, &layer.selected) {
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
            authored_resolution,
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
                .apply(
                    (texel, to, self.resolution),
                    color,
                    ink_material,
                    ledger,
                    control,
                )
                .map_err(|error| error.at_definition(layer.name))?
            {
                layer.hits += 1;
                if let Style::Decal { decal, .. } = &layer.style
                    && layer.last_measured_triangle != Some(texel.triangle)
                {
                    layer.last_measured_triangle = Some(texel.triangle);
                    // Measure the draft layout at the authored pixel scale.
                    if let Some(height) = decal.glyph_height_pixels(to, self.authored_resolution) {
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

    pub(super) fn finish(self, diagnostics: &mut Vec<ModelDiagnostic>, ledger: &mut ModelLedger) {
        self.diagnose(diagnostics);
        for layer in self.ordered {
            if let Style::Decal { decal, .. } = layer.style {
                decal.discard(ledger);
            }
        }
    }

    fn diagnose(&self, diagnostics: &mut Vec<ModelDiagnostic>) {
        const MIN_GLYPH_HEIGHT: f64 = 6.0;
        for layer in &self.ordered {
            let Style::Decal { pattern, .. } = &layer.style else {
                continue;
            };
            let (code, detail) = if layer.hits == 0 {
                (
                    "model.decal_zero_hit",
                    "painted zero texels. Check the face selector, projection bounds and opacity or increase the atlas resolution".to_owned(),
                )
            } else if let Some(height) = layer
                .glyph_height
                .filter(|height| *height < MIN_GLYPH_HEIGHT)
            {
                (
                    "model.decal_glyph_too_small",
                    format!(
                        "has a glyph height of {height:.1} px at the authored atlas resolution (minimum {MIN_GLYPH_HEIGHT} px). Enlarge the label or raise its atlas resolution"
                    ),
                )
            } else {
                continue;
            };
            let name = layer.name;
            let pattern = describe_pattern(pattern);
            diagnostics.push(ModelDiagnostic {
                code: code.into(),
                severity: DiagnosticSeverity::Warning,
                message: format!("decal node {name:?} ({pattern}) {detail}"),
                node: Some(name.to_owned()),
            });
        }
    }
}

fn describe_pattern(pattern: &DecalPattern) -> String {
    const MAX_SNIPPET_CHARS: usize = 32;
    let (kind, text) = match pattern {
        DecalPattern::Text { text, .. } => ("text", text),
        DecalPattern::Badge { text, .. } => ("badge", text),
        DecalPattern::CautionStripes { .. } => return "caution_stripes".into(),
        DecalPattern::RadialDial { .. } => return "radial_dial".into(),
        DecalPattern::Polyline { .. } => return "polyline".into(),
        DecalPattern::Sketch { .. } => return "sketch".into(),
        DecalPattern::Image { .. } => return "image".into(),
        DecalPattern::Svg { .. } => return "svg".into(),
    };
    if let Some((end, _)) = text.char_indices().nth(MAX_SNIPPET_CHARS) {
        let snippet = format!("{}…", &text[..end]);
        format!("{kind} {snippet:?}")
    } else {
        format!("{kind} {text:?}")
    }
}

impl<'a> Layer<'a> {
    fn prepare(
        (name, definition, stage): (&'a str, &'a NodeDef, &'a SurfaceStack),
        mesh: &PolyMesh,
        triangles: &[SurfaceTriangle],
        assets: &mut BuildAssets<'_>,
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
                pattern,
                ..
            } => {
                let projector = stage.projector.as_ref().expect("resolved decal projection");
                let image = pattern
                    .image_ref()
                    .map(|reference| assets.image(reference, ledger, control))
                    .transpose()?;
                let decal = Decal::new(
                    &projector.projection,
                    pattern,
                    (stage.resolution, image),
                    ledger,
                    control,
                )?;
                let faces = face_selector.select_with_origin_filtered(
                    mesh,
                    Some(source),
                    projector.facing.as_ref(),
                    ledger,
                    control,
                )?;
                let mut selected = buffer(mesh.faces.len(), ledger)?;
                selected.resize(mesh.faces.len(), false);
                for face in faces {
                    control.check()?;
                    selected[face.0 as usize] = true;
                }
                (Style::Decal { decal, pattern }, Some(selected))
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
