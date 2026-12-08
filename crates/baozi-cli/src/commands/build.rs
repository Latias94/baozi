//! Compile recipes, condition the final scene, and publish the complete build.

pub(super) mod assets;
mod cleanup;
mod input;
mod preview;
mod publish;
pub(super) mod quality;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use baozi::eval::audit::{
    AuditConfig, AuditSeverity, AuditTarget, ContactAnalysis, analyze_pose_contacts,
    analyze_scene_contacts, audit_scene, audit_scene_at_pose, audit_scene_with_contact_report,
};
use baozi::eval::{ContactAuditConfig, ScenePose};
use baozi::export::formats::gltf::{GltfBufferLayout, GltfImageLayout};
use baozi::export::{ExportMode, Exporter};
use baozi::model::csg::CsgControl;
use baozi::model::lower::validate_f32_quantization_safety;
use baozi::model::recipe::text::TextError;
use baozi::model::recipe::{ParamValue, compute_build_key};
use baozi::model::{CompileOptions, DiagnosticSeverity, ExternalCleanupReport};
use baozi::model_cleanup::CLEANUP_ADAPTER_TAG;
use baozi::postprocess::{PackUvs, UvPackDestination, UvPackScope, UvTexelDensity};
use baozi::session::GltfStrictPresetRecord;
use baozi::{CancellationToken, ImportLimits, PassContext, Scene, Severity};
use serde::Serialize;
use serde_json::{Value, json};

use super::{
    Outcome, contact, convert, lint, mating,
    paths::{FileIdentity, path_key},
    pose, recipe_input, render, summary_counts, sweep,
};
use crate::cli::{BuildArgs, BuildQuality, FailOn, RenderModeArg};
use crate::output::{OutputContext, diagnostic_json, diagnostics_json};

type PlannedFile = (PathBuf, Vec<u8>);

impl assets::Resolver<'_> {
    pub(super) fn into_resolved_inputs(self) -> Vec<PathBuf> {
        self.resolved_inputs
    }
}

#[derive(Default)]
struct BuildFindings {
    entries: Vec<lint::Finding>,
    truncated: bool,
}

