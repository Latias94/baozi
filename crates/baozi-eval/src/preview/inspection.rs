use crate::occurrence::{LabelBudget, Labels};
use crate::{EvalError, checkpoint};

use super::budget::within;
use super::clip::ClipPlane;
use super::scene::SceneInput;
use super::{PreviewConfig, PreviewError, PreviewMode, memory_error};

const MAX_FOCUS_LABEL_EXCERPT_BYTES: usize = 64;

/// A world-space plane retaining the half-space `dot(point_m, unit_normal) <= offset_m`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewClipPlane {
    /// Finite nonzero normal. Its length does not affect the plane's offset.
    pub normal: [f64; 3],
    /// Signed distance from the world origin along the unit normal, in meters.
    pub offset_m: f64,
}

impl PreviewClipPlane {
    /// Creates a plane with a finite, nonzero normal and a finite offset in meters.
    pub fn new(normal: [f64; 3], offset_m: f64) -> Result<Self, PreviewError> {
        let plane = Self { normal, offset_m };
        plane.unit_normal()?;
        Ok(plane)
    }

    pub(super) fn unit_normal(self) -> Result<[f64; 3], PreviewError> {
        let scale = self.normal.into_iter().map(f64::abs).fold(0.0, f64::max);
        if scale == 0.0
            || !self.normal.into_iter().all(f64::is_finite)
            || !self.offset_m.is_finite()
        {
            return Err(PreviewError::InvalidConfig(
                "clip plane requires a finite nonzero normal and a finite offset_m".into(),
            ));
        }
        let normal = self.normal.map(|value| value / scale);
        let length = normal
            .into_iter()
            .map(|value| value * value)
            .sum::<f64>()
            .sqrt();
        Ok(normal.map(|value| value / length))
    }
}

/// Optional focus and section controls for a preview.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PreviewInspection {
    /// Exact label of a visible occurrence, matching the PartId legend and contact audit.
    pub focus_part: Option<String>,
    /// Opacity multiplier for surrounding occurrences. Defaults to 0.18 and must be in `[0, 1]`.
    /// PartId and Contact retain their ordinary depth-tested colors.
    pub ghost_alpha: f32,
    /// Plane to cut against, leaving the cut open.
    pub clip_plane: Option<PreviewClipPlane>,
}

impl Default for PreviewInspection {
    fn default() -> Self {
        Self {
            focus_part: None,
            ghost_alpha: 0.18,
            clip_plane: None,
        }
    }
}

impl PreviewInspection {
    /// Frames the panels around the visible occurrence with the given canonical label.
    #[must_use]
    pub fn with_focus_part(mut self, label: impl Into<String>) -> Self {
        self.focus_part = Some(label.into());
        self
    }

    /// Sets the opacity multiplier for context when focusing. Rendering validates the value.
    #[must_use]
    pub const fn with_ghost_alpha(mut self, value: f32) -> Self {
        self.ghost_alpha = value;
        self
    }

    /// Retains the half-space selected by the given world-space plane.
    #[must_use]
    pub const fn with_clip_plane(mut self, plane: PreviewClipPlane) -> Self {
        self.clip_plane = Some(plane);
        self
    }
}

#[derive(Default)]
pub(super) struct Inspection<'a> {
    focus_part: Option<&'a str>,
    ghost_alpha: f32,
    pub(super) clip_plane: Option<ClipPlane>,
}

impl<'a> Inspection<'a> {
    pub(super) fn new(options: &'a PreviewInspection, units: f64) -> Result<Self, PreviewError> {
        if !(0.0..=1.0).contains(&options.ghost_alpha) {
            return Err(PreviewError::InvalidConfig(
                "ghost_alpha must be in [0, 1]".into(),
            ));
        }
        Ok(Self {
            focus_part: options.focus_part.as_deref(),
            ghost_alpha: options.ghost_alpha,
            clip_plane: options
                .clip_plane
                .map(|plane| ClipPlane::new(plane, units))
                .transpose()?,
        })
    }

    pub(super) fn uses_wide_pose(&self, config: &PreviewConfig) -> bool {
        self.focus_part.is_some() || self.clip_plane.is_some() || config.uses_wide_pose()
    }

    pub(super) fn ghost_alpha(&self, mode: PreviewMode) -> Option<f32> {
        if matches!(mode, PreviewMode::PartId | PreviewMode::Contact) {
            return None;
        }
        self.focus_part.map(|_| self.ghost_alpha)
    }

    pub(super) fn resolve_focus(
        &self,
        input: &SceneInput<'_>,
        max_instances: usize,
        memory_limit: usize,
    ) -> Result<Option<usize>, PreviewError> {
        let Some(wanted) = self.focus_part else {
            return Ok(None);
        };
        let mut labels = LabelBudget::default();
        input.visit_meshes(|source| {
            let count = source.placement_count();
            if count != 0 {
                within(
                    "instances",
                    labels.occurrences.checked_add(count),
                    max_instances,
                )?;
                labels
                    .add(input.scene, source.placements, input.cancellation)
                    .map_err(|error| match error {
                        EvalError::LimitExceeded(_) => memory_error(usize::MAX, memory_limit),
                        other => other.into(),
                    })?;
                within("memory_bytes", labels.bytes(), memory_limit)?;
            }
            Ok(())
        })?;
        let labels = Labels::build(input.scene, input.pose, labels, input.cancellation, |_| {
            true
        })?;
        for (index, (source, label)) in labels.iter().enumerate() {
            checkpoint(input.cancellation, index)?;
            if wanted.strip_prefix(label.path) == Some(label.suffix(&mut [0; 21])) {
                return Ok(Some(source));
            }
        }
        let end = wanted.floor_char_boundary(MAX_FOCUS_LABEL_EXCERPT_BYTES);
        let message = if end == wanted.len() {
            format!("focus part {wanted:?} does not match a visible occurrence")
        } else {
            format!(
                "focus part {:?}... ({} bytes) does not match a visible occurrence",
                &wanted[..end],
                wanted.len(),
            )
        };
        Err(PreviewError::InvalidConfig(message))
    }
}
