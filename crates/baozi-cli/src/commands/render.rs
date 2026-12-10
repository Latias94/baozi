//! Render CPU geometry previews and write their coverage reports.

pub(super) mod textures;

use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi::CancellationToken;
use baozi::eval::ContactAuditConfig;
use baozi::eval::audit::ContactAnalysis;
use baozi::eval::preview::{
    CoverageReport, PanelReport, PreviewBudget, PreviewConfig, PreviewError, PreviewInspection,
    PreviewLayout, PreviewMode, PreviewReport, PreviewView, SectionPlaneWarning,
    render_configured_contact_preview, render_pose_preview_with_inspection,
    render_preview_with_analysis_and_inspection, render_scene_preview_with_inspection,
};
use baozi::image_codec::encode_rgba8_png;
use baozi::model::DiagnosticSeverity;
use baozi::{Scene, Severity, eval::ScenePose};
use serde::Serialize;
use serde_json::{Value, json};

use super::{
    build::assets::Resolver, contact, importer, mating, paths::same_file_path, pose, read,
    recipe_input, with_import_progress, write_import_diagnostics,
};
use crate::cli::asset_render::RenderLayout;
use crate::cli::{AssetRenderArgs, RenderMode, RenderModeArg, RenderViewArg};
use crate::output::OutputContext;

