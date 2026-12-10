//! CPU-only diagnostic previews of a scene's geometry.
//!
//! Rendering produces an RGBA8 buffer and a coverage report. Each panel uses the visible
//! scene's evaluated bounds and tests occlusion before adding the grid and orientation guides.

use baozi_core::{CancellationToken, Scene};

use crate::audit::{ContactAnalysis, ContactAuditConfig, contact::analyze_wide_contacts};
use crate::{EvalError, EvaluatedPrimitive, SceneEvaluator, ScenePose, WidePose, check_cancelled};

mod albedo;
mod budget;
mod camera;
mod clip;
mod contact;
mod diff;
mod geometry;
mod grid;
mod inspection;
mod overlay;
mod part_id;
mod raster;
mod scene;
mod section;
mod shaded;
mod shading;
mod ssao;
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
pub use inspection::{PreviewClipPlane, PreviewInspection, SectionPlane, SectionPlaneWarning};
pub use types::{
    CoverageReport, PanelReport, PreviewBudget, PreviewConfig, PreviewError, PreviewImage,
    PreviewLayout, PreviewMode, PreviewOutput, PreviewReport, PreviewTexture, PreviewTextures,
    PreviewView, ShadingStyle,
};

use budget::{Admission, image_pixels, reserve, within};
use camera::{Basis, Viewports, for_preview_view};
use contact::ContactPaints;
use geometry::Geometry;
use inspection::Inspection;
use part_id::{LEGEND_ROWS, LegendOrder, PartIds};
use raster::{DrawPanel, Frame};
use scene::{SceneInput, measure_frame};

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
    render_scene(
        scene,
        config,
        textures,
        &Inspection::default(),
        ContactInput::Default,
        cancellation,
    )
}

/// Renders the authored rest pose with decoded textures and optional focus or section clipping.
/// Focus uses an exact visible occurrence label. A section plane is expressed in world meters.
pub fn render_scene_preview_with_inspection(
    scene: &Scene,
    config: &PreviewConfig,
    textures: &PreviewTextures,
    inspection: &PreviewInspection,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    check_cancelled(cancellation)?;
    let inspection = Inspection::new(inspection, scene.space.unit_scale_to_meters.unwrap_or(1.0))?;
    render_scene(
        scene,
        config,
        textures,
        &inspection,
        ContactInput::Default,
        cancellation,
    )
}

fn render_scene(
    scene: &Scene,
    config: &PreviewConfig,
    textures: &PreviewTextures,
    inspection: &Inspection<'_>,
    contacts: ContactInput<'_>,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    check_cancelled(cancellation)?;
    let pixels = image_pixels(config)?;
    let limit = config.budget.max_memory_bytes;
    let wide = inspection.uses_wide_pose(config);
    let rest_bytes = if wide {
        match crate::pose_memory::wide_inputs_bytes(scene, cancellation, "preview memory_bytes") {
            Ok(bytes) => bytes,
            Err(EvalError::LimitExceeded(_)) => return Err(memory_error(usize::MAX, limit)),
            Err(error) => return Err(error.into()),
        }
    } else {
        0
    };
    with_reserved_memory(config, rest_bytes, |config| {
        Admission::scan(
            &SceneInput {
                scene,
                pose: None,
                textures,
                cancellation,
            },
            config,
            pixels,
            inspection,
        )?;
        let pose = if wide {
            ScenePose::prepare_rest_for_wide(scene, cancellation)?
        } else {
            let mut pose = ScenePose::default();
            SceneEvaluator::new().evaluate_rest_with_cancellation(
                scene,
                &mut pose,
                cancellation,
            )?;
            pose
        };
        render_pose(
            scene,
            &pose,
            config,
            textures,
            inspection,
            contacts,
            cancellation,
        )
    })
}

/// Renders the visible geometry of a scene using a pose sampled from that scene.
///
/// Mesh instances with a visual role inherit node visibility. When there are no instance records,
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
    render_pose(
        scene,
        pose,
        config,
        textures,
        &Inspection::default(),
        ContactInput::Default,
        cancellation,
    )
}

