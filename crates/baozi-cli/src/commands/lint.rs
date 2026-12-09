//! Audit scene delivery and include losses from a lenient, in-memory export.

use std::error::Error;
use std::fs;
use std::io::{self, Write};

use baozi::eval::ContactAuditReport;
use baozi::eval::EvalError;
use baozi::eval::audit::{
    AuditConfig, AuditFinding, AuditMetrics, AuditSeverity, AuditSourceFormat, AuditTarget,
    ContactAuditConfig, ImageAuditEntry, ImageAuditInput, KinematicSweepReport, audit_scene,
    audit_scene_at_pose,
};
use baozi::export::formats::gltf::{GltfBufferLayout, GltfImageLayout};
use baozi::export::{ExportErrorKind, ExportMode, Exporter};
use baozi::image_codec::inspect_image_data;
use baozi::import::Severity;
use baozi::model::{DiagnosticSeverity, ModelDiagnostic};
use baozi::scene::ImageData;
use baozi::{CancellationToken, Scene};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};

use super::{
    Outcome, build::assets::Resolver, contact, format_preserves_physics, importer, mating, pose,
    read, recipe_input, sweep, with_collision_geometry, with_import_progress,
    write_import_diagnostics,
};
use crate::cli::{EngineTarget, ExportFormatArg, FailOn, LintArgs};
use crate::output::OutputContext;

pub(super) fn run(
    args: LintArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    let contacts = args.contacts.config();
    run_with_contacts(args, cancellation, output, contacts, |output, report| {
        output.json(report)
    })
}

