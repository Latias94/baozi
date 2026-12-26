use std::fmt;
use std::marker::PhantomData;

use baozi_eval::preview::{
    PreviewClipPlane, PreviewConfig, PreviewError, PreviewInspection, PreviewLayout, PreviewMode,
    PreviewView, VisualDiffMode,
};
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize};

use super::{RevisionTarget, VerifySpec};
use crate::{
    DeliverySpec, ExportSpec, MaterializeSpec, RenderShading, SessionError, error::invalid,
};

mod render_style;

/// Color and surface mode for a recipe preview.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RenderMode {
    /// Neutral shaded clay material.
    #[default]
    Clay,
    /// Surface normals as RGB.
    Normals,
    /// Visible triangle boundaries.
    Wireframe,
    /// Meshlet colors.
    Meshlets,
    /// Material base color with optional textures.
    Albedo,
    /// Studio lighting and physically based materials (`shaded`, also accepted as `pbr`).
    #[serde(alias = "pbr")]
    Shaded,
    /// Shaded preview with an explicit lighting style, encoded in `RenderSpec` as `shading`.
    #[serde(skip_deserializing)]
    ShadedWith(RenderShading),
    /// Physical contact and clearance.
    Contact,
    /// Deterministic flat colors identifying individual visible mesh occurrences.
    PartId,
    /// Per-panel linear grayscale depth on opaque black.
    Depth,
}

impl RenderMode {
    pub(crate) fn split_style(self) -> (Self, Option<RenderShading>) {
        match self {
            Self::ShadedWith(style) => (Self::Shaded, Some(style)),
            mode => (mode, None),
        }
    }
}

impl From<RenderMode> for PreviewMode {
    fn from(mode: RenderMode) -> Self {
        match mode {
            RenderMode::Clay => Self::Clay,
            RenderMode::Normals => Self::Normals,
            RenderMode::Wireframe => Self::Wireframe,
            RenderMode::Meshlets => Self::Meshlets,
            RenderMode::Albedo => Self::Albedo,
            RenderMode::Shaded | RenderMode::ShadedWith(_) => Self::Shaded,
            RenderMode::Contact => Self::Contact,
            RenderMode::PartId => Self::PartId,
            RenderMode::Depth => Self::Depth,
        }
    }
}

/// Orthographic view for a single-panel preview.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum RenderView {
    /// Front-right isometric view.
    Iso,
    /// Front.
    Front,
    /// Back.
    Back,
    /// Left.
    Left,
    /// Right.
    Right,
    /// Top.
    Top,
    /// Bottom.
    Bottom,
    /// Orbit in the scene's declared axes.
    #[serde(deserialize_with = "deserialize_orbit")]
    Orbit {
        /// Rotation from front toward right, in degrees within ±180°.
        azimuth_deg: f64,
        /// Angle above the horizontal plane, in degrees within ±90°.
        elevation_deg: f64,
    },
}

impl TryFrom<RenderView> for PreviewView {
    type Error = PreviewError;

    fn try_from(value: RenderView) -> Result<Self, Self::Error> {
        Ok(match value {
            RenderView::Iso => Self::Iso,
            RenderView::Front => Self::Front,
            RenderView::Back => Self::Back,
            RenderView::Left => Self::Left,
            RenderView::Right => Self::Right,
            RenderView::Top => Self::Top,
            RenderView::Bottom => Self::Bottom,
            RenderView::Orbit {
                azimuth_deg,
                elevation_deg,
            } => return Self::orbit_deg(azimuth_deg, elevation_deg),
        })
    }
}

fn deserialize_orbit<'de, D: Deserializer<'de>>(de: D) -> Result<(f64, f64), D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct OrbitAngles {
        azimuth_deg: f64,
        elevation_deg: f64,
    }

    let angles: OrbitAngles = deserialize_object(de)?;
    Ok((angles.azimuth_deg, angles.elevation_deg))
}

/// World-space section plane retaining `dot(point_m, unit_normal) <= offset_m`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RenderClipPlane {
    /// Finite nonzero normal. The renderer normalizes it before clipping.
    pub normal: [f64; 3],
    /// Signed distance from the world origin along the unit normal, in meters.
    pub offset_m: f64,
}

