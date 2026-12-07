use baozi_eval::preview::{PreviewConfig, PreviewLayout, PreviewMode, PreviewView, VisualDiffMode};
use serde::{Deserialize, Deserializer, Serialize};

use super::{RevisionTarget, VerifySpec};
use crate::{DeliverySpec, ExportSpec, MaterializeSpec, SessionError, error::invalid};

/// Color and surface mode for a recipe preview.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
    /// Studio lighting and physically based materials.
    Shaded,
    /// Physical contact and clearance.
    Contact,
    /// Deterministic flat colors identifying individual visible mesh occurrences.
    PartId,
}

impl From<RenderMode> for PreviewMode {
    fn from(mode: RenderMode) -> Self {
        match mode {
            RenderMode::Clay => Self::Clay,
            RenderMode::Normals => Self::Normals,
            RenderMode::Wireframe => Self::Wireframe,
            RenderMode::Meshlets => Self::Meshlets,
            RenderMode::Albedo => Self::Albedo,
            RenderMode::Shaded => Self::Shaded,
            RenderMode::Contact => Self::Contact,
            RenderMode::PartId => Self::PartId,
        }
    }
}

/// Orthographic view for a single-panel preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
}

impl From<RenderView> for PreviewView {
    fn from(value: RenderView) -> Self {
        match value {
            RenderView::Iso => Self::Iso,
            RenderView::Front => Self::Front,
            RenderView::Back => Self::Back,
            RenderView::Left => Self::Left,
            RenderView::Right => Self::Right,
            RenderView::Top => Self::Top,
            RenderView::Bottom => Self::Bottom,
        }
    }
}

/// PNG preview output at the request's selected pose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderSpec {
    /// Logical PNG filename.
    pub filename: String,
    /// Surface rendering mode.
    #[serde(default)]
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
}

impl RenderSpec {
    pub(crate) fn preview_config(&self) -> PreviewConfig {
        let mut config = match self.view {
            Some(view) => PreviewConfig::single(view.into()),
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
        config.mode = self.mode.into();
        config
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
    let render = RenderSpec::deserialize(de)?;
    render
        .visual_diff_mode()
        .map_err(serde::de::Error::custom)?;
    Ok(render)
}

/// Encoding of an expanded recipe or template checkout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
pub struct BuildRequest {
    /// Select between generating and delivering artifacts.
    pub action: BuildAction,
    /// Recipe or commit from which to build or obtain artifacts.
    pub revision: RevisionTarget,
    /// Optional full lint and verification pass before publishing pins.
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
    /// Optional recipe checkout output.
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
                if let Some(diff) = &self.visual_diff {
                    diff.render.visual_diff_mode()?;
                }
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