pub(super) fn run_with_contacts(
    args: LintArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
    mut contacts: ContactAuditConfig,
    write_json: impl FnOnce(&mut OutputContext, &LintReport<'_>) -> io::Result<()>,
) -> Result<Outcome, Box<dyn Error>> {
    let progress = args.progress && !output.quiet();
    let (scene, format, import_diagnostics, model_diagnostics) =
        if crate::cli::is_recipe(&args.input) {
            if args.scene.is_some() {
                return Err("--scene requires a glTF, GLB, or VRM input".into());
            }
            let path = fs::canonicalize(&args.input)?;
            let root = path
                .parent()
                .ok_or("recipe has no parent directory")?
                .to_owned();
            let strict = args
                .import
                .strict
                .then(|| args.import.gltf_strict_preset.unwrap_or_default());
            let mut resolver = Resolver::new(root, path.clone(), strict, cancellation)?
                .with_limits((&args.import.limits).into());
            let (compiled, _) = recipe_input::compile_file(
                &path,
                &recipe_input::param_pairs(&args.params)?,
                &recipe_input::FileCompileOptions {
                    quality: args.quality,
                    ..Default::default()
                },
                &mut resolver,
                cancellation,
                &mut Default::default(),
            )?;
            contacts
                .mating_exemptions
                .extend(compiled.mating_relations.into_iter().map(mating::exemption));
            contacts.read_scene_metadata_exemptions = false;
            if !args.json {
                write_import_diagnostics(&resolver.diagnostics, output)?;
            }
            (
                compiled.scene,
                recipe_input::format(&args.input).id,
                resolver.diagnostics,
                compiled.diagnostics,
            )
        } else {
            let mut importer = importer(
                args.import.strict,
                args.import.gltf_strict_preset,
                (&args.import.limits).into(),
                args.scene,
                cancellation,
            );
            if args.sweep.kinematic_sweep
                || args.for_export.is_some_and(format_preserves_physics)
                || (contacts.enabled && contacts.role_filter.is_none())
                || matches!(
                    contacts.role_filter,
                    Some(
                        baozi::scene::GeometryRoleFilter::CollisionOnly
                            | baozi::scene::GeometryRoleFilter::All
                    )
                )
            {
                importer = with_collision_geometry(importer);
            }
            if args.ignore_baozi_extras {
                importer = super::inspect::ignore_baozi_extras(importer);
            }
            let importer = with_import_progress(importer, progress);
            let imported = read(&importer, &args.input, args.scene, !args.json, output)?;
            (
                imported.scene,
                imported.format.id,
                imported.diagnostics,
                Vec::new(),
            )
        };
    let scene = &scene;
    if progress {
        OutputContext::progress("lint", "audit", None);
    }
    let mut config = AuditConfig::for_target(args.target.map_or(AuditTarget::None, Into::into))
        .with_source_format(match format {
            "3mf" => AuditSourceFormat::ThreeMf,
            "stl" => AuditSourceFormat::Stl,
            "usd" => AuditSourceFormat::Usd,
            _ => AuditSourceFormat::Other,
        })
        .with_max_texture_dimension(args.max_texture_size);
    config.contacts = contacts;
    let mut image_inputs = Vec::new();
    image_inputs.try_reserve_exact(scene.images.len())?;
    for image in &scene.images {
        if cancellation.is_cancelled() {
            return Err(EvalError::Cancelled.into());
        }
        image_inputs.push(image_input(&image.data));
    }
    let audited = if let Some(seconds) = args.pose_at {
        let sample = pose::sample(scene, seconds, args.clip.as_deref(), cancellation)
            .map_err(|error| format!("sample {} at {seconds}s: {error}", args.input.display()))?;
        audit_scene_at_pose(
            scene,
            &sample.pose,
            &config,
            Some(&image_inputs),
            Some(cancellation),
        )
    } else {
        audit_scene(scene, &config, Some(&image_inputs), Some(cancellation))
    }
    .map_err(|error| format!("audit {}: {error}", args.input.display()))?;

    let mut findings: Vec<_> = import_diagnostics
        .into_iter()
        .map(|diagnostic| Finding {
            severity: match diagnostic.severity {
                Severity::Warning => AuditSeverity::Warning,
                Severity::Info => AuditSeverity::Info,
                _ => AuditSeverity::Error,
            },
            code: diagnostic.code.into(),
            message: diagnostic.message,
            metric: None,
            hint: None,
            suggested_render_args: None,
        })
        .collect();
    let import_count = findings.len();
    findings.extend(model_diagnostics.into_iter().map(Finding::from));
    findings.extend(audit_findings(audited.findings, audited.contacts.as_ref()));
    let kinematic_sweep = sweep::run(
        &args.sweep,
        scene,
        &config.contacts,
        cancellation,
        &mut findings,
    )?;
    let simulation = args
        .for_export
        .map(|format| simulate_export(scene, format, cancellation, progress, &mut findings))
        .transpose()?;
    let summary = Summary::from_findings(&findings);
    let passed = !findings
        .iter()
        .any(|finding| args.fail_on.reached(finding.severity));

    if progress {
        OutputContext::progress("lint", "complete", Some(1.0));
    }
    if args.json {
        let report = LintReport {
            input: args.input.to_string_lossy(),
            format,
            target: audited.target.as_str(),
            pose_at: args.pose_at,
            fail_on: args.fail_on,
            passed,
            summary,
            metrics: metrics_json(&audited.metrics),
            images: audited.images.iter().map(image_json).collect(),
            findings,
            contacts: audited.contacts.as_ref().map(contact::report_json),
            kinematic_sweep,
            export_simulation: simulation,
        };
        write_json(output, &report)?;
    } else if output.quiet() {
        for finding in &findings[import_count..] {
            if finding.severity == AuditSeverity::Error {
                output.error(format_args!("lint[{}]: {}", finding.code, finding.message));
                if let Some(hint) = &finding.hint {
                    output.error(hint);
                }
            }
        }
    } else {
        let status = if passed { "Passed" } else { "Failed" };
        output.heading(
            status,
            format_args!(
                " {} ({}, target {})",
                args.input.display(),
                format,
                audited.target.as_str()
            ),
        )?;
        writeln!(
            output.stdout(),
            "  {} error(s), {} warning(s), {} info(s)",
            summary.errors,
            summary.warnings,
            summary.infos
        )?;
        if let Some(report) = &kinematic_sweep {
            writeln!(output.stdout(), "  {}", sweep::summary(report))?;
        }
        if let Some(simulation) = simulation {
            writeln!(
                output.stdout(),
                "  {} export: {} bytes, {} sidecar(s), {} diagnostic(s), {} unexpected",
                simulation.format,
                simulation.output_bytes,
                simulation.sidecar_count,
                simulation.total_diagnostics,
                simulation.unexpected_loss_count
            )?;
        }
        for finding in &findings[import_count..] {
            writeln!(
                output.stdout(),
                "{}[{}]: {}",
                finding.severity.as_str(),
                finding.code,
                finding.message
            )?;
            if let Some(hint) = &finding.hint {
                writeln!(output.stdout(), "  {hint}")?;
            }
        }
    }
    Ok(if passed {
        Outcome::Success
    } else {
        Outcome::Failed
    })
}

pub(super) fn audit_findings(
    findings: Vec<AuditFinding>,
    contacts: Option<&ContactAuditReport>,
) -> impl Iterator<Item = Finding> + '_ {
    findings.into_iter().map(move |entry| {
        let mut finding = Finding::from(entry);
        if finding.code == "contact.intersecting"
            && let Some(report) = contacts
        {
            finding.hint = contact::intersection_details(report);
        }
        finding
    })
}

