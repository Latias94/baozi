use baozi_eval::preview::{PreviewConfig, PreviewLayout, PreviewMode, PreviewView};
use serde::{Deserialize, Serialize};

use super::{RevisionTarget, VerifySpec};
use crate::{DeliverySpec, ExportSpec, MaterializeSpec};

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
        config.mode = self.mode.into();
        config
    }
}

/// An image comparison against another committed revision.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisualDiffSpec {
    /// Baseline to render at the same pose request as the candidate.
    pub against: RevisionTarget,
    /// Mode, view, dimensions and filename for the difference PNG.
    pub render: RenderSpec,
}

/// A deliverable containing the expanded recipe or its template and overrides.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckoutRecipeSpec {
    /// Logical filename for the recipe JSON.
    pub filename: String,
    /// Check out the original template and override map.
    #[serde(default)]
    pub template: bool,
    /// Optional companion filename for the asset lock manifest.
    #[serde(default)]
    pub asset_lock_filename: Option<String>,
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
    pub lint: Option<VerifySpec>,
    /// Pose for previews when lint is omitted.
    pub pose: super::PoseRequest,
    /// Delivery conditioning profile.
    pub delivery: DeliverySpec,
    /// PNG preview requests.
    pub renders: Vec<RenderSpec>,
    /// Scene export requests.
    pub exports: Vec<ExportSpec>,
    /// Optional requested visual comparison.
    pub visual_diff: Option<VisualDiffSpec>,
    /// Optional recipe checkout output.
    pub checkout_recipe: Option<CheckoutRecipeSpec>,
    /// Optional external destination for the generated or selected artifacts.
    pub materialize: Option<MaterializeSpec>,
    /// Explicit handles to deliver for a materialize action, from this generation.
    pub artifact_ids: Vec<String>,
}

impl BuildRequest {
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