impl BuildFindings {
    fn postprocess(
        &mut self,
        context: &PassContext<'_>,
        diagnostics: &mut Vec<Value>,
        output: &mut OutputContext,
    ) -> std::io::Result<()> {
        use baozi::postprocess::Severity as PassSeverity;

        let omitted = context.diagnostics_truncated().then(|| {
            self.truncated = true;
            (
                context
                    .max_dropped_severity()
                    .unwrap_or(PassSeverity::Warning),
                "build.postprocess_diagnostic_omitted",
                format!(
                    "Omitted {} delivery post-process diagnostics",
                    context.dropped_diagnostics()
                ),
            )
        });
        let retained = context.diagnostics().iter().map(|diagnostic| {
            (
                diagnostic.severity,
                diagnostic.code,
                diagnostic.message.clone(),
            )
        });
        for (severity, code, message) in retained.chain(omitted) {
            let (severity, finding_severity) = match severity {
                PassSeverity::Info => (Severity::Info, AuditSeverity::Info),
                PassSeverity::Warning => (Severity::Warning, AuditSeverity::Warning),
                PassSeverity::Error => (Severity::Error, AuditSeverity::Error),
            };
            output.diagnostic(
                "postprocess",
                severity,
                format_args!("{}[{code}]: {message}", finding_severity.as_str()),
            )?;
            diagnostics.push(diagnostic_json(severity, code, &message, None));
            self.entries.push(lint::Finding {
                severity: finding_severity,
                code: code.into(),
                message,
                metric: None,
                hint: None,
                suggested_render_args: None,
            });
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct BuildReport {
    recipe: String,
    resolved_params: BTreeMap<String, ParamValue>,
    recipe_digest: Option<String>,
    build_key: Option<String>,
    output: Option<String>,
    dry_run: bool,
    quality: BuildQuality,
    #[serde(skip_serializing_if = "Option::is_none")]
    pose_at: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    clip: Option<Value>,
    counts: BTreeMap<&'static str, usize>,
    diagnostics: Vec<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cleanup: Vec<ExternalCleanupReport>,
    lint: Option<Value>,
    renders: Vec<Value>,
    planned_files: Vec<String>,
    written_files: Vec<String>,
}

pub(super) fn run(
    args: BuildArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    let mut report = BuildReport::new(&args);
    let context = PassContext::default().with_cancellation(cancellation.clone());
    let mut result = build(&args, cancellation, context, output, &mut report);
    if let Err(error) = &result {
        let mut signed_message = None;
        let location = error.downcast_ref::<TextError>().and_then(|error| {
            if error.module_id().is_some() {
                return None;
            }
            let position = error.position?;
            let mut location = json!({
                "path": report.recipe,
                "line": position.line,
                "column": position.column,
                "byte_span": error.span.map(|span| span.start..span.end),
            });
            let iterations = error.iteration_context();
            if !iterations.is_empty() {
                let indices: Vec<_> = iterations.iter().map(|(_, value)| value).collect();
                location["loop_iterations"] = json!(indices);
                let indices = indices
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                signed_message = Some(format!(
                    "{}:{}: {} (loop iterations [{indices}])",
                    position.line, position.column, error.error
                ));
            }
            Some(location)
        });
        let message = signed_message.clone().unwrap_or_else(|| error.to_string());
        report.diagnostics.push(diagnostic_json(
            Severity::Error,
            "build.failed",
            &message,
            location,
        ));
        if let Some(message) = signed_message {
            result = Err(message.into());
        }
    }
    if args.json {
        output.json(&report)?;
    } else if result.is_ok() && !output.quiet() {
        report.write_summary(output)?;
    }
    result
}

fn build(
    args: &BuildArgs,
    cancellation: &CancellationToken,
    mut context: PassContext<'_>,
    output: &mut OutputContext,
    report: &mut BuildReport,
) -> Result<Outcome, Box<dyn Error>> {
    let asset = args
        .out()
        .map(|path| output_format(path, args))
        .transpose()?;
    let extension = asset.as_ref().map(|(_, _, extension)| extension.as_str());
    let recipe_path = (!recipe_input::is_stdin(&args.recipe))
        .then(|| fs::canonicalize(&args.recipe))
        .transpose()
        .map_err(|error| format!("open recipe {}: {error}", args.recipe.display()))?;
    if let Some(path) = args.out()
        && let Some(recipe) = &recipe_path
        && FileIdentity::read(recipe)?.aliases(&FileIdentity::read_output(path)?)
    {
        return Err(format!(
            "refusing to overwrite input recipe {}",
            args.recipe.display()
        )
        .into());
    }
    let asset_root = match &args.asset_root {
        Some(root) => fs::canonicalize(root)
            .map_err(|error| format!("open asset root {}: {error}", root.display()))?,
        None => match recipe_path.as_deref() {
            Some(recipe) => recipe
                .parent()
                .ok_or("recipe has no parent directory")?
                .to_owned(),
            None => std::env::current_dir()?.canonicalize()?,
        },
    };
    let pairs = recipe_input::param_pairs(&args.params)?;
    let strict_preset = args
        .strict
        .then(|| args.gltf_strict_preset.unwrap_or_default());
    let mut resolver = assets::Resolver::new(
        asset_root,
        recipe_path.clone().unwrap_or_else(|| args.recipe.clone()),
        strict_preset,
        cancellation,
    )?;
    if recipe_path.is_none() {
        resolver.resolved_inputs.clear(); // Stdin has no filesystem identity.
    }
    let control = CsgControl {
        cancel: Some(cancellation),
        deadline: None,
    };
    let options = CompileOptions {
        default_engine: args.engine(),
        validate_f32_export_precision: !args.no_f32_precision_check
            && extension.is_some_and(|ext| !matches!(ext, "obj" | "ply")),
        normal_weighting: args.normal_weighting.unwrap_or_default().into(),
        check_coarse_overlap: args.check_overlap,
        embed_mating_metadata: args.embed_mating_metadata,
        ..CompileOptions::default()
    };
    let compile_options = recipe_input::FileCompileOptions {
        model: options,
        budget: args.compile_budget.model_budget(),
        quality: args.quality,
    };
    let (mut compiled, uses_cleanup) = if let Some(recipe_path) = recipe_path {
        recipe_input::compile_file(
            &recipe_path,
            &pairs,
            &compile_options,
            &mut resolver,
            cancellation,
            &mut report.resolved_params,
        )?
    } else {
        input::compile_stdin(
            &pairs,
            &compile_options,
            &mut resolver,
            cancellation,
            &mut report.resolved_params,
        )?
    };
    report.cleanup = std::mem::take(&mut compiled.cleanup_reports);
    let mut extra_findings = cleanup::findings(&report.cleanup, &mut report.diagnostics, output)?;
    let (pipeline, compression, normal_handedness) =
        convert::build_delivery(args, ImportLimits::default(), &mut context);
    let mut key_options = json!({
        "format": extension,
        "target": args.target,
        "normal_handedness": normal_handedness,
        "strict": args.strict,
    });
    if let Some(preset) = strict_preset {
        key_options["gltf_strict_preset"] = json!(GltfStrictPresetRecord::from(preset));
    }
    if uses_cleanup {
        key_options["cleanup_adapter_version"] = json!(CLEANUP_ADAPTER_TAG);
    }
    if let Some((_, filename, _)) = &asset
        && matches!(extension, Some("gltf" | "obj" | "urdf" | "mjcf"))
    {
        key_options["filename"] = json!(filename);
    }
    if let Some(pack) = args.uv.pass() {
        key_options["pack_uvs"] = packing_key_options(pack)?;
    }
    report.build_key = Some(compute_build_key(
        &compiled.build_key,
        &BTreeMap::new(),
        &key_options.to_string(),
    ));
    report.recipe_digest = Some(compiled.recipe_digest);
    let mut contacts = args.contacts.config();
    if contacts.enabled
        || args.embed_mating_metadata
        || args.contact_preview()
        || args.sweep.kinematic_sweep
    {
        contacts.mating_exemptions = compiled
            .mating_relations
            .into_iter()
            .map(mating::exemption)
            .collect();
        contacts.read_scene_metadata_exemptions = false;
    }
    let mut dropped_mating = None;
    if let Some(pipeline) = pipeline {
        let dropped = mating::run_pipeline(
            &pipeline,
            &mut compiled.scene,
            &mut context,
            &mut contacts.mating_exemptions,
            cancellation,
        )?;
        if args.embed_mating_metadata {
            mating::update_metadata(&mut compiled.scene, &contacts.mating_exemptions);
        }
        if let Some(message) = mating::unmapped_message(dropped) {
            if contacts.enabled || args.sweep.kinematic_sweep {
                dropped_mating = Some(message);
            } else {
                context.warn_with_code("contact", mating::UNMAPPED_CODE, message);
            }
        }
        if options.validate_f32_export_precision {
            control.check()?;
            validate_f32_quantization_safety(&compiled.scene)?;
        }
    }
    let scene = &compiled.scene;
    report.counts = summary_counts(scene).into();
    report
        .diagnostics
        .extend(diagnostics_json(&resolver.diagnostics));
    for diagnostic in &resolver.diagnostics {
        output.diagnostic("import", diagnostic.severity, diagnostic)?;
    }
    for diagnostic in &compiled.diagnostics {
        let severity = match diagnostic.severity {
            DiagnosticSeverity::Info => Severity::Info,
            DiagnosticSeverity::Warning => Severity::Warning,
        };
        output.diagnostic(
            "model",
            severity,
            format_args!("{}: {}", diagnostic.code, diagnostic.message),
        )?;
        let mut entry = diagnostic_json(severity, &diagnostic.code, &diagnostic.message, None);
        entry["node"] = json!(diagnostic.node);
        if let Some(args) = lint::model_render_args(&diagnostic.code) {
            entry["suggested_render_args"] = json!(args);
        }
        report.diagnostics.push(entry);
    }
    extra_findings.postprocess(&context, &mut report.diagnostics, output)?;
    let sample = args
        .pose_at
        .map(|seconds| {
            pose::sample(scene, seconds, args.clip.as_deref(), cancellation)
                .map_err(|error| format!("sample {} at {seconds}s: {error}", args.recipe.display()))
        })
        .transpose()?;
    let pose = sample.as_ref().map(|sample| &sample.pose);
    if let Some(clip) = sample.as_ref().and_then(|sample| sample.clip) {
        report.clip = Some(json!({
            "selector": args.clip,
            "index": clip.index(),
            "name": scene.animations[clip.index()].name,
        }));
    }
    let mut contact_analysis = None;
    let mut lint_passed = true;
    if args.run_lint() {
        if let Some(message) = dropped_mating {
            output.diagnostic(
                "lint",
                Severity::Warning,
                format_args!("warning[{}]: {message}", mating::UNMAPPED_CODE),
            )?;
            extra_findings.entries.push(lint::Finding {
                severity: AuditSeverity::Warning,
                code: mating::UNMAPPED_CODE.into(),
                message,
                metric: None,
                hint: None,
                suggested_render_args: None,
            });
        }
        let strict_truncation = args.strict && extra_findings.truncated;
        let (passed, audit, analysis) = audit(
            args,
            scene,
            pose,
            &contacts,
            extra_findings,
            cancellation,
            output,
        )?;
        report.lint = Some(audit);
        contact_analysis = analysis;
        lint_passed = passed;
        if !passed {
            output.error(if strict_truncation {
                "strict lint requires complete diagnostics"
            } else {
                "lint threshold reached"
            });
            let preview_only = !args.dry_run && args.out().is_none() && args.render.is_some();
            let collision_hud = args.vlm_hud
                && contact_analysis
                    .as_ref()
                    .is_some_and(|analysis| analysis.report.status_counts.intersecting != 0);
            if !preview_only && !collision_hud {
                return Ok(Outcome::Failed);
            }
        }
    }

    let mut planned = Vec::new();
    let mut primary = None;
    if let Some((path, filename, _)) = asset.filter(|_| lint_passed) {
        let mode = if args.strict {
            ExportMode::Strict
        } else {
            ExportMode::Lenient
        };
        let exporter = Exporter::default()
            .with_cancellation(cancellation.clone())
            .with_mode(mode)
            .with_option(GltfBufferLayout::Auto)
            .with_option(GltfImageLayout::EmbeddedInBuffer)
            .with_option(compression);
        let (exported, export_report) = exporter
            .export_to_memory(&filename, scene)
            .map_err(|error| format!("export {}: {error}", path.display()))?;
        for diagnostic in &export_report.diagnostics {
            let severity = super::convert::export_severity(diagnostic);
            output.diagnostic("export", severity, diagnostic)?;
            report.diagnostics.push(diagnostic_json(
                severity,
                diagnostic.code,
                &diagnostic.message,
                None,
            ));
        }
        planned.extend(
            exported
                .sidecars
                .into_iter()
                .map(|(name, bytes)| (path.with_file_name(name), bytes)),
        );
        primary = Some((path.to_owned(), exported.primary));
    }
    let (previews, section_warning) = preview::plan(
        args,
        scene,
        pose,
        &contacts,
        contact_analysis.as_ref(),
        cancellation,
        report,
    )?;
    planned.extend(previews);
    if let Some(warning) = section_warning {
        report
            .diagnostics
            .push(render::section_diagnostic(warning, args.json, output)?);
    }
    // Publish the asset last so it only becomes visible once its companions exist.
    planned.extend(primary);
    report.planned_files = planned
        .iter()
        .map(|(path, _)| path.display().to_string())
        .collect();
    let targets = publish::preflight(
        &planned,
        &resolver.resolved_inputs,
        args.overwrite || args.dry_run,
    )?;
    if !lint_passed && let Some(path) = args.out() {
        let asset = FileIdentity::read_output(path)?;
        let asset_key = path_key(&asset.path);
        if targets.iter().any(|target| {
            let target_key = path_key(&target.path);
            asset.aliases(target)
                || asset_key.starts_with(&target_key)
                || target_key.starts_with(&asset_key)
        }) {
            return Err(format!(
                "diagnostic preview path collides with asset {}",
                path.display()
            )
            .into());
        }
    }
    control.check()?;
    if !args.dry_run {
        publish::publish(
            &planned,
            &resolver.resolved_inputs,
            &targets,
            args.overwrite,
            cancellation,
        )?;
        report.written_files.clone_from(&report.planned_files);
    }
    Ok(if lint_passed {
        Outcome::Success
    } else {
        Outcome::Failed
    })
}

fn packing_key_options(pack: PackUvs) -> Result<Value, &'static str> {
    let destination = match pack.destination {
        UvPackDestination::AutoNewSet => "auto".to_string(),
        UvPackDestination::Replace(n) => format!("replace:{n}"),
        UvPackDestination::NewSet(n) => format!("new:{n}"),
        _ => return Err("unknown UV packing destination"),
    };
    let scope = match pack.scope {
        UvPackScope::GlobalScene => "scene",
        UvPackScope::PerMaterial => "per-material",
        _ => return Err("unknown UV packing scope"),
    };
    let density = match pack.texel_density {
        UvTexelDensity::NormalizeMeshLocalArea => "normalize-mesh-local-area",
        UvTexelDensity::PreserveRelative => "preserve-relative",
        _ => return Err("unknown UV texel density"),
    };
    Ok(json!({
        "algorithm_version": PackUvs::ALGORITHM_VERSION,
        "source_set": pack.source_set,
        "destination": destination,
        "padding_px": pack.padding_px,
        "target_resolution": pack.target_resolution,
        "scope": scope,
        "texel_density": density,
        "allow_rotation": pack.allow_rotation,
    }))
}

fn output_format<'a>(
    path: &'a Path,
    args: &BuildArgs,
) -> Result<(&'a Path, Cow<'a, str>, String), Box<dyn Error>> {
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("expected a UTF-8 output filename")?;
    let extension = args
        .output_extension()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "glb" | "gltf" | "obj" | "stl" | "ply" | "3mf" | "usdz" | "usda" | "usdc" | "urdf" | "mjcf"
    ) {
        let hint = if extension == "xml" {
            " (use --format mjcf or the .mjcf extension for MuJoCo)"
        } else {
            ""
        };
        return Err(format!("unsupported build output format: {}{hint}", path.display()).into());
    }
    // Multi-encoding exporters such as glTF select the encoding from this name.
    let filename = if args.format.is_some()
        && !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(&extension))
    {
        let mut name = PathBuf::from(filename);
        name.set_extension(&extension);
        Cow::Owned(
            name.into_os_string()
                .into_string()
                .expect("UTF-8 export name"),
        )
    } else {
        Cow::Borrowed(filename)
    };
    Ok((path, filename, extension))
}

