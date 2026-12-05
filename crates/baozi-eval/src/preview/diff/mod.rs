use baozi_core::{CancellationToken, Scene};

use crate::{EvalError, ScenePose, check_cancelled};

use super::scene::SceneInput;
use super::{PreviewError, PreviewTextures};

mod admission;
mod appearance;
mod color;
mod geometry;
mod heatmap;
mod mask;
mod metrics;
mod raster;
mod report;
mod space;
mod types;

pub use types::{
    ComparisonCaptureCoverage, ComparisonPanelCapture, ComparisonSurface, SpaceResolutionReport,
    VisualBounds, VisualDiffConfig, VisualDiffFailure, VisualDiffMode, VisualDiffOutput,
    VisualDiffProfile, VisualDiffThresholds, VisualDiffVerdict, VisualFraming, VisualOrthoFrustum,
    VisualPanelMetrics,
};

use admission::{Layout, SceneAdmission};
use geometry::Geometry;
use space::{CanonicalSpace, union_bounds};

type Cancel<'a> = Option<&'a CancellationToken>;

/// Captures the authored scene in its own canonical metric framing, without supplied textures.
///
/// Standalone captures fit the visible, face-referenced bounds. Use [`compare_scene_visuals`]
/// when both inputs need a shared framing.
pub fn capture_scene_comparison(
    scene: &Scene,
    config: &VisualDiffConfig,
    cancel: &CancellationToken,
) -> Result<Vec<ComparisonPanelCapture>, EvalError> {
    capture_scene_comparison_with_textures(scene, config, &PreviewTextures::default(), cancel)
}

/// Captures the authored scene in its own canonical metric framing with decoded albedo textures.
pub fn capture_scene_comparison_with_textures(
    scene: &Scene,
    config: &VisualDiffConfig,
    textures: &PreviewTextures,
    cancel: &CancellationToken,
) -> Result<Vec<ComparisonPanelCapture>, EvalError> {
    capture_one(input(scene, None, textures, cancel), config)
}

/// Captures a sampled pose in its own canonical metric framing, without supplied textures.
pub fn capture_pose_comparison(
    scene: &Scene,
    pose: &ScenePose,
    config: &VisualDiffConfig,
    cancel: &CancellationToken,
) -> Result<Vec<ComparisonPanelCapture>, EvalError> {
    capture_pose_comparison_with_textures(scene, pose, config, &PreviewTextures::default(), cancel)
}

/// Captures a sampled pose with decoded albedo textures, including the clip's sampled material
/// color, alpha cutoff, and base-color UV transform.
pub fn capture_pose_comparison_with_textures(
    scene: &Scene,
    pose: &ScenePose,
    config: &VisualDiffConfig,
    textures: &PreviewTextures,
    cancel: &CancellationToken,
) -> Result<Vec<ComparisonPanelCapture>, EvalError> {
    capture_one(input(scene, Some(pose), textures, cancel), config)
}

/// Compares two scenes in their authored rest poses without supplied textures.
pub fn compare_scene_visuals(
    left: &Scene,
    right: &Scene,
    config: &VisualDiffConfig,
    cancel: &CancellationToken,
) -> Result<VisualDiffOutput, EvalError> {
    let empty = PreviewTextures::default();
    compare_scene_visuals_with_textures(left, right, config, &empty, &empty, cancel)
}

/// Compares two scenes in their authored rest poses with separately supplied decoded textures.
pub fn compare_scene_visuals_with_textures(
    left: &Scene,
    right: &Scene,
    config: &VisualDiffConfig,
    left_textures: &PreviewTextures,
    right_textures: &PreviewTextures,
    cancel: &CancellationToken,
) -> Result<VisualDiffOutput, EvalError> {
    compare_inputs(
        input(left, None, left_textures, cancel),
        input(right, None, right_textures, cancel),
        config,
    )
}

/// Compares two sampled poses with separately supplied decoded textures.
///
/// Each pose must have been sampled from its accompanying scene. Animated albedo properties use
/// the clip and time recorded in the pose without sampling the node or skin pose again.
pub fn compare_pose_visuals_with_textures(
    left: (&Scene, &ScenePose),
    right: (&Scene, &ScenePose),
    config: &VisualDiffConfig,
    left_textures: &PreviewTextures,
    right_textures: &PreviewTextures,
    cancel: &CancellationToken,
) -> Result<VisualDiffOutput, EvalError> {
    compare_inputs(
        input(left.0, Some(left.1), left_textures, cancel),
        input(right.0, Some(right.1), right_textures, cancel),
        config,
    )
}

/// Compares already rasterized panels using the same metrics and verdict as scene comparison.
///
/// Use layout reading order and the specified viewport sizes. Supply input-level coverage
/// identically on all panels of a side, including face-referenced bounds for metric depth.
/// Shared framing requires identical left and right frusta for each view. Background depth must
/// be positive infinity and covered depth must be finite, linear camera-space meters.
pub fn compare_captures(
    left: &[ComparisonPanelCapture],
    right: &[ComparisonPanelCapture],
    config: &VisualDiffConfig,
    cancel: &CancellationToken,
) -> Result<VisualDiffOutput, EvalError> {
    check_cancelled(Some(cancel))?;
    let layout = Layout::new(config)?;
    layout.admit_captures(config)?;
    report::compare(left, right, config, &layout, Some(cancel))
}