impl From<EngineTarget> for AuditTarget {
    fn from(target: EngineTarget) -> Self {
        match target {
            EngineTarget::Unity => Self::Unity,
            EngineTarget::Unreal => Self::Unreal,
            EngineTarget::Godot => Self::Godot,
            EngineTarget::Bevy => Self::Bevy,
            EngineTarget::Web => Self::Web,
        }
    }
}

impl FailOn {
    pub(super) fn reached(self, severity: AuditSeverity) -> bool {
        let threshold = match self {
            Self::Error => AuditSeverity::Error,
            Self::Warning => AuditSeverity::Warning,
            Self::Info => AuditSeverity::Info,
        };
        severity >= threshold
    }
}

pub(super) fn image_input(data: &ImageData) -> ImageAuditInput {
    let metadata = inspect_image_data(data);
    let mut input = ImageAuditInput::new(metadata.encoded_bytes)
        .with_format(metadata.format.as_str())
        .with_external_uri(metadata.is_external_uri)
        .with_ktx2(metadata.is_ktx2);
    if let Some((width, height)) = metadata.width.zip(metadata.height) {
        input = input.with_dimensions(width, height);
    }
    input
}

#[derive(Serialize)]
pub(super) struct LintReport<'a> {
    input: std::borrow::Cow<'a, str>,
    format: &'static str,
    target: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pose_at: Option<f64>,
    fail_on: FailOn,
    passed: bool,
    summary: Summary,
    metrics: Value,
    images: Vec<Value>,
    findings: Vec<Finding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    contacts: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kinematic_sweep: Option<KinematicSweepReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    export_simulation: Option<ExportSimulation>,
}

#[derive(Serialize)]
pub(super) struct Finding {
    #[serde(serialize_with = "severity_json")]
    pub(super) severity: AuditSeverity,
    pub(super) code: std::borrow::Cow<'static, str>,
    pub(super) message: String,
    pub(super) metric: Option<f64>,
    pub(super) hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) suggested_render_args: Option<Vec<String>>,
}

impl From<AuditFinding> for Finding {
    fn from(finding: AuditFinding) -> Self {
        let suggested_render_args = finding
            .witness_m
            .and_then(|point| witness_render_args(finding.code, point));
        Self {
            severity: finding.severity,
            code: finding.code.into(),
            message: finding.message,
            metric: finding.metric,
            hint: finding.hint,
            suggested_render_args,
        }
    }
}

impl From<ModelDiagnostic> for Finding {
    fn from(diagnostic: ModelDiagnostic) -> Self {
        let suggested_render_args = model_render_args(&diagnostic.code);
        Self {
            severity: match diagnostic.severity {
                DiagnosticSeverity::Info => AuditSeverity::Info,
                _ => AuditSeverity::Warning,
            },
            code: diagnostic.code.into(),
            message: diagnostic.message,
            metric: None,
            hint: None,
            suggested_render_args,
        }
    }
}