impl<'de> Deserialize<'de> for RenderClipPlane {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct PlaneFields {
            normal: [f64; 3],
            offset_m: f64,
        }

        let PlaneFields { normal, offset_m } = deserialize_object(de)?;
        Ok(Self { normal, offset_m })
    }
}

fn deserialize_object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    de: D,
) -> Result<T, D::Error> {
    struct Object<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("an object with named fields")
        }

        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    de.deserialize_map(Object(PhantomData))
}

/// PNG preview output at the request's selected pose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderSpec {
    /// Logical PNG filename.
    pub filename: String,
    /// Surface rendering mode.
    #[serde(flatten, with = "render_style")]
    pub mode: RenderMode,
    /// If present, render one panel instead of four.
    #[serde(default)]
    pub view: Option<RenderView>,
    /// Optional square image size in pixels.
    #[serde(default)]
    pub size: Option<u32>,
    /// Optional override for drawing the reference ground grid (`None` uses the layout default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_grid: Option<bool>,
    /// Optional override for drawing view overlays and labels (`None` uses the layout default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_overlay: Option<bool>,
    /// Enable depth-buffer ambient occlusion in supported modes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssao: Option<bool>,
    /// Draw a metric scale bar and model dimensions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_dimensions: Option<bool>,
    /// Draw the VLM HUD with dimensions, rulers, and contact guides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vlm_hud: Option<bool>,
    /// Enable world-space studio environment lighting in shaded mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub studio_ibl: Option<bool>,
    /// Frame an occurrence by its exact visible label, with other parts as context.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_part: Option<String>,
    /// Context opacity in `[0, 1]` when focusing. Defaults to `0.18`.
    #[serde(
        default,
        deserialize_with = "deserialize_ghost_alpha",
        skip_serializing_if = "Option::is_none"
    )]
    pub ghost_alpha: Option<f64>,
    /// Clip against a world-space section plane, leaving the cut open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_plane: Option<RenderClipPlane>,
}

impl RenderSpec {
    pub(crate) fn preview_config(&self) -> Result<PreviewConfig, PreviewError> {
        let mut config = match self.view {
            Some(view) => PreviewConfig::single(view.try_into()?),
            None => PreviewConfig::default().with_layout(PreviewLayout::Quad),
        };
        if let Some(size) = self.size {
            config.width = size;
            config.height = size;
        }
        if let Some(show_grid) = self.show_grid {
            config.show_grid = show_grid;
        }
        if let Some(show_overlay) = self.show_overlay {
            config.show_overlay = show_overlay;
        }
        config.ssao = self.ssao.unwrap_or_default();
        config.show_dimensions = self.show_dimensions.unwrap_or_default();
        config.show_vlm_hud = self.vlm_hud.unwrap_or_default();
        config.studio_ibl = self.studio_ibl.unwrap_or_default();
        let (mode, shading) = self.mode.split_style();
        config.mode = mode.into();
        if let Some(shading) = shading {
            config.shading_style = shading.into();
        }
        Ok(config)
    }

    pub(crate) fn preview_inspection(&self) -> PreviewInspection {
        let mut inspection = PreviewInspection::default();
        inspection.focus_part.clone_from(&self.focus_part);
        if let Some(alpha) = self.ghost_alpha {
            inspection.ghost_alpha = alpha as f32;
        }
        inspection.clip_plane = self.clip_plane.map(|plane| PreviewClipPlane {
            normal: plane.normal,
            offset_m: plane.offset_m,
        });
        inspection
    }

    pub(crate) fn visual_diff_mode(&self) -> Result<VisualDiffMode, SessionError> {
        if self.show_grid.is_some() || self.show_overlay.is_some() {
            return Err(invalid(
                "visual comparison does not support show_grid or show_overlay",
            ));
        }
        if self.ssao == Some(true) || self.show_dimensions == Some(true) {
            return Err(invalid(
                "visual comparison cannot enable ssao or show_dimensions",
            ));
        }
        if self.vlm_hud == Some(true) {
            return Err(invalid("visual comparison cannot enable vlm_hud"));
        }
        if self.studio_ibl.is_some() {
            return Err(invalid("visual comparison does not support studio_ibl"));
        }
        if matches!(self.view, Some(RenderView::Orbit { .. })) {
            return Err(invalid("visual comparison does not support an orbit view"));
        }
        if self.focus_part.is_some() || self.ghost_alpha.is_some() || self.clip_plane.is_some() {
            return Err(invalid(
                "visual comparison does not support focus_part, ghost_alpha, or clip_plane",
            ));
        }
        match self.mode {
            RenderMode::Clay => Ok(VisualDiffMode::Clay),
            RenderMode::Normals => Ok(VisualDiffMode::Normals),
            RenderMode::Albedo => Ok(VisualDiffMode::Albedo),
            _ => Err(invalid(
                "visual comparison mode must be clay, normals, or albedo",
            )),
        }
    }
}

