//! Render CPU geometry previews and write their coverage reports.

use std::error::Error;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use baozi::CancellationToken;
use baozi::eval::preview::{
    CoverageReport, PanelReport, PreviewBudget, PreviewConfig, PreviewError, PreviewLayout,
    PreviewMode, PreviewReport, PreviewView, render_pose_preview, render_scene_preview,
};
use baozi::image_codec::encode_rgba8_png;
use serde::Serialize;
use serde_json::{Value, json};

use super::{importer, read, sample_pose, with_import_progress};
use crate::cli::{RenderArgs, RenderLayout, RenderMode, RenderView};
use crate::output::OutputContext;

pub(super) fn run(
    args: RenderArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<(), Box<dyn Error>> {
    let progress = args.progress && !output.quiet();
    let importer = with_import_progress(
        importer(
            args.import.strict,
            (&args.import.limits).into(),
            args.scene,
            cancellation,
        ),
        progress,
    );
    let imported = read(&importer, &args.input, args.scene, !args.json, output)?;
    let scene = &imported.scene;
    let pose = args
        .pose_at
        .map(|seconds| {
            if progress {
                OutputContext::progress("render", "evaluate pose", None);
            }
            sample_pose(scene, seconds, args.clip, cancellation)
                .map_err(|error| format!("sample {} at {seconds}s: {error}", args.input.display()))
        })
        .transpose()?;

    let config = args.preview_config();
    let mut modes = Vec::new();
    for &mode in &args.modes {
        if !modes.contains(&mode) {
            modes.push(mode);
        }
    }
    let mut outputs = Vec::new();
    let multiple = modes.len() > 1;
    for mode in modes {
        let mode_name = mode.as_str();
        let path = output_path(&args.output, mode_name, multiple)?;
        let config = config.with_mode(mode.into());
        if progress {
            OutputContext::progress("render", mode_name, None);
        }
        let rendered = match &pose {
            Some(pose) => render_pose_preview(scene, pose, &config, Some(cancellation)),
            None => render_scene_preview(scene, &config, Some(cancellation)),
        }
        .map_err(|error| format!("render {} ({mode_name}): {error}", args.input.display()))?;
        let image = &rendered.image;
        let bytes = encode_rgba8_png(image.width, image.height, &image.rgba)
            .map_err(|error| format!("encode {}: {error}", path.display()))?;
        if cancellation.is_cancelled() {
            return Err(PreviewError::Cancelled.into());
        }
        write_png(&path, &bytes)?;
        if args.json {
            outputs.push(output_json(mode_name, &path, bytes.len(), &rendered.report));
        } else if !output.quiet() {
            write_summary(output, &path, bytes.len(), &rendered.report)?;
        }
    }
    if progress {
        OutputContext::progress("render", "complete", Some(1.0));
    }
    if args.json {
        output.json(&RenderReport {
            input: args.input.to_string_lossy(),
            format: imported.format.id,
            pose_at: args.pose_at,
            outputs,
        })?;
    }
    Ok(())
}

impl RenderArgs {
    fn preview_config(&self) -> PreviewConfig {
        let layout = self.layout.unwrap_or(if self.view.is_some() {
            RenderLayout::Single
        } else {
            RenderLayout::Quad
        });
        let mut config = match layout {
            RenderLayout::Quad => PreviewConfig::default(),
            RenderLayout::Single => {
                PreviewConfig::single(self.view.unwrap_or(RenderView::Iso).into())
            }
        };
        if let Some(size) = self.size {
            config = config.with_width(size).with_height(size);
        }
        let defaults = PreviewBudget::default();
        let budget = defaults
            .with_max_triangles(self.max_triangles.unwrap_or(defaults.max_triangles))
            .with_max_vertices(
                self.import
                    .limits
                    .max_vertices
                    .unwrap_or(defaults.max_vertices),
            )
            .with_max_instances(self.max_instances.unwrap_or(defaults.max_instances))
            .with_max_memory_bytes(self.max_memory_mb.map_or(defaults.max_memory_bytes, |mb| {
                mb.saturating_mul(1024 * 1024)
            }));
        config
            .with_budget(budget)
            .with_show_grid(!self.no_grid)
            .with_show_overlay(!self.no_overlay)
            .with_highlight_backfaces(!self.no_backface_highlight)
    }
}

impl RenderMode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Clay => "clay",
            Self::Normals => "normals",
            Self::Wireframe => "wireframe",
            Self::Meshlets => "meshlets",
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
        }
    }
}