pub(super) fn model_render_args(code: &str) -> Option<Vec<String>> {
    (code == "geometry.disconnected_solid_islands").then(|| {
        // Island centers describe definition-local geometry, which may have multiple placements.
        ["--mode", "shaded", "--layout", "ortho-quad", "--vlm-hud"]
            .map(str::to_owned)
            .to_vec()
    })
}

fn witness_render_args(code: &str, point: [f64; 3]) -> Option<Vec<String>> {
    if !point.into_iter().all(f64::is_finite) {
        return None;
    }
    if code == "contact.intersecting" {
        return Some(
            ["--mode", "contact", "--vlm-hud"]
                .map(str::to_owned)
                .to_vec(),
        );
    }
    Some(vec![
        "--mode".into(),
        "shaded".into(),
        "--section-plane".into(),
        format!("+z={}mm", point[2] * 1000.0),
        "--vlm-hud".into(),
    ])
}

fn severity_json<S: Serializer>(value: &AuditSeverity, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(value.as_str())
}

#[derive(Default, Serialize)]
pub(super) struct Summary {
    errors: usize,
    warnings: usize,
    infos: usize,
}

impl Summary {
    pub(super) fn from_findings(findings: &[Finding]) -> Self {
        let mut summary = Self::default();
        for finding in findings {
            match finding.severity {
                AuditSeverity::Error => summary.errors += 1,
                AuditSeverity::Warning => summary.warnings += 1,
                _ => summary.infos += 1,
            }
        }
        summary
    }
}

#[derive(Serialize)]
struct ExportSimulation {
    format: &'static str,
    output_bytes: usize,
    sidecar_count: usize,
    total_diagnostics: usize,
    unexpected_loss_count: usize,
    diagnostics: Vec<ExportDiagnostic>,
}

#[derive(Serialize)]
struct ExportDiagnostic {
    code: &'static str,
    message: String,
    expected: bool,
}

fn simulate_export(
    scene: &Scene,
    format: ExportFormatArg,
    cancellation: &CancellationToken,
    progress: bool,
    findings: &mut Vec<Finding>,
) -> Result<ExportSimulation, Box<dyn Error>> {
    let ext = format.extension();
    let mut exporter = Exporter::default()
        .with_cancellation(cancellation.clone())
        .with_mode(ExportMode::Lenient)
        .with_max_diagnostics(usize::MAX)
        .with_option(GltfBufferLayout::Embedded)
        .with_option(GltfImageLayout::EmbeddedInBuffer);
    if progress {
        exporter = exporter.with_progress(|event| {
            OutputContext::progress("export", event.stage, event.fraction);
        });
    }
    let (output_bytes, sidecar_count, diagnostics) =
        match exporter.export_to_memory(&format!("lint.{ext}"), scene) {
            Ok((assets, report)) => {
                let diagnostics = report
                    .diagnostics
                    .into_iter()
                    .map(|diagnostic| {
                        let expected = diagnostic.informational
                            || expected_loss(format, diagnostic.code, &diagnostic.message);
                        let (severity, code, message) = if diagnostic.informational {
                            (
                                AuditSeverity::Info,
                                diagnostic.code,
                                diagnostic.message.clone(),
                            )
                        } else {
                            let (severity, code) = if expected {
                                (AuditSeverity::Info, "export.expected_loss")
                            } else {
                                (AuditSeverity::Warning, "export.unexpected_loss")
                            };
                            (
                                severity,
                                code,
                                format!("{}: {}", diagnostic.code, diagnostic.message),
                            )
                        };
                        findings.push(Finding {
                            severity,
                            code: code.into(),
                            message,
                            metric: None,
                            hint: None,
                            suggested_render_args: None,
                        });
                        ExportDiagnostic {
                            code: diagnostic.code,
                            message: diagnostic.message,
                            expected,
                        }
                    })
                    .collect();
                (assets.primary.len(), assets.sidecars.len(), diagnostics)
            }
            Err(error) if matches!(error.kind(), ExportErrorKind::Cancelled) => {
                return Err(error.into());
            }
            Err(error) => {
                let code = error.code();
                let message = error.to_string();
                findings.push(Finding {
                    severity: AuditSeverity::Error,
                    code: "export.simulation_failed".into(),
                    message: format!("{code}: {message}"),
                    metric: None,
                    hint: None,
                    suggested_render_args: None,
                });
                (
                    0,
                    0,
                    vec![ExportDiagnostic {
                        code,
                        message,
                        expected: false,
                    }],
                )
            }
        };
    Ok(ExportSimulation {
        format: ext,
        output_bytes,
        sidecar_count,
        total_diagnostics: diagnostics.len(),
        unexpected_loss_count: diagnostics
            .iter()
            .filter(|diagnostic| !diagnostic.expected)
            .count(),
        diagnostics,
    })
}

