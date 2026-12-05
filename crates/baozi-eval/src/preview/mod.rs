//! CPU-only orthographic diagnostic previews of a scene's geometry.
//!
//! Rendering produces an RGBA8 buffer and a coverage report. Each panel uses the visible
//! scene's evaluated bounds and tests occlusion before adding the grid and orientation guides.

use baozi_core::{CancellationToken, Scene};

use crate::audit::{ContactAuditConfig, contact::analyze_wide_contacts};
use crate::{EvaluatedPrimitive, SceneEvaluator, ScenePose, WidePose, check_cancelled};

mod albedo;
mod budget;
mod camera;
mod contact;
mod diff;
mod geometry;
mod grid;
mod overlay;
mod raster;
mod scene;
mod shaded;
mod shading;
pub(crate) mod topology;
mod types;

pub use albedo::comparison_base_color_binding;
pub use diff::{
    ComparisonCaptureCoverage, ComparisonPanelCapture, ComparisonSurface, SpaceResolutionReport,
    VisualBounds, VisualDiffConfig, VisualDiffFailure, VisualDiffMode, VisualDiffOutput,
    VisualDiffProfile, VisualDiffThresholds, VisualDiffVerdict, VisualFraming, VisualOrthoFrustum,
    VisualPanelMetrics, capture_pose_comparison, capture_pose_comparison_with_textures,
    capture_scene_comparison, capture_scene_comparison_with_textures, compare_captures,
    compare_pose_visuals_with_textures, compare_scene_visuals, compare_scene_visuals_with_textures,
    preflight_visual_comparison, visual_comparison_texture_budget,
};
pub use types::{
    CoverageReport, PanelReport, PreviewBudget, PreviewConfig, PreviewError, PreviewImage,
    PreviewLayout, PreviewMode, PreviewOutput, PreviewReport, PreviewTexture, PreviewTextures,
    PreviewView,
};

use budget::{Admission, image_pixels, reserve};
use camera::{Basis, Camera, Viewports};
use geometry::Geometry;
use raster::Frame;
use scene::{Recenter, SceneInput};

const AXIS_COLORS: [[u8; 3]; 3] = [[241, 104, 111], [108, 216, 145], [108, 166, 255]];

/// Renders a scene in its authored rest pose.
///
/// Checks budgets and cancellation before constructing the rest pose. Returns the same
/// diagnostic output as [`render_pose_preview`] using a pose from [`ScenePose::from_rest`].
pub fn render_scene_preview(
    scene: &Scene,
    config: &PreviewConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    render_scene_preview_with_textures(scene, config, &PreviewTextures::default(), cancellation)
}

/// Renders the authored rest pose with images for [`PreviewMode::Albedo`] or [`PreviewMode::Shaded`].
/// Texture data is borrowed and is outside the renderer's working-memory budget.
pub fn render_scene_preview_with_textures(
    scene: &Scene,
    config: &PreviewConfig,
    textures: &PreviewTextures,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    check_cancelled(cancellation)?;
    let pixels = image_pixels(config)?;
    Admission::scan(
        &SceneInput {
            scene,
            pose: None,
            textures,
            cancellation,
        },
        config,
        pixels,
    )?;
    let mut pose = ScenePose::default();
    SceneEvaluator::new().evaluate_rest_with_cancellation(scene, &mut pose, cancellation)?;
    render_pose_preview_with_textures(scene, &pose, config, textures, cancellation)
}

/// Renders the visible geometry of a scene using a pose sampled from that scene.
///
/// Mesh instances inherit node visibility. When the scene has no mesh instance records,
/// its authored meshes are rendered in mesh-local coordinates. Triangles are drawn on both
/// sides, and points and lines contribute to bounds and coverage reporting.
///
/// Returns an error for incompatible scene or pose data, invalid dimensions, a resource limit
/// exceeded during admission, or cooperative cancellation. The position evaluator and meshlet
/// builder are polled for cancellation at primitive boundaries.
pub fn render_pose_preview(
    scene: &Scene,
    pose: &ScenePose,
    config: &PreviewConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    render_pose_preview_with_textures(
        scene,
        pose,
        config,
        &PreviewTextures::default(),
        cancellation,
    )
}

