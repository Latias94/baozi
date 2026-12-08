use std::fmt::Write as _;

use baozi_core::Axis;

use crate::occurrence::{LabelBudget, Labels};
use crate::{EvalError, check_cancelled, checkpoint};

use super::budget::{reserve, within};
use super::clip::ClipPlane;
use super::scene::SceneInput;
use super::{PreviewConfig, PreviewError, PreviewMode, memory_error};

const MAX_FOCUS_LABEL_EXCERPT_BYTES: usize = 64;
const MAX_FOCUS_SUGGESTIONS: usize = 20;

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

/// An axis-aligned section in world meters, with hatched caps on closed meshes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SectionPlane {
    /// Axis along which the offset and kept half-space are measured.
    pub axis: Axis,
    /// Coordinate along the signed axis in meters.
    pub coord: f64,
    /// Keeps coordinates at or above `coord`. Otherwise keeps coordinates at or below it.
    pub keep_positive: bool,
}

impl SectionPlane {
    /// Reports a cut strictly outside the evaluated world bounds along its axis.
    /// `meters_per_unit` converts the bounds from scene coordinates to meters.
    pub fn outside_bounds(
        self,
        coverage: &super::CoverageReport,
        meters_per_unit: f64,
    ) -> Option<SectionPlaneWarning> {
        let [x, y, z] = self.axis.components();
        let lane = [x, y, z].iter().position(|&component| component != 0)?;
        let sign = f64::from([x, y, z][lane]);
        let min = coverage.bounds_min?[lane] * meters_per_unit;
        let max = coverage.bounds_max?[lane] * meters_per_unit;
        let coordinate = self.coord * sign;
        if coordinate >= min && coordinate <= max {
            return None;
        }
        Some(SectionPlaneWarning {
            code: "render.section_plane_outside_bounds",
            severity: "warning",
            axis: ["x", "y", "z"][lane],
            min_mm: min * 1000.0,
            max_mm: max * 1000.0,
            coordinate_mm: coordinate * 1000.0,
        })
    }

    fn clip(self, units: f64) -> Result<ClipPlane, PreviewError> {
        let sign = if self.keep_positive { -1.0 } else { 1.0 };
        let axis = self.axis.components();
        let normal = axis.map(|value| f64::from(value) * sign);
        let lane = axis
            .iter()
            .position(|&value| value != 0)
            .expect("cardinal axis");
        ClipPlane::new(
            PreviewClipPlane::new(normal, self.coord * sign)?,
            units,
            Some(lane),
        )
    }
}

impl std::str::FromStr for SectionPlane {
    type Err = &'static str;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        const EXPECTED: &str = "expected [+-]x=offset, [+-]y=offset, or [+-]z=offset with a finite offset in m, cm, or mm";
        let (axis, offset) = raw.split_once('=').ok_or(EXPECTED)?;
        let axis = axis.trim();
        let keep_positive = !axis.starts_with('-');
        let axis = match axis.strip_prefix(['+', '-']).unwrap_or(axis) {
            "x" => Axis::PosX,
            "y" => Axis::PosY,
            "z" => Axis::PosZ,
            _ => return Err(EXPECTED),
        };
        let offset = offset.trim();
        let (coord, divisor) = [("mm", 1000.0), ("cm", 100.0), ("m", 1.0)]
            .into_iter()
            .find_map(|(unit, divisor)| offset.strip_suffix(unit).map(|value| (value, divisor)))
            .unwrap_or((offset, 1.0));
        let coord = coord.trim().parse::<f64>().map_err(|_| EXPECTED)? / divisor;
        if !coord.is_finite() {
            return Err(EXPECTED);
        }
        Ok(Self {
            axis,
            coord,
            keep_positive,
        })
    }
}

/// Diagnostic for a section plane beyond the geometry's evaluated bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SectionPlaneWarning {
    /// Stable diagnostic code.
    pub code: &'static str,
    /// Diagnostic severity.
    pub severity: &'static str,
    /// World coordinate axis.
    pub axis: &'static str,
    /// Minimum on that axis, in millimeters.
    pub min_mm: f64,
    /// Maximum on that axis, in millimeters.
    pub max_mm: f64,
    /// Plane coordinate on that axis, in millimeters.
    pub coordinate_mm: f64,
}

impl std::fmt::Display for SectionPlaneWarning {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "section plane {}={:.6} mm is outside [{:.6}, {:.6}] mm",
            self.axis, self.coordinate_mm, self.min_mm, self.max_mm
        )
    }
}