impl From<RenderView> for PreviewView {
    fn from(view: RenderView) -> Self {
        match view {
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

fn output_path(path: &Path, mode: &str, multiple: bool) -> Result<PathBuf, Box<dyn Error>> {
    if !multiple {
        return Ok(path.to_owned());
    }
    if let Some(extension) = path
        .extension()
        .filter(|ext| ext.eq_ignore_ascii_case("png"))
    {
        let mut name = path
            .file_stem()
            .expect("an extension has a stem")
            .to_owned();
        name.push(format!("-{mode}."));
        name.push(extension);
        return Ok(path.with_file_name(name));
    }
    if path.is_dir() {
        return Ok(path.join(format!("{mode}.png")));
    }
    let mut name = path
        .file_name()
        .ok_or_else(|| {
            format!(
                "expected an output filename or directory for {}",
                path.display()
            )
        })?
        .to_owned();
    name.push(format!("-{mode}.png"));
    Ok(path.with_file_name(name))
}

fn write_png(path: &Path, bytes: &[u8]) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("create output directory {}: {error}", parent.display()))?;
    }
    fs::write(path, bytes).map_err(|error| format!("write PNG {}: {error}", path.display()))?;
    Ok(())
}

fn write_summary(
    output: &mut OutputContext,
    path: &Path,
    bytes: usize,
    report: &PreviewReport,
) -> io::Result<()> {
    let coverage = &report.coverage;
    output.heading(
        "Wrote",
        format_args!(
            " {} ({}x{}, {bytes} bytes, {} triangles, {} backfacing pixels)",
            path.display(),
            report.width,
            report.height,
            coverage.rendered_triangles,
            coverage.backfacing_pixel_count,
        ),
    )?;
    if coverage.unrendered_point_primitives > 0 {
        writeln!(
            output.stdout(),
            "  warning: {} points in {} primitives were not drawn",
            coverage.unrendered_points,
            coverage.unrendered_point_primitives
        )?;
    }
    if coverage.unrendered_line_primitives > 0 {
        writeln!(
            output.stdout(),
            "  warning: {} line segments in {} primitives were not drawn",
            coverage.unrendered_line_segments,
            coverage.unrendered_line_primitives
        )?;
    }
    Ok(())
}

#[derive(Serialize)]
struct RenderReport<'a> {
    input: std::borrow::Cow<'a, str>,
    format: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pose_at: Option<f64>,
    outputs: Vec<Value>,
}

fn output_json(mode: &str, path: &Path, bytes: usize, report: &PreviewReport) -> Value {
    let layout = if report.layout == PreviewLayout::Quad {
        "quad"
    } else {
        "single"
    };
    json!({
        "mode": mode,
        "path": path.to_string_lossy(),
        "width": report.width,
        "height": report.height,
        "bytes": bytes,
        "layout": layout,
        "coverage": coverage_json(&report.coverage),
        "panels": report.panels.iter().map(panel_json).collect::<Vec<_>>(),
    })
}

fn coverage_json(c: &CoverageReport) -> Value {
    json!({
        "is_empty_scene": c.is_empty_scene,
        "rendered_triangles": c.rendered_triangles,
        "rendered_instances": c.rendered_instances,
        "visible_mesh_instances": c.visible_mesh_instances,
        "hidden_instances": c.hidden_instances,
        "unplaced_meshes_rendered": c.unplaced_meshes_rendered,
        "unrendered_point_primitives": c.unrendered_point_primitives,
        "unrendered_points": c.unrendered_points,
        "unrendered_line_primitives": c.unrendered_line_primitives,
        "unrendered_line_segments": c.unrendered_line_segments,
        "skipped_degenerate_triangles": c.skipped_degenerate_triangles,
        "skipped_polygon_faces": c.skipped_polygon_faces,
        "reflected_faces": c.reflected_faces,
        "recenter_offset_world": c.recenter_offset_world,
        "covered_pixel_count": c.covered_pixel_count,
        "total_pixel_count": c.total_pixel_count,
        "backfacing_pixel_count": c.backfacing_pixel_count,
        "bounds_min": c.bounds_min,
        "bounds_max": c.bounds_max,
    })
}

fn panel_json(panel: &PanelReport) -> Value {
    json!({
        "view": panel.view.label().to_ascii_lowercase(),
        "label": panel.label,
        "x": panel.x,
        "y": panel.y,
        "width": panel.width,
        "height": panel.height,
        "covered_pixels": panel.covered_pixels,
        "backfacing_pixels": panel.backfacing_pixels,
    })
}