/// Renders a sampled pose with images for [`PreviewMode::Albedo`] or [`PreviewMode::Shaded`].
/// Uses the same visibility, resource limits, and cancellation as [`render_pose_preview`].
/// [`PreviewMode::Contact`] uses the default contact thresholds and limits.
pub fn render_pose_preview_with_textures(
    scene: &Scene,
    pose: &ScenePose,
    config: &PreviewConfig,
    textures: &PreviewTextures,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    render_pose(scene, pose, config, textures, None, cancellation)
}

/// Renders contact evidence at a sampled pose using the supplied audit thresholds and limits.
///
/// Always uses [`PreviewMode::Contact`], regardless of `config.mode` or `contacts.enabled`.
/// The render and the physical analysis each apply their own budget. Both budget for the same
/// wide pose, which is constructed once and shared.
pub fn render_pose_contact_preview(
    scene: &Scene,
    pose: &ScenePose,
    config: &PreviewConfig,
    contacts: &ContactAuditConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    render_pose(
        scene,
        pose,
        &config.with_mode(PreviewMode::Contact),
        &PreviewTextures::default(),
        Some(contacts),
        cancellation,
    )
}

fn render_pose(
    scene: &Scene,
    pose: &ScenePose,
    config: &PreviewConfig,
    textures: &PreviewTextures,
    contacts: Option<&ContactAuditConfig>,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    check_cancelled(cancellation)?;
    let pixels = image_pixels(config)?;
    pose.check_scene_match(scene)?;
    let input = SceneInput {
        scene,
        pose: Some(pose),
        textures,
        cancellation,
    };
    let mut admission = Admission::scan(&input, config, pixels)?;
    let basis = Basis::new(scene.space)?;
    let wide = config
        .mode
        .uses_wide_pose()
        .then(|| WidePose::new(scene, pose, cancellation))
        .transpose()?;
    let analysis = if config.mode == PreviewMode::Contact {
        let defaults;
        let contacts = if let Some(contacts) = contacts {
            contacts
        } else {
            defaults = ContactAuditConfig::default();
            &defaults
        };
        Some(analyze_wide_contacts(
            scene,
            pose,
            wide.as_ref().expect("contact uses a wide pose"),
            contacts,
            cancellation,
        )?)
    } else {
        None
    };
    let evaluator = SceneEvaluator::new();
    let mut scratch = EvaluatedPrimitive::default();
    let center = Recenter::measure(
        &input,
        &evaluator,
        wide.as_ref(),
        &mut scratch,
        &mut admission.coverage,
    )?;
    let mut geometry = Geometry::build(
        geometry::BuildInput {
            scene: &input,
            center: &center,
            flip_winding: basis.flip_winding,
            mode: config.mode,
            wide: wide.as_ref(),
            contact: analysis.as_ref(),
            evaluator: &evaluator,
        },
        &mut admission,
        &mut scratch,
    )?;
    drop(scratch);
    drop(wide);
    let contacts = analysis.map(|analysis| analysis.report);

    let viewports = Viewports::new(config.width as usize, config.height as usize, config.layout);
    let mut frame = Frame::new(
        config,
        pixels,
        admission.translucent,
        &viewports,
        cancellation,
    )?;
    let mut projected = Vec::new();
    reserve(&mut projected, geometry.vertices.len())?;
    let mut panels = Vec::new();
    reserve(&mut panels, viewports.panels.iter().flatten().count())?;
    let mut coverage = admission.coverage;
    for (view, rect) in viewports.panels.into_iter().flatten() {
        check_cancelled(cancellation)?;
        let camera = Camera::new(view, rect, &basis, &center);
        coverage.textured_triangles += frame.draw(
            &camera,
            &basis,
            config,
            &mut geometry,
            &mut projected,
            cancellation,
        )?;
        let panel = frame.report_panel(view, &camera, config.mode, cancellation)?;
        coverage.covered_pixel_count += panel.covered_pixels;
        coverage.backfacing_pixel_count += panel.backfacing_pixels;
        if config.show_grid && coverage.bounds_min.is_some() {
            grid::draw(&mut frame, &camera, &basis, &center, cancellation)?;
        }
        if config.show_overlay {
            overlay::draw(&mut frame, view, &camera);
        }
        panels.push(panel);
    }
    check_cancelled(cancellation)?;
    let (width, height) = (config.width, config.height);
    Ok(PreviewOutput {
        image: PreviewImage {
            width,
            height,
            rgba: frame.rgba,
        },
        report: PreviewReport {
            width,
            height,
            mode: config.mode,
            layout: config.layout,
            coverage,
            panels,
            contacts,
        },
    })
}