fn audit(
    args: &BuildArgs,
    scene: &Scene,
    pose: Option<&ScenePose>,
    contacts: &ContactAuditConfig,
    extra_findings: BuildFindings,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<(bool, Value, Option<ContactAnalysis>), Box<dyn Error>> {
    let mut config = AuditConfig::for_target(args.target.map_or(AuditTarget::None, Into::into));
    config.contacts = contacts.clone();
    let images = scene
        .images
        .iter()
        .map(|image| lint::image_input(&image.data))
        .collect::<Vec<_>>();
    let analysis = if contacts.enabled && (args.contact_preview() || args.vlm_hud) {
        Some(match pose {
            Some(pose) => analyze_pose_contacts(scene, pose, contacts, Some(cancellation)),
            None => analyze_scene_contacts(scene, contacts, Some(cancellation)),
        }?)
    } else {
        None
    };
    let audited = match (&analysis, pose) {
        (Some(analysis), _) => audit_scene_with_contact_report(
            scene,
            pose,
            &config,
            Some(&images),
            &analysis.report,
            Some(cancellation),
        ),
        (None, Some(pose)) => {
            audit_scene_at_pose(scene, pose, &config, Some(&images), Some(cancellation))
        }
        (None, None) => audit_scene(scene, &config, Some(&images), Some(cancellation)),
    }?;
    let mut findings: Vec<_> =
        lint::audit_findings(audited.findings, audited.contacts.as_ref()).collect();
    let kinematic_sweep = sweep::run(&args.sweep, scene, contacts, cancellation, &mut findings)?;
    if let Some(report) = &kinematic_sweep
        && !args.json
    {
        output.diagnostic("lint", Severity::Info, sweep::summary(report))?;
    }
    for finding in &findings {
        let severity = match finding.severity.as_str() {
            "error" => Severity::Error,
            "warning" => Severity::Warning,
            _ => Severity::Info,
        };
        output.diagnostic(
            "lint",
            severity,
            format_args!(
                "{}[{}]: {}",
                finding.severity.as_str(),
                finding.code,
                finding.message
            ),
        )?;
        if let Some(hint) = &finding.hint {
            output.diagnostic("lint", severity, format_args!("  {hint}"))?;
        }
    }
    findings.extend(extra_findings.entries);
    let fail_on = args.fail_on.unwrap_or(FailOn::Error);
    let passed = !(args.strict && extra_findings.truncated
        || findings
            .iter()
            .any(|finding| fail_on.reached(finding.severity)));
    let mut audit = json!({
            "target": audited.target.as_str(),
            "fail_on": fail_on,
            "passed": passed,
            "finding_set_complete": !extra_findings.truncated && kinematic_sweep.as_ref().is_none_or(|report| !report.incomplete),
            "summary": lint::Summary::from_findings(&findings),
            "metrics": lint::metrics_json(&audited.metrics),
            "images": audited.images.iter().map(lint::image_json).collect::<Vec<_>>(),
            "findings": findings,
    });
    if let Some(contacts) = &audited.contacts {
        audit["contacts"] = contact::report_json(contacts);
    }
    if let Some(report) = kinematic_sweep {
        audit["kinematic_sweep"] = serde_json::to_value(report)?;
    }
    Ok((passed, audit, analysis))
}

impl BuildReport {
    fn new(args: &BuildArgs) -> Self {
        Self {
            recipe: args.recipe.display().to_string(),
            resolved_params: BTreeMap::new(),
            recipe_digest: None,
            build_key: None,
            output: args.out().map(|path| path.display().to_string()),
            dry_run: args.dry_run,
            quality: args.quality,
            pose_at: args.pose_at,
            clip: None,
            counts: BTreeMap::new(),
            diagnostics: Vec::new(),
            cleanup: Vec::new(),
            lint: None,
            renders: Vec::new(),
            planned_files: Vec::new(),
            written_files: Vec::new(),
        }
    }

    fn write_summary(&self, output: &mut OutputContext) -> std::io::Result<()> {
        output.heading(
            "Compiled",
            format_args!(
                " {} ({} meshes, {} triangles)",
                self.recipe, self.counts["meshes"], self.counts["triangles"],
            ),
        )?;
        if let Some(lint) = &self.lint {
            let summary = &lint["summary"];
            output.heading(
                "Lint",
                format_args!(
                    " ({} error(s), {} warning(s), {} info(s))",
                    summary["errors"], summary["warnings"], summary["infos"]
                ),
            )?;
        }
        let label = if self.dry_run { "Would write" } else { "Wrote" };
        for path in &self.planned_files {
            output.heading(label, format_args!(" {path}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