pub(super) fn run(
    args: AssetRenderArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<(), Box<dyn Error>> {
    let config = args.preview_config()?;
    let modes = unique_modes(&args.modes);
    let compile_options = recipe_input::FileCompileOptions {
        budget: args.compile_budget.model_budget(),
        quality: args.quality,
        ..Default::default()
    };
    let section_plane = args.section_plane;
    let args = args.asset;
    let progress = args.progress && !output.quiet();
    let limits = (&args.import.limits).into();
    let (scene, format, contacts, inputs) = if crate::cli::is_recipe(&args.input) {
        if args.scene.is_some() {
            return Err("--scene requires a glTF, GLB, or VRM input".into());
        }
        if progress {
            OutputContext::progress("render", "compile recipe", None);
        }
        let path = fs::canonicalize(&args.input)
            .map_err(|error| format!("open recipe {}: {error}", args.input.display()))?;
        let root = path
            .parent()
            .ok_or("recipe has no parent directory")?
            .to_owned();
        let strict = args
            .import
            .strict
            .then(|| args.import.gltf_strict_preset.unwrap_or_default());
        let mut resolver =
            Resolver::new(root, path.clone(), strict, cancellation)?.with_limits(limits);
        let (compiled, _) = recipe_input::compile_file(
            &path,
            &recipe_input::param_pairs(&args.params)?,
            &compile_options,
            &mut resolver,
            cancellation,
            &mut Default::default(),
        )?;
        if !args.json {
            write_import_diagnostics(&resolver.diagnostics, output)?;
            for diagnostic in &compiled.diagnostics {
                let severity = match diagnostic.severity {
                    DiagnosticSeverity::Info => Severity::Info,
                    _ => Severity::Warning,
                };
                output.diagnostic(
                    "model",
                    severity,
                    format_args!("{}: {}", diagnostic.code, diagnostic.message),
                )?;
            }
        }
        let contacts = modes.contains(&RenderModeArg::Contact).then(|| {
            let mut contacts = ContactAuditConfig::default();
            contacts.mating_exemptions = compiled
                .mating_relations
                .into_iter()
                .map(mating::exemption)
                .collect();
            contacts.read_scene_metadata_exemptions = false;
            contacts
        });
        (
            compiled.scene,
            recipe_input::format(&args.input).id,
            contacts,
            resolver.into_resolved_inputs(),
        )
    } else {
        let importer = with_import_progress(
            importer(
                args.import.strict,
                args.import.gltf_strict_preset,
                limits,
                args.scene,
                cancellation,
            ),
            progress,
        );
        let imported = read(&importer, &args.input, args.scene, !args.json, output)?;
        (
            imported.scene,
            imported.format.id,
            None,
            vec![args.input.clone()],
        )
    };
    let scene = &scene;
    let pose = args
        .pose_at
        .map(|seconds| {
            if progress {
                OutputContext::progress("render", "evaluate pose", None);
            }
            pose::sample(scene, seconds, args.clip.as_deref(), cancellation)
                .map(|sample| sample.pose)
                .map_err(|error| format!("sample {} at {seconds}s: {error}", args.input.display()))
        })
        .transpose()?;

    let mut inspection = args.inspection.preview_inspection();
    inspection.section_plane = section_plane;
    let mut planned = Vec::with_capacity(modes.len());
    let multiple = modes.len() > 1;
    reject_parent_traversal(&args.output, "render")?;
    for mode in modes {
        let mode_name = mode.as_str();
        let path = output_path(&args.output, mode_name, multiple)?;
        let destination = checked_png_path(&path)?;
        for input in &inputs {
            if same_file_path(input, &destination)? {
                return Err(format!(
                    "refusing to overwrite input asset {} with rendered PNG {}",
                    input.display(),
                    path.display()
                )
                .into());
            }
        }
        planned.push((mode, mode_name, path, destination));
    }
    let mut outputs = Vec::new();
    let mut diagnostics = Vec::new();
    for (mode, mode_name, path, destination) in planned {
        let config = config.with_mode(mode.into());
        if progress {
            OutputContext::progress("render", mode_name, None);
        }
        let (bytes, report) = encode_preview(
            scene,
            pose.as_ref(),
            &config,
            &inspection,
            contacts.as_ref(),
            None,
            cancellation,
        )
        .map_err(|error| format!("render {} ({mode_name}): {error}", args.input.display()))?;
        if cancellation.is_cancelled() {
            return Err(PreviewError::Cancelled.into());
        }
        if diagnostics.is_empty()
            && let Some(warning) = section_plane.and_then(|plane| {
                plane.outside_bounds(
                    &report.coverage,
                    scene.space.unit_scale_to_meters.unwrap_or(1.0),
                )
            })
        {
            diagnostics.push(section_diagnostic(warning, args.json, output)?);
        }
        write_png(&destination, &bytes)?;
        if args.json {
            outputs.push(output_json(mode_name, &path, bytes.len(), &report));
        } else if !output.quiet() {
            write_summary(output, &path, bytes.len(), &report)?;
        }
    }
    if progress {
        OutputContext::progress("render", "complete", Some(1.0));
    }
    if args.json {
        output.json(&RenderReport {
            input: args.input.to_string_lossy(),
            format,
            pose_at: args.pose_at,
            outputs,
            diagnostics,
        })?;
    }
    Ok(())
}

pub(super) fn section_diagnostic(
    warning: SectionPlaneWarning,
    json_output: bool,
    output: &mut OutputContext,
) -> io::Result<Value> {
    if !json_output {
        output.diagnostic(
            "render",
            Severity::Warning,
            format_args!("warning[{}]: {warning}", warning.code),
        )?;
    }
    let mut diagnostic = serde_json::to_value(warning)?;
    diagnostic["message"] = json!(warning.to_string());
    Ok(diagnostic)
}

impl AssetRenderArgs {
    fn preview_config(&self) -> Result<PreviewConfig, PreviewError> {
        let args = &self.asset;
        let config = preview_config(self.layout, self.view, args.inspection.orbit, args.size)?;
        Ok(config
            .with_budget(preview_budget(
                args.max_triangles,
                args.import.limits.max_vertices,
                args.max_instances,
                args.max_memory_mb,
            ))
            .with_show_grid(!args.no_grid)
            .with_show_overlay(!args.no_overlay)
            .with_ssao(args.ssao)
            .with_show_dimensions(args.show_dimensions)
            .with_show_vlm_hud(self.vlm_hud)
            .with_highlight_backfaces(!args.no_backface_highlight)
            .with_shading_style(self.shading.into())
            .with_studio_ibl(args.inspection.studio_ibl))
    }
}

pub(super) fn preview_budget(
    triangles: Option<usize>,
    vertices: Option<usize>,
    instances: Option<usize>,
    memory_mb: Option<usize>,
) -> PreviewBudget {
    let defaults = PreviewBudget::default();
    defaults
        .with_max_triangles(triangles.unwrap_or(defaults.max_triangles))
        .with_max_vertices(vertices.unwrap_or(defaults.max_vertices))
        .with_max_instances(instances.unwrap_or(defaults.max_instances))
        .with_max_memory_bytes(memory_mb.map_or(defaults.max_memory_bytes, |mb| {
            mb.saturating_mul(1024 * 1024)
        }))
}

pub(super) fn preview_config(
    layout: Option<RenderLayout>,
    view: Option<RenderViewArg>,
    orbit: Option<[f64; 2]>,
    size: Option<u32>,
) -> Result<PreviewConfig, PreviewError> {
    let view = orbit
        .map(|[azimuth, elevation]| PreviewView::orbit_deg(azimuth, elevation))
        .transpose()?
        .or_else(|| view.map(Into::into));
    let config = match layout {
        Some(RenderLayout::Quad) => PreviewConfig::default(),
        Some(RenderLayout::OrthoQuad) => {
            PreviewConfig::default().with_layout(PreviewLayout::OrthoQuad)
        }
        Some(RenderLayout::Single) => PreviewConfig::single(view.unwrap_or(PreviewView::Iso)),
        None => view.map_or_else(PreviewConfig::default, PreviewConfig::single),
    };
    Ok(match size {
        Some(size) => config.with_width(size).with_height(size),
        None => config,
    })
}

pub(super) fn unique_modes<T: Copy + PartialEq>(requested: &[T]) -> Vec<T> {
    let mut modes = Vec::new();
    for &mode in requested {
        if !modes.contains(&mode) {
            modes.push(mode);
        }
    }
    modes
}

pub(super) fn encode_preview(
    scene: &Scene,
    pose: Option<&ScenePose>,
    config: &PreviewConfig,
    inspection: &PreviewInspection,
    contacts: Option<&ContactAuditConfig>,
    analysis: Option<&ContactAnalysis>,
    cancellation: &CancellationToken,
) -> Result<(Vec<u8>, PreviewReport), Box<dyn Error>> {
    let contact_mode = config.mode == PreviewMode::Contact;
    let analysis = analysis
        .filter(|_| contact_mode || (config.show_vlm_hud && config.mode != PreviewMode::Depth));
    let rendered = if contact_mode && analysis.is_none() {
        let defaults = ContactAuditConfig::default();
        render_configured_contact_preview(
            scene,
            pose,
            config,
            contacts.unwrap_or(&defaults),
            inspection,
            Some(cancellation),
        )
    } else {
        let mut remaining = config.budget.max_memory_bytes;
        let textures = textures::decode_with_remaining(
            scene,
            pose,
            config.mode,
            &mut remaining,
            cancellation,
        )?;
        match (analysis, pose) {
            (Some(analysis), pose) => render_preview_with_analysis_and_inspection(
                scene,
                pose,
                config,
                &textures,
                analysis,
                inspection,
                Some(cancellation),
            ),
            (None, Some(pose)) => render_pose_preview_with_inspection(
                scene,
                pose,
                config,
                &textures,
                inspection,
                Some(cancellation),
            ),
            (None, None) => render_scene_preview_with_inspection(
                scene,
                config,
                &textures,
                inspection,
                Some(cancellation),
            ),
        }
    }?;
    let image = &rendered.image;
    let bytes = encode_rgba8_png(image.width, image.height, &image.rgba)?;
    Ok((bytes, rendered.report))
}

impl RenderMode {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Clay => "clay",
            Self::Normals => "normals",
            Self::Wireframe => "wireframe",
            Self::Meshlets => "meshlets",
            Self::Albedo => "albedo",
            Self::Shaded => "shaded",
            Self::Contact => "contact",
            Self::PartId => "part-id",
            Self::Depth => "depth",
        }
    }
}