fn expected_loss(format: ExportFormatArg, code: &str, message: &str) -> bool {
    use ExportFormatArg::{Obj, Ply, Stl, ThreeMf};

    if matches!(format, Obj) {
        return matches!(
            code,
            "export.attachments" | "export.deformation" | "export.variants"
        );
    }
    if matches!(format, ThreeMf) && code == "3mf.uv_channels" {
        return !message.contains("has no matching UV channel");
    }
    // Only known representation limits are expected. Geometry losses and new codes stay visible.
    matches!(format, Stl | Ply | ThreeMf)
        && matches!(
            code,
            "export.attachments"
                | "export.deformation"
                | "export.variants"
                | "stl.materials"
                | "stl.attributes"
                | "stl.normals"
                | "stl.space"
                | "stl.hierarchy"
                | "stl.names"
                | "ply.materials"
                | "ply.names"
                | "ply.space"
                | "ply.tangents"
                | "ply.smoothing_groups"
                | "3mf.animations"
                | "3mf.skins"
                | "3mf.morph_targets"
                | "3mf.cameras"
                | "3mf.lights"
                | "3mf.material_variants"
                | "3mf.material_lobes"
                | "3mf.material_name"
                | "3mf.double_sided"
                | "3mf.alpha_mode"
                | "3mf.property_layers"
                | "3mf.mixed_properties"
                | "3mf.unused_resources"
                | "3mf.texture_binding"
                | "3mf.texture_transform"
                | "3mf.texture_name"
                | "3mf.unknown_uv_origin"
                | "3mf.image"
                | "3mf.image_name"
                | "3mf.sampler"
                | "3mf.sampler_metadata"
        )
}

pub(super) fn metrics_json(m: &AuditMetrics) -> Value {
    json!({
        "stored_vertices": m.stored_vertices,
        "stored_triangles": m.stored_triangles,
        "evaluated_vertices": m.evaluated_vertices,
        "evaluated_triangles": m.evaluated_triangles,
        "mesh_count": m.mesh_count,
        "instance_count": m.instance_count,
        "material_count": m.material_count,
        "image_count": m.image_count,
        "total_image_bytes": m.total_image_bytes,
        "is_watertight": m.is_watertight,
        "boundary_edges": m.boundary_edges,
        "non_manifold_edges": m.non_manifold_edges,
        "non_manifold_vertices": m.non_manifold_vertices,
        "inconsistent_winding_edges": m.inconsistent_winding_edges,
        "degenerate_triangles": m.degenerate_triangles,
        "duplicate_triangles": m.duplicate_triangles,
        "surface_area": m.surface_area,
        "signed_volume": m.signed_volume,
        "unit_scale_to_meters": m.unit_scale_to_meters,
        "bounds_min_meters": m.bounds_min_meters,
        "bounds_max_meters": m.bounds_max_meters,
        "extents_meters": m.extents_meters,
        "min_up_meters": m.min_up_meters,
        "max_extent_meters": m.max_extent_meters,
    })
}

pub(super) fn image_json(image: &ImageAuditEntry) -> Value {
    json!({
        "index": image.index,
        "name": image.name,
        "format": image.format,
        "width": image.width,
        "height": image.height,
        "encoded_bytes": image.encoded_bytes,
        "is_external_uri": image.is_external_uri,
        "is_ktx2": image.is_ktx2,
        "is_power_of_two": image.is_power_of_two,
        "usages": image.usages,
    })
}