/// Optional focus and section controls for a preview.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PreviewInspection {
    /// Visible occurrence label, subtree path, or node or mesh name to frame.
    /// An exact numbered label from the PartId legend selects a single placement.
    pub focus_part: Option<String>,
    /// Opacity multiplier for surrounding occurrences. Defaults to 0.18 and must be in `[0, 1]`.
    /// PartId and Contact retain their ordinary depth-tested colors.
    pub ghost_alpha: f32,
    /// Plane to cut against, leaving the cut open.
    pub clip_plane: Option<PreviewClipPlane>,
    /// Capped cutaway. Mutually exclusive with [`Self::clip_plane`].
    pub section_plane: Option<SectionPlane>,
}

impl Default for PreviewInspection {
    fn default() -> Self {
        Self {
            focus_part: None,
            ghost_alpha: 0.18,
            clip_plane: None,
            section_plane: None,
        }
    }
}

impl PreviewInspection {
    /// Frames the panels around the visible occurrences matching the query.
    #[must_use]
    pub fn with_focus_part(mut self, query: impl Into<String>) -> Self {
        self.focus_part = Some(query.into());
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

    /// Clips the mesh and draws solid hatched caps on the exposed cut surfaces.
    #[must_use]
    pub const fn with_section_plane(mut self, plane: SectionPlane) -> Self {
        self.section_plane = Some(plane);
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
        let clip_plane = match (options.clip_plane, options.section_plane) {
            (Some(_), Some(_)) => {
                return Err(PreviewError::InvalidConfig(
                    "clip plane and section plane are mutually exclusive".into(),
                ));
            }
            (Some(plane), None) => Some(ClipPlane::new(plane, units, None)?),
            (None, Some(plane)) => Some(plane.clip(units)?),
            (None, None) => None,
        };
        Ok(Self {
            focus_part: options.focus_part.as_deref(),
            ghost_alpha: options.ghost_alpha,
            clip_plane,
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
    ) -> Result<Vec<bool>, PreviewError> {
        let Some(wanted) = self.focus_part else {
            return Ok(Vec::new());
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
                within(
                    "memory_bytes",
                    labels
                        .bytes()
                        .and_then(|bytes| bytes.checked_add(labels.occurrences)),
                    memory_limit,
                )?;
            }
            Ok(())
        })?;
        let labels = Labels::build(input.visual_sources(), labels, |_| true)?;
        let mut focus = Vec::new();
        reserve(&mut focus, labels.iter().len())?;
        focus.resize(labels.iter().len(), false);
        let mut found = false;
        if !wanted.is_empty() {
            for (index, (occurrence, label)) in labels.iter().enumerate() {
                checkpoint(input.cancellation, index)?;
                if label.ordinal != 0
                    && wanted.strip_prefix(label.path) == Some(label.suffix(&mut [0; 21]))
                {
                    focus.fill(false);
                    focus[occurrence] = true;
                    return Ok(focus);
                }
                if label
                    .path
                    .strip_prefix(wanted)
                    .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('/'))
                {
                    focus[occurrence] = true;
                    found = true;
                }
            }
            let mut first = 0;
            input.visit_meshes(|source| {
                let end = first + source.placement_count();
                if end > first
                    && (source.mesh.name.as_deref() == Some(wanted)
                        || source.placements.has_node_name(
                            input.scene,
                            wanted,
                            input.cancellation,
                        )?)
                {
                    focus[first..end].fill(true);
                    found = true;
                }
                first = end;
                Ok(())
            })?;
        }
        check_cancelled(input.cancellation)?;
        if found {
            return Ok(focus);
        }
        Err(missing_focus(wanted, &labels))
    }
}

fn missing_focus(wanted: &str, labels: &Labels<'_>) -> PreviewError {
    let end = wanted.floor_char_boundary(MAX_FOCUS_LABEL_EXCERPT_BYTES);
    let mut message = if end == wanted.len() {
        format!("focus part {wanted:?} does not match a visible occurrence")
    } else {
        format!(
            "focus part {:?}... ({} bytes) does not match a visible occurrence",
            &wanted[..end],
            wanted.len(),
        )
    };
    message.push_str(" (available parts: ");
    let count = labels.iter().len();
    if count == 0 {
        message.push_str("none");
    }
    for (index, (_, label)) in labels.iter().take(MAX_FOCUS_SUGGESTIONS).enumerate() {
        if index > 0 {
            message.push_str(", ");
        }
        let end = label
            .path
            .floor_char_boundary(MAX_FOCUS_LABEL_EXCERPT_BYTES);
        write!(message, "{}", label.path[..end].escape_debug())
            .expect("writing to String succeeds");
        if end < label.path.len() {
            message.push_str("...");
        }
        message.push_str(label.suffix(&mut [0; 21]));
    }
    if count > MAX_FOCUS_SUGGESTIONS {
        write!(message, ", ... and {} more", count - MAX_FOCUS_SUGGESTIONS)
            .expect("writing to String succeeds");
    }
    message.push(')');
    PreviewError::InvalidConfig(message)
}