impl RenderModeArg {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::EdgeHighlight => "edge-highlight",
            _ => self.legacy().as_str(),
        }
    }
}

impl From<RenderModeArg> for PreviewMode {
    fn from(mode: RenderModeArg) -> Self {
        if mode == RenderModeArg::EdgeHighlight {
            return Self::EdgeHighlight;
        }
        match mode.legacy() {
            RenderMode::Clay => Self::Clay,
            RenderMode::Normals => Self::Normals,
            RenderMode::Wireframe => Self::Wireframe,
            RenderMode::Meshlets => Self::Meshlets,
            RenderMode::Albedo => Self::Albedo,
            RenderMode::Shaded => Self::Shaded,
            RenderMode::Contact => Self::Contact,
            RenderMode::PartId => Self::PartId,
            RenderMode::Depth => Self::Depth,
        }
    }
}

impl From<RenderViewArg> for PreviewView {
    fn from(view: RenderViewArg) -> Self {
        match view {
            RenderViewArg::Iso => Self::Iso,
            RenderViewArg::IsoBack => Self::IsoBack,
            RenderViewArg::Front => Self::Front,
            RenderViewArg::Back => Self::Back,
            RenderViewArg::Left => Self::Left,
            RenderViewArg::Right => Self::Right,
            RenderViewArg::Top => Self::Top,
            RenderViewArg::Bottom => Self::Bottom,
        }
    }
}