/// Renders a sampled pose with decoded textures and optional focus or section clipping.
/// Focus is resolved using the sampled pose's visibility and evaluated geometry.
pub fn render_pose_preview_with_inspection(
    scene: &Scene,
    pose: &ScenePose,
    config: &PreviewConfig,
    textures: &PreviewTextures,
    inspection: &PreviewInspection,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    check_cancelled(cancellation)?;
    let inspection = Inspection::new(inspection, scene.space.unit_scale_to_meters.unwrap_or(1.0))?;
    render_pose(
        scene,
        pose,
        config,
        textures,
        &inspection,
        ContactInput::Default,
        cancellation,
    )
}

/// Renders contact evidence at a sampled pose using the supplied audit thresholds and limits.
///
/// Always uses [`PreviewMode::Contact`], regardless of `config.mode` or `contacts.enabled`.
/// Surface evidence is drawn on rendered instances that participated in contact analysis.
/// Links audited through collision proxies can also tint their visual instances.
/// The contact phase uses the smaller of the preview and contact memory limits, including
/// the shared wide pose. Budget exhaustion in the contact phase is reported as incomplete.
pub fn render_pose_contact_preview(
    scene: &Scene,
    pose: &ScenePose,
    config: &PreviewConfig,
    contacts: &ContactAuditConfig,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    render_configured_contact_preview(
        scene,
        Some(pose),
        config,
        contacts,
        &PreviewInspection::default(),
        cancellation,
    )
}

/// Renders contact evidence with custom audit thresholds and optional focus or section clipping.
/// A missing pose selects authored rest. Inspection only affects the preview geometry and framing.
pub fn render_configured_contact_preview(
    scene: &Scene,
    pose: Option<&ScenePose>,
    config: &PreviewConfig,
    contacts: &ContactAuditConfig,
    inspection: &PreviewInspection,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    let config = config.with_mode(PreviewMode::Contact);
    let textures = PreviewTextures::default();
    let inspection = Inspection::new(inspection, scene.space.unit_scale_to_meters.unwrap_or(1.0))?;
    let contacts = ContactInput::Configured(contacts);
    match pose {
        Some(pose) => render_pose(
            scene,
            pose,
            &config,
            &textures,
            &inspection,
            contacts,
            cancellation,
        ),
        None => render_scene(
            scene,
            &config,
            &textures,
            &inspection,
            contacts,
            cancellation,
        ),
    }
}

/// Renders [`PreviewMode::Contact`] using already-computed physical and per-triangle evidence.
///
/// Pass analysis computed for this scene at the supplied pose, or at authored rest when
/// `pose` is `None`. The output takes ownership of its report. Rendering charges retained
/// evidence to the preview's memory budget and reuses its classifications directly.
pub fn render_contact_preview_with_analysis(
    scene: &Scene,
    pose: Option<&ScenePose>,
    config: &PreviewConfig,
    contacts: ContactAnalysis,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    let mut output = render_prepared(
        scene,
        pose,
        &config.with_mode(PreviewMode::Contact),
        &PreviewTextures::default(),
        &contacts,
        &Inspection::default(),
        cancellation,
    )?;
    output.report.contacts = Some(contacts.report);
    Ok(output)
}

/// Renders [`PreviewMode::Contact`] with prepared evidence and optional focus or section clipping.
///
/// Supply analysis computed for the given scene and pose, or for authored rest when `pose` is
/// `None`. Inspection affects framing and visible geometry. The output copies the full contact
/// report. The preview budget reserves space for the copy using the analysis size as an upper
/// bound. The supplied analysis is borrowed.
pub fn render_contact_preview_with_analysis_and_inspection(
    scene: &Scene,
    pose: Option<&ScenePose>,
    config: &PreviewConfig,
    contacts: &ContactAnalysis,
    inspection: &PreviewInspection,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    render_preview_with_analysis_and_inspection(
        scene,
        pose,
        &config.with_mode(PreviewMode::Contact),
        &PreviewTextures::default(),
        contacts,
        inspection,
        cancellation,
    )
}