fn input<'a>(
    scene: &'a Scene,
    pose: Option<&'a ScenePose>,
    textures: &'a PreviewTextures,
    cancel: &'a CancellationToken,
) -> SceneInput<'a> {
    SceneInput {
        scene,
        pose,
        textures,
        cancellation: Some(cancel),
    }
}

fn capture_one(
    input: SceneInput<'_>,
    config: &VisualDiffConfig,
) -> Result<Vec<ComparisonPanelCapture>, EvalError> {
    check_cancelled(input.cancellation)?;
    let space = check_input(&input)?;
    let layout = Layout::new(config)?;
    let admission = SceneAdmission::scan(&input, config)?;
    admission.admit_single(&layout, config)?;
    let rest = rest_pose(&input)?;
    let input = SceneInput {
        pose: input.pose.or(rest.as_ref()),
        ..input
    };
    let geometry = Geometry::build(&input, &admission, &space, config.mode)?;
    rasterize(
        &geometry,
        geometry.coverage.visible_bounds_m,
        config.mode,
        &layout,
        input.cancellation,
    )
}

fn compare_inputs(
    left: SceneInput<'_>,
    right: SceneInput<'_>,
    config: &VisualDiffConfig,
) -> Result<VisualDiffOutput, EvalError> {
    let cancel = left.cancellation;
    check_cancelled(cancel)?;
    let [left_space, right_space] = [check_input(&left)?, check_input(&right)?];
    let layout = Layout::new(config)?;
    let left_budget = SceneAdmission::scan(&left, config)?;
    let right_budget = SceneAdmission::scan(&right, config)?;
    left_budget.admit_pair(&right_budget, &layout, config)?;
    let left_rest = rest_pose(&left)?;
    let right_rest = rest_pose(&right)?;
    let left = SceneInput {
        pose: left.pose.or(left_rest.as_ref()),
        ..left
    };
    let right = SceneInput {
        pose: right.pose.or(right_rest.as_ref()),
        ..right
    };
    let left = Geometry::build(&left, &left_budget, &left_space, config.mode)?;
    let right = Geometry::build(&right, &right_budget, &right_space, config.mode)?;
    let left_bounds = left.coverage.visible_bounds_m;
    let right_bounds = right.coverage.visible_bounds_m;
    let (left_bounds, right_bounds) = match config.framing {
        VisualFraming::SharedCanonicalUnion => {
            let bounds = union_bounds(left_bounds, right_bounds);
            (bounds, bounds)
        }
        VisualFraming::PerSceneFit => (left_bounds, right_bounds),
    };
    let left_panels = rasterize(&left, left_bounds, config.mode, &layout, cancel)?;
    drop(left);
    let right_panels = rasterize(&right, right_bounds, config.mode, &layout, cancel)?;
    drop(right);
    report::compare(&left_panels, &right_panels, config, &layout, cancel)
}

fn check_input(input: &SceneInput<'_>) -> Result<CanonicalSpace, EvalError> {
    if let Some(pose) = input.pose {
        pose.check_scene_match(input.scene)?;
    }
    CanonicalSpace::resolve(input.scene.space)
}

fn rest_pose(input: &SceneInput<'_>) -> Result<Option<ScenePose>, EvalError> {
    check_cancelled(input.cancellation)?;
    if input.pose.is_some() || input.scene.mesh_instances.is_empty() {
        return Ok(None);
    }
    let pose = ScenePose::from_rest(input.scene)?;
    check_cancelled(input.cancellation)?;
    Ok(Some(pose))
}

fn rasterize(
    geometry: &Geometry<'_>,
    bounds: Option<VisualBounds>,
    mode: VisualDiffMode,
    layout: &Layout,
    cancel: Cancel<'_>,
) -> Result<Vec<ComparisonPanelCapture>, EvalError> {
    let views = layout.viewports.panels.into_iter().flatten();
    let mut panels = Vec::new();
    panels.try_reserve_exact(views.clone().count())?;
    for (view, rect) in views {
        check_cancelled(cancel)?;
        let frustum = VisualOrthoFrustum::for_rect(bounds, view, rect)?;
        panels.push(raster::capture(geometry, frustum, mode, cancel)?);
    }
    Ok(panels)
}

fn preview_error(error: PreviewError) -> EvalError {
    match error {
        PreviewError::Eval(error) => error,
        PreviewError::Cancelled => EvalError::Cancelled,
        PreviewError::BudgetExceeded { resource, .. } => EvalError::LimitExceeded(resource),
        PreviewError::InvalidConfig(_) => {
            EvalError::InvalidData("invalid comparison configuration")
        }
        PreviewError::InvalidTexture => EvalError::InvalidData("invalid comparison texture"),
    }
}