pub(super) fn output_path(
    path: &Path,
    mode: &str,
    multiple: bool,
) -> Result<PathBuf, Box<dyn Error>> {
    if !multiple {
        return Ok(path.to_owned());
    }
    if path
        .as_os_str()
        .as_encoded_bytes()
        .last()
        .is_some_and(|byte| matches!(byte, b'/' | b'\\'))
        || path.is_dir()
    {
        #[cfg(unix)]
        let path = trim_backslash_marker(path);
        return Ok(path.join(format!("{mode}.png")));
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

#[cfg(unix)]
fn trim_backslash_marker(path: &Path) -> &Path {
    use std::os::unix::ffi::OsStrExt;

    let bytes = path.as_os_str().as_bytes();
    let end = bytes
        .iter()
        .rposition(|&byte| byte != b'\\')
        .map_or(0, |index| index + 1);
    Path::new(std::ffi::OsStr::from_bytes(&bytes[..end]))
}

fn reject_parent_traversal(path: &Path, operation: &str) -> io::Result<()> {
    // Windows can collapse `..` when making a path absolute.
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(io::Error::other(format!(
            "parent traversal in {operation} output {}",
            path.display()
        )));
    }
    Ok(())
}

fn checked_png_path(path: &Path) -> io::Result<PathBuf> {
    checked_output_path(path, "render")
}

pub(super) fn checked_output_path(path: &Path, operation: &str) -> io::Result<PathBuf> {
    reject_parent_traversal(path, operation)?;
    let spelling = path.as_os_str().as_encoded_bytes();
    if !path.file_name().is_some_and(|name| {
        spelling.ends_with(name.as_encoded_bytes()) && !spelling.ends_with(b"\\")
    }) {
        return Err(io::Error::other(format!(
            "expected an output filename for {}",
            path.display()
        )));
    }

    let absolute = std::path::absolute(path)?;
    #[cfg(target_os = "macos")]
    let absolute = resolve_system_temp_alias(absolute);

    // Inspect prefixes from the root down using their native spelling. Components
    // remove trailing separators that could make symlink_metadata follow a link.
    let ancestors: Vec<_> = absolute.components().as_path().ancestors().collect();
    for (index, current) in ancestors.into_iter().enumerate().rev() {
        if current.file_name().is_none() {
            continue;
        }
        match fs::symlink_metadata(current) {
            Ok(next) if is_redirect(&next) => {
                return Err(io::Error::other(format!(
                    "symlink or reparse point in {operation} output {}",
                    current.display()
                )));
            }
            Ok(next) if index == 0 && !next.is_file() => {
                return Err(io::Error::other(format!(
                    "output is not a regular file: {}",
                    current.display()
                )));
            }
            Ok(next) if index != 0 && !next.is_dir() => {
                return Err(io::Error::other(format!(
                    "expected a {operation} output directory at {}",
                    current.display()
                )));
            }
            Ok(_) => {}
            // Descendants of a missing component cannot yet exist.
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("inspect {operation} output {}: {error}", current.display()),
                ));
            }
        }
    }
    Ok(absolute)
}