/// Renders a preview in the selected mode and attaches a previously computed contact audit.
///
/// Supply analysis for the same scene and pose, or for authored rest when `pose` is `None`.
/// Contact mode uses its per-triangle evidence. The VLM HUD can display the report in any mode.
/// The output owns a copy of the report, with its memory reserved inside the preview budget.
pub fn render_preview_with_analysis_and_inspection(
    scene: &Scene,
    pose: Option<&ScenePose>,
    config: &PreviewConfig,
    textures: &PreviewTextures,
    contacts: &ContactAnalysis,
    inspection: &PreviewInspection,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    check_cancelled(cancellation)?;
    let inspection = Inspection::new(inspection, scene.space.unit_scale_to_meters.unwrap_or(1.0))?;
    let mut output = render_prepared(
        scene,
        pose,
        config,
        textures,
        contacts,
        &inspection,
        cancellation,
    )?;
    output.report.contacts = Some(contacts.report.clone());
    Ok(output)
}

fn render_prepared(
    scene: &Scene,
    pose: Option<&ScenePose>,
    config: &PreviewConfig,
    textures: &PreviewTextures,
    contacts: &ContactAnalysis,
    inspection: &Inspection<'_>,
    cancellation: Option<&CancellationToken>,
) -> Result<PreviewOutput, PreviewError> {
    check_cancelled(cancellation)?;
    let retained = contacts
        .bytes()
        .ok_or_else(|| memory_error(usize::MAX, config.budget.max_memory_bytes))?;
    let contacts = ContactInput::Ready(contacts);
    with_reserved_memory(config, retained, |config| match pose {
        Some(pose) => render_pose(
            scene,
            pose,
            config,
            textures,
            inspection,
            contacts,
            cancellation,
        ),
        None => render_scene(scene, config, textures, inspection, contacts, cancellation),
    })
}

