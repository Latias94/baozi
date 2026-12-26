use baozi_eval::preview::{
    PreviewConfig, PreviewInspection, PreviewLayout, PreviewView, SectionPlane, ShadingStyle,
};
use serde::{Deserialize, Serialize};

use crate::{
    ClipSelector, PoseRequest, RenderMode, RenderView, RevisionTarget, SessionError, error::invalid,
};

/// Panel arrangement for a session preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum RenderQueryLayout {
    /// Isometric and three orthographic panels.
    Quad,
    /// Four orthographic panels.
    #[serde(alias = "ortho_quad")]
    OrthoQuad,
    /// One selected view, isometric by default.
    Single,
}

/// Lighting style for lit surfaces in a shaded render query.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RenderShading {
    /// Metallic-roughness shading.
    #[default]
    Pbr,
    /// Banded cel shading.
    Toon,
    /// Camera-space ceramic shading.
    Matcap,
}

impl RenderShading {
    pub(crate) const NAMES: &'static [&'static str] = &["pbr", "toon", "matcap"];
}

impl From<RenderShading> for ShadingStyle {
    fn from(shading: RenderShading) -> Self {
        match shading {
            RenderShading::Pbr => Self::Pbr,
            RenderShading::Toon => Self::Toon,
            RenderShading::Matcap => Self::Matcap,
        }
    }
}

/// Read-only rendering options for a committed session revision.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(remote = "Self", default, deny_unknown_fields)]
#[non_exhaustive]
pub struct RenderQuery {
    /// Revision to render. Defaults to the current head.
    pub revision: RevisionTarget,
    /// Surface rendering mode. Defaults to shaded when `shading` is supplied, otherwise clay.
    pub mode: Option<RenderMode>,
    /// Lighting style for shaded previews. Defaults to PBR.
    pub shading: Option<RenderShading>,
    /// Animation sample time in seconds. Defaults to the authored pose.
    pub pose_at: Option<f64>,
    /// Clip name or zero-based index when sampling. Use `name:` for a numeric name.
    pub clip: Option<String>,
    /// Panel arrangement. Defaults to single when `view` is supplied, quad otherwise.
    pub layout: Option<RenderQueryLayout>,
    /// View for the single layout. Accepts named and orbit views.
    pub view: Option<RenderView>,
    /// Square PNG edge in pixels, from 2 to 2048.
    pub size: Option<u32>,
    /// Draw metric rulers and scene dimensions.
    pub vlm_hud: bool,
    /// Capped section plane in CLI syntax, for example `+z=12.5mm`.
    pub section_plane: Option<String>,
    /// Visible occurrence to frame with other parts as context.
    pub focus_part: Option<String>,
    /// Context opacity in `[0, 1]`, defaulting to `0.18`.
    pub ghost_alpha: Option<f64>,
    /// Enable depth-buffer ambient occlusion.
    pub ssao: bool,
    /// Hide the ground grid.
    pub no_grid: bool,
    /// Hide view overlays and labels.
    pub no_overlay: bool,
}

// Keep the typed shorthand out of the query wire format, including nested requests.
impl Serialize for RenderQuery {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if matches!(self.mode, Some(RenderMode::ShadedWith(_))) {
            let (mode, shading) = self
                .resolve_render_style()
                .map_err(serde::ser::Error::custom)?;
            let canonical = Self {
                mode: Some(mode),
                shading: Some(shading),
                ..self.clone()
            };
            return Self::serialize(&canonical, serializer);
        }
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for RenderQuery {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::deserialize(deserializer)
    }
}

impl RenderQuery {
    pub(crate) fn pose_request(&self) -> Result<PoseRequest, SessionError> {
        use baozi_eval::ClipSelector as EvalClip;

        let Some(time_seconds) = self.pose_at else {
            return if self.clip.is_none() {
                Ok(PoseRequest::default())
            } else {
                Err(invalid("clip requires pose_at"))
            };
        };
        if !time_seconds.is_finite() {
            return Err(invalid("pose_at must be finite"));
        }
        let clip = self
            .clip
            .as_deref()
            .map(EvalClip::parse_cli_arg)
            .transpose()
            .map_err(invalid)?
            .unwrap_or_default();
        let clip = match clip {
            EvalClip::DefaultFirst => ClipSelector::DefaultFirst,
            EvalClip::Index(index) => ClipSelector::Index(index),
            EvalClip::Name(name) => ClipSelector::Name(name),
            _ => return Err(invalid("unsupported clip selector")),
        };
        Ok(PoseRequest::AtTime { time_seconds, clip })
    }

    pub(crate) fn resolve_render_style(&self) -> Result<(RenderMode, RenderShading), SessionError> {
        let (mode, embedded) = self
            .mode
            .unwrap_or(if self.shading.is_some() {
                RenderMode::Shaded
            } else {
                RenderMode::Clay
            })
            .split_style();
        if embedded.zip(self.shading).is_some_and(|(a, b)| a != b) {
            return Err(invalid("conflicting render mode and shading"));
        }
        Ok((mode, embedded.or(self.shading).unwrap_or_default()))
    }

    pub(crate) fn preview_options(
        &self,
    ) -> Result<(PreviewConfig, PreviewInspection), SessionError> {
        use RenderQueryLayout::{OrthoQuad, Quad, Single};
        let mut config = match (self.layout, self.view) {
            (Some(Quad | OrthoQuad), Some(_)) => {
                return Err(invalid("view requires layout single"));
            }
            (Some(Single) | None, Some(view)) => {
                PreviewConfig::single(view.try_into().map_err(invalid)?)
            }
            (Some(Single), None) => PreviewConfig::single(PreviewView::Iso),
            (Some(OrthoQuad), None) => {
                PreviewConfig::default().with_layout(PreviewLayout::OrthoQuad)
            }
            _ => PreviewConfig::default().with_layout(PreviewLayout::Quad),
        };
        if let Some(size) = self.size {
            if !(2..=2048).contains(&size) {
                return Err(invalid("size must be in [2, 2048]"));
            }
            config.width = size;
            config.height = size;
        }
        let (mode, shading) = self.resolve_render_style()?;
        config.mode = mode.into();
        config.shading_style = shading.into();
        config.show_vlm_hud = self.vlm_hud;
        config.ssao = self.ssao;
        config.show_grid &= !self.no_grid;
        config.show_overlay &= !self.no_overlay;
        let mut inspection = PreviewInspection::default();
        inspection.focus_part.clone_from(&self.focus_part);
        if let Some(alpha) = self.ghost_alpha {
            if !(0.0..=1.0).contains(&alpha) {
                return Err(invalid("ghost_alpha must be in [0, 1]"));
            }
            inspection.ghost_alpha = alpha as f32;
        }
        inspection.section_plane = self
            .section_plane
            .as_deref()
            .map(str::parse::<SectionPlane>)
            .transpose()
            .map_err(invalid)?;
        Ok((config, inspection))
    }
}