fn is_redirect(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    metadata.is_symlink()
}

#[cfg(target_os = "macos")]
fn resolve_system_temp_alias(path: PathBuf) -> PathBuf {
    // macOS exposes these root aliases for system temporary directories. Check
    // their expected targets and inspect the physical path's components as usual.
    for (alias, target) in [("/tmp", "/private/tmp"), ("/var", "/private/var")] {
        if let Ok(suffix) = path.strip_prefix(alias)
            && fs::read_link(alias).is_ok_and(|link| Path::new("/").join(link) == Path::new(target))
        {
            return Path::new(target).join(suffix);
        }
    }
    path
}

fn write_png(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT_TMP: AtomicUsize = AtomicUsize::new(0);
    let path = checked_png_path(path)?;
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("missing render output directory"))?;
    fs::create_dir_all(dir).map_err(|error| {
        io::Error::other(format!(
            "create output directory {}: {error}",
            dir.display()
        ))
    })?;
    let pid = std::process::id();
    let (mut file, tmp_path) = loop {
        checked_png_path(&path)?;
        let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let candidate = dir.join(format!(".baozi-render-{pid}-{seq}.tmp"));
        // Exclusive creation also rejects a symlink at the temporary filename.
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (file, candidate),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(io::Error::other(format!(
                    "create temporary PNG {}: {error}",
                    candidate.display()
                )));
            }
        }
    };
    let write_result = file.write_all(bytes).and_then(|()| file.flush());
    drop(file);
    let result = write_result
        .map_err(|error| io::Error::other(format!("write PNG {}: {error}", path.display())))
        .and_then(|()| {
            // Path-based std operations resolve the names again after these checks.
            checked_png_path(&tmp_path)?;
            checked_png_path(&path)?;
            fs::rename(&tmp_path, &path).map_err(|error| {
                io::Error::other(format!("replace PNG {}: {error}", path.display()))
            })
        });
    if result.is_err() && checked_png_path(&tmp_path).is_ok() {
        let _ = fs::remove_file(tmp_path);
    }
    result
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
    diagnostics: Vec<Value>,
}

pub(super) fn output_json(mode: &str, path: &Path, bytes: usize, report: &PreviewReport) -> Value {
    let layout = match report.layout {
        PreviewLayout::Quad => "quad",
        PreviewLayout::OrthoQuad => "ortho-quad",
        PreviewLayout::Single(_) => "single",
        _ => "unknown",
    };
    let mut output = json!({
        "mode": mode,
        "path": path.to_string_lossy(),
        "width": report.width,
        "height": report.height,
        "bytes": bytes,
        "layout": layout,
        "coverage": coverage_json(&report.coverage),
        "panels": report.panels.iter().map(panel_json).collect::<Vec<_>>(),
    });
    if report.mode == PreviewMode::Shaded {
        let coverage = &mut output["coverage"];
        coverage["fallback_normal_triangles"] = json!(report.coverage.fallback_normal_triangles);
        coverage["fallback_tangent_triangles"] = json!(report.coverage.fallback_tangent_triangles);
        coverage["approximated_material_triangles"] =
            json!(report.coverage.approximated_material_triangles);
    }
    if let Some(contacts) = &report.contacts {
        output["contacts"] = contact::report_json(contacts);
    }
    output
}

fn coverage_json(c: &CoverageReport) -> Value {
    json!({
        "is_empty_scene": c.is_empty_scene,
        "rendered_triangles": c.rendered_triangles,
        "textured_triangles": c.textured_triangles,
        "fallback_texture_triangles": c.fallback_texture_triangles,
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
        "section_cap_pixels": c.section_cap_pixels,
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