fn deserialize_ghost_alpha<'de, D: Deserializer<'de>>(de: D) -> Result<Option<f64>, D::Error> {
    let alpha = Option::deserialize(de)?;
    validate_ghost_alpha(alpha).map_err(serde::de::Error::custom)?;
    Ok(alpha)
}

fn validate_ghost_alpha(alpha: Option<f64>) -> Result<(), SessionError> {
    if alpha.is_some_and(|value| !(0.0..=1.0).contains(&value)) {
        return Err(invalid("ghost_alpha must be in [0, 1]"));
    }
    Ok(())
}

/// An image comparison against another committed revision.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisualDiffSpec {
    /// Baseline to render at the same pose request as the candidate.
    pub against: RevisionTarget,
    /// Mode, view, dimensions and filename for the difference PNG.
    #[serde(deserialize_with = "visual_render")]
    pub render: RenderSpec,
}

fn visual_render<'de, D: Deserializer<'de>>(de: D) -> Result<RenderSpec, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct VisualDiffRender {
        filename: String,
        #[serde(default)]
        mode: RenderMode,
        view: Option<RenderView>,
        size: Option<u32>,
        ssao: Option<bool>,
        show_dimensions: Option<bool>,
        vlm_hud: Option<bool>,
    }

    let wire: VisualDiffRender = deserialize_object(de)?;
    let render = RenderSpec {
        filename: wire.filename,
        mode: wire.mode,
        view: wire.view,
        size: wire.size,
        show_grid: None,
        show_overlay: None,
        ssao: wire.ssao,
        show_dimensions: wire.show_dimensions,
        vlm_hud: wire.vlm_hud,
        studio_ibl: None,
        focus_part: None,
        ghost_alpha: None,
        clip_plane: None,
    };
    render
        .visual_diff_mode()
        .map_err(serde::de::Error::custom)?;
    Ok(render)
}

pub(crate) fn validate_render_outputs(
    renders: &[RenderSpec],
    visual_diff: Option<&VisualDiffSpec>,
) -> Result<(), SessionError> {
    if let Some(diff) = visual_diff {
        diff.render.visual_diff_mode()?;
    }
    for render in renders {
        validate_ghost_alpha(render.ghost_alpha)?;
    }
    Ok(())
}

/// Encoding of an expanded recipe or template checkout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CheckoutRecipeFormat {
    /// Canonical recipe JSON or a JSON envelope containing the template and overrides.
    #[default]
    Json,
    /// Text in the `bzi 1` recipe language.
    Bzi,
}

impl CheckoutRecipeFormat {
    /// Returns whether this is the default JSON encoding.
    pub const fn is_json(&self) -> bool {
        matches!(self, Self::Json)
    }
}

/// A deliverable containing the expanded recipe or its template and overrides.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckoutRecipeSpec {
    /// Logical filename for the recipe checkout.
    pub filename: String,
    /// Check out the original template and override map.
    #[serde(default)]
    pub template: bool,
    /// Optional companion filename for the asset lock manifest.
    #[serde(default)]
    pub asset_lock_filename: Option<String>,
    /// Output encoding, independent of the filename extension.
    #[serde(default, skip_serializing_if = "CheckoutRecipeFormat::is_json")]
    pub format: CheckoutRecipeFormat,
}

/// Output plan shared by verified edits and standalone builds.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct BuildOutputs {
    /// Delivery conditioning to apply before auditing and rendering.
    pub delivery: DeliverySpec,
    /// PNG previews to create.
    pub renders: Vec<RenderSpec>,
    /// Encoded scene exports and companion files to create.
    pub exports: Vec<ExportSpec>,
    /// Optional image comparison against another committed revision.
    pub visual_diff: Option<VisualDiffSpec>,
    /// Optional authored or expanded recipe checkout.
    pub checkout_recipe: Option<CheckoutRecipeSpec>,
}