enum ContactInput<'a> {
    Default,
    Configured(&'a ContactAuditConfig),
    Ready(&'a ContactAnalysis),
}

fn render_pose(
    scene: &Scene,
    pose: &ScenePose,
    config: &PreviewConfig,
    textures: &PreviewTextures,
    inspection: &Inspection<'_>,
    contacts: ContactInput<'_>,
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
    let mut admission = Admission::scan(&input, config, pixels, inspection)?;
    let basis = Basis::new(scene.space)
        .map_err(|_| EvalError::InvalidData("preview up and front axes must be orthogonal"))?;
    let parts = (config.mode == PreviewMode::PartId)
        .then(|| PartIds::build(&input, admission.part_labels))
        .transpose()?;
    let wide = (inspection.uses_wide_pose(config) || pose.has_joint_motion())
        .then(|| WidePose::new(scene, pose, cancellation))
        .transpose()?;
    let prepared = match contacts {
        ContactInput::Ready(prepared) => Some(prepared),
        _ => None,
    };
    let analysis = if config.mode == PreviewMode::Contact && prepared.is_none() {
        let defaults = ContactAuditConfig::default();
        let options = match contacts {
            ContactInput::Configured(options) => options,
            _ => &defaults,
        };
        Some(analyze_wide_contacts(
            scene,
            pose,
            wide.as_ref().expect("contact uses a wide pose"),
            options,
            config.budget.max_memory_bytes,
            cancellation,
        )?)
    } else {
        None
    };
    let evidence = prepared.or(analysis.as_ref());
    let paints = if let Some(evidence) = evidence.filter(|_| config.mode == PreviewMode::Contact) {
        // render_prepared already reserved memory for any borrowed analysis.
        let used = within(
            "memory_bytes",
            analysis
                .as_ref()
                .map_or(Some(0), ContactAnalysis::bytes)
                .and_then(|bytes| bytes.checked_add(admission.memory_bytes)),
            config.budget.max_memory_bytes,
        )?;
        Some(ContactPaints::new(
            evidence,
            &input,
            used,
            config.budget.max_memory_bytes,
        )?)
    } else {
        None
    };
    let evaluator = SceneEvaluator::new();
    let mut scratch = EvaluatedPrimitive::default();
    let mut legend_order = LegendOrder::default();
    let prioritize = config.show_overlay
        && parts
            .as_ref()
            .is_some_and(|parts| parts.len() > LEGEND_ROWS);
    let center = measure_frame(
        &input,
        &evaluator,
        wide.as_ref(),
        &mut scratch,
        &mut admission.coverage,
        &admission.focus,
        prioritize.then_some(&mut legend_order),
    )?;
    let mut geometry = Geometry::build(
        geometry::BuildInput {
            scene: &input,
            center: &center,
            flip_winding: basis.flip_winding(),
            mode: config.mode,
            shading_style: config.shading_style,
            wide: wide.as_ref(),
            contact: paints.as_ref(),
            parts: parts.as_ref(),
            evaluator: &evaluator,
            clip_plane: inspection.clip_plane,
            ghost_alpha: inspection.ghost_alpha(config.mode),
        },
        &mut admission,
        &mut scratch,
    )?;
    drop(paints);
    drop(scratch);
    drop(wide);
    let legend = parts
        .as_ref()
        .filter(|_| config.show_overlay)
        .map(|parts| parts.legend(legend_order, cancellation))
        .transpose()?;

    let viewports = Viewports::new(config.width as usize, config.height as usize, config.layout);
    let mut frame = Frame::new(
        config,
        pixels,
        admission.translucent,
        geometry.caps.as_ref().is_some_and(|caps| !caps.is_empty()),
        &viewports,
        cancellation,
    )?;
    let mut projected = Vec::new();
    reserve(&mut projected, geometry.vertices.len())?;
    let mut panels = Vec::new();
    reserve(&mut panels, viewports.panels.iter().flatten().count())?;
    let mut coverage = admission.coverage;
    let units = scene.space.unit_scale_to_meters.unwrap_or(1.0);
    let guides = (config.mode != PreviewMode::Depth).then(|| overlay::Guides {
        config,
        dimensions: overlay::Dimensions::new(config, &coverage, units),
        legend: legend.as_ref(),
        bounds: &center,
        units,
        contacts: evidence.map(|analysis| &analysis.report),
    });
    for (view, rect) in viewports.panels.into_iter().flatten() {
        check_cancelled(cancellation)?;
        let camera_view = geometry
            .caps
            .as_ref()
            .map_or(view, |caps| caps.cutaway_view(view, &basis));
        let camera = for_preview_view(camera_view, rect, &basis, &center);
        let panel = DrawPanel {
            camera: &camera,
            basis: &basis,
            center: &center,
            config,
            cancellation,
        };
        let (textured, section_pixels) = frame.draw(&panel, &mut geometry, &mut projected)?;
        coverage.textured_triangles += textured;
        coverage.section_cap_pixels += section_pixels;
        if ssao::eligible(config, rect) {
            ssao::draw(&mut frame, &camera, &center, units, cancellation)?;
        }
        coverage.textured_triangles += frame.draw_context(&panel, &mut geometry, &projected)?;
        let panel = frame.report_panel(view, &panel)?;
        coverage.covered_pixel_count += panel.covered_pixels;
        coverage.backfacing_pixel_count += panel.backfacing_pixels;
        if let Some(guides) = &guides {
            if config.show_grid && coverage.bounds_min.is_some() {
                grid::draw(&mut frame, &camera, &basis, &center, cancellation)?;
            }
            guides.draw(&mut frame, &panel, &camera);
        }
        panels.push(panel);
    }
    coverage.fallback_tangent_triangles = geometry.fallback_tangent_triangles(cancellation)?;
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
            contacts: analysis.map(|analysis| analysis.report),
        },
    })
}

fn memory_error(requested: usize, limit: usize) -> PreviewError {
    PreviewError::BudgetExceeded {
        resource: "memory_bytes",
        requested,
        limit,
    }
}

fn with_reserved_memory(
    config: &PreviewConfig,
    reserved: usize,
    render: impl FnOnce(&PreviewConfig) -> Result<PreviewOutput, PreviewError>,
) -> Result<PreviewOutput, PreviewError> {
    let limit = config.budget.max_memory_bytes;
    let available = limit
        .checked_sub(reserved)
        .ok_or_else(|| memory_error(reserved, limit))?;
    let config = config.with_budget(config.budget.with_max_memory_bytes(available));
    render(&config).map_err(|error| match error {
        PreviewError::BudgetExceeded {
            resource: "memory_bytes",
            requested,
            ..
        } => memory_error(requested.saturating_add(reserved), limit),
        other => other,
    })
}