impl BuildOutputs {
    pub(crate) fn has_artifacts(&self) -> bool {
        !self.renders.is_empty()
            || !self.exports.is_empty()
            || self.visual_diff.is_some()
            || self.checkout_recipe.is_some()
    }
}

/// Whether to prepare new outputs or deliver retained artifacts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum BuildAction {
    /// Compile and build without mutating history.
    #[default]
    Build,
    /// Deliver selected existing artifacts without rebuilding.
    Materialize,
}

/// Non-history build or artifact delivery request.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct BuildRequest {
    /// Select between generating and delivering artifacts.
    pub action: BuildAction,
    /// Recipe or commit from which to build or obtain artifacts.
    pub revision: RevisionTarget,
    /// Optional full lint before publishing pins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lint: Option<VerifySpec>,
    /// Pose for previews when lint is omitted.
    #[serde(skip_serializing_if = "is_rest")]
    pub pose: super::PoseRequest,
    /// Delivery conditioning profile.
    #[serde(skip_serializing_if = "is_default_delivery")]
    pub delivery: DeliverySpec,
    /// PNG preview requests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub renders: Vec<RenderSpec>,
    /// Scene export requests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exports: Vec<ExportSpec>,
    /// Optional requested visual comparison.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visual_diff: Option<VisualDiffSpec>,
    /// Optional recipe checkout output. A checkout with a destination and no other build work
    /// reports the written files in `materialization` without pinning a copy in the store.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout_recipe: Option<CheckoutRecipeSpec>,
    /// Optional external destination for the generated or selected artifacts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub materialize: Option<MaterializeSpec>,
    /// Explicit handles to deliver for a materialize action, from this generation.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artifact_ids: Vec<String>,
}

impl BuildRequest {
    pub(crate) fn validate_shape(&self) -> Result<(), SessionError> {
        match self.action {
            BuildAction::Materialize => {
                if self.lint.is_some()
                    || self.has_build_outputs()
                    || !is_rest(&self.pose)
                    || !is_default_delivery(&self.delivery)
                {
                    return Err(invalid(
                        "materialize uses retained artifacts and cannot build outputs",
                    ));
                }
                if self.materialize.is_none() {
                    return Err(invalid("materialize requires an output directory"));
                }
            }
            BuildAction::Build => {
                validate_render_outputs(&self.renders, self.visual_diff.as_ref())?;
                if !self.artifact_ids.is_empty() {
                    return Err(invalid("artifact_ids require action materialize"));
                }
                if self.materialize.is_some() && !self.has_build_outputs() {
                    return Err(invalid(
                        "materialization requires at least one build output",
                    ));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn into_outputs(self) -> BuildOutputs {
        BuildOutputs {
            delivery: self.delivery,
            renders: self.renders,
            exports: self.exports,
            visual_diff: self.visual_diff,
            checkout_recipe: self.checkout_recipe,
        }
    }

    pub(crate) fn has_build_outputs(&self) -> bool {
        !self.renders.is_empty()
            || !self.exports.is_empty()
            || self.visual_diff.is_some()
            || self.checkout_recipe.is_some()
    }

    pub(crate) fn persist_outputs(&self) -> bool {
        self.has_build_outputs()
            || self.materialize.is_some()
            || self.action == BuildAction::Materialize
    }
}

fn is_rest(pose: &super::PoseRequest) -> bool {
    matches!(pose, super::PoseRequest::Rest {})
}

fn is_default_delivery(delivery: &DeliverySpec) -> bool {
    *delivery == DeliverySpec::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_render_spec_round_trips_and_dispatches() {
        let json = r#"{"filename":"depth.png","mode":"depth","view":"front","size":96}"#;
        let render: RenderSpec = serde_json::from_str(json).unwrap();
        assert_eq!(render.mode, RenderMode::Depth);
        assert_eq!(serde_json::to_string(&render).unwrap(), json);
        assert_eq!(render.preview_config().unwrap().mode, PreviewMode::Depth);
        assert!(render.visual_diff_mode().is_err());
        assert_eq!(RenderMode::default(), RenderMode::Clay);
    }
}
