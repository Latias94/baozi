//! Compile recipes, condition the final scene, and publish the complete build.

mod assets;
mod cleanup;
mod publish;

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

use baozi::eval::audit::{
    AuditConfig, AuditSeverity, AuditTarget, ContactAnalysis, analyze_pose_contacts,
    analyze_scene_contacts, audit_scene, audit_scene_at_pose, audit_scene_with_contact_report,
};
use baozi::eval::{ContactAuditConfig, ScenePose};
use baozi::export::formats::gltf::{GltfBufferLayout, GltfImageLayout};
use baozi::export::{ExportMode, Exporter};
use baozi::model::csg::CsgControl;
use baozi::model::lower::validate_f32_quantization_safety;
use baozi::model::recipe::text::{RecipeFormat, TextError, recipe_source_payload};
use baozi::model::recipe::{NodeDef, ParamValue, TemplateBudget, compute_build_key};
use baozi::model::{
    CompileOptions, DiagnosticSeverity, ExternalCleanupReport, ModelBudget, Recipe, compile_recipe,
};
use baozi::model_cleanup::CLEANUP_ADAPTER_TAG;
use baozi::postprocess::{PackUvs, UvPackDestination, UvPackScope, UvTexelDensity};
use baozi::session::GltfStrictPresetRecord;
use baozi::{CancellationToken, ImportLimits, PassContext, Scene, Severity};
use serde::Serialize;
use serde_json::{Value, json};

use super::{
    Outcome, contact, convert, lint, mating, paths::FileIdentity, pose, recipe_input, render,
    summary_counts,
};
use crate::cli::{BuildArgs, FailOn, RenderMode};
use crate::output::{OutputContext, diagnostic_json, diagnostics_json};

type PlannedFile = (PathBuf, Vec<u8>);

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
    output: String,
    dry_run: bool,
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
    let result = build(&args, cancellation, context, output, &mut report);
    if let Err(error) = &result {
        let location = error.downcast_ref::<TextError>().and_then(|error| {
            let position = error.position?;
            let mut location = json!({
                "path": report.recipe,
                "line": position.line,
                "column": position.column,
                "byte_span": error.span.map(|span| span.start..span.end),
            });
            if !error.loop_iterations.is_empty() {
                location["loop_iterations"] = json!(error.loop_iterations);
            }
            Some(location)
        });
        report.diagnostics.push(diagnostic_json(
            Severity::Error,
            "build.failed",
            &error.to_string(),
            location,
        ));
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
    let (filename, extension) = output_format(args)?;
    let recipe_path = fs::canonicalize(&args.recipe)
        .map_err(|error| format!("open recipe {}: {error}", args.recipe.display()))?;
    if FileIdentity::read(&recipe_path)?.aliases(&FileIdentity::read_output(&args.out)?) {
        return Err(format!(
            "refusing to overwrite input recipe {}",
            args.recipe.display()
        )
        .into());
    }
    let asset_root = match &args.asset_root {
        Some(root) => fs::canonicalize(root)
            .map_err(|error| format!("open asset root {}: {error}", root.display()))?,
        None => recipe_path
            .parent()
            .ok_or("recipe has no parent directory")?
            .to_owned(),
    };
    let budget = ModelBudget::default();
    let pairs = recipe_input::param_pairs(&args.params)?;
    let (format, bytes) = recipe_input::read(
        &recipe_path,
        budget.max_recipe_bytes,
        budget.max_recipe_bytes,
        cancellation,
    )
    .map_err(|error| format!("read recipe {}: {error}", args.recipe.display()))?;
    let strict_preset = args
        .strict
        .then(|| args.gltf_strict_preset.unwrap_or_default());
    let mut resolver = assets::Resolver::new(asset_root, recipe_path, strict_preset, cancellation)?;
    let control = CsgControl {
        cancel: Some(cancellation),
        deadline: None,
    };
    let options = CompileOptions {
        default_engine: args.engine(),
        validate_f32_export_precision: !args.no_f32_precision_check,
        check_coarse_overlap: args.check_overlap,
        embed_mating_metadata: args.embed_mating_metadata,
        ..CompileOptions::default()
    };
    let templates = TemplateBudget::default();
    let has_cleanup = |recipe: &Recipe| {
        recipe
            .defs
            .values()
            .any(|def| matches!(def, NodeDef::ConditionExternal { .. }))
    };
    let (mut compiled, uses_cleanup) = match format {
        RecipeFormat::Json => {
            let resolved = Recipe::from_json_with_cli_params(
                recipe_source_payload(&bytes),
                &pairs,
                &budget,
                &templates,
            )
            .map_err(|error| format!("read recipe {}: {error}", args.recipe.display()))?;
            report.resolved_params = resolved.resolved_params;
            (
                compile_recipe(&resolved.recipe, &budget, &options, &mut resolver, control)?,
                has_cleanup(&resolved.recipe),
            )
        }
        RecipeFormat::BziText => {
            let (source, parsed) = recipe_input::parse_bzi(&bytes, &pairs, &budget, &templates)?;
            let uses_cleanup = has_cleanup(parsed.recipe());
            let compiled = parsed.compile(source, &budget, &options, &mut resolver, control);
            report.resolved_params = parsed.resolved.resolved_params;
            (compiled?, uses_cleanup)
        }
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
    if matches!(extension.as_str(), "gltf" | "obj") {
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
    if contacts.enabled || args.embed_mating_metadata || args.contact_preview() {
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
            if contacts.enabled {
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
    if args.lint {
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
        if !passed {
            output.error(if strict_truncation {
                "strict lint requires complete diagnostics"
            } else {
                "lint threshold reached"
            });
            return Ok(Outcome::Failed);
        }
        contact_analysis = analysis;
    }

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
        .export_to_memory(filename, scene)
        .map_err(|error| format!("export {}: {error}", args.out.display()))?;
    for diagnostic in &export_report.diagnostics {
        output.diagnostic("export", Severity::Warning, diagnostic)?;
        report.diagnostics.push(diagnostic_json(
            Severity::Warning,
            diagnostic.code,
            &diagnostic.message,
            None,
        ));
    }
    let mut planned: Vec<PlannedFile> = exported
        .sidecars
        .into_iter()
        .map(|(name, bytes)| (args.out.with_file_name(name), bytes))
        .collect();
    planned.extend(plan_previews(
        args,
        scene,
        pose,
        &contacts,
        contact_analysis,
        cancellation,
        &mut report.renders,
    )?);
    // Publish the asset last so it only becomes visible once its companions exist.
    planned.push((args.out.clone(), exported.primary));
    report.planned_files = planned
        .iter()
        .map(|(path, _)| path.display().to_string())
        .collect();
    let targets = publish::preflight(&planned, &resolver.resolved_inputs, args.overwrite)?;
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
    Ok(Outcome::Success)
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

fn output_format(args: &BuildArgs) -> Result<(&str, String), Box<dyn Error>> {
    let filename = args
        .out
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("expected a UTF-8 output filename")?;
    let extension = args
        .out
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "glb" | "gltf" | "obj" | "stl" | "ply" | "3mf" | "usdz"
    ) {
        return Err(format!("unsupported build output format: {}", args.out.display()).into());
    }
    Ok((filename, extension))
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
    let analysis = if contacts.enabled && args.contact_preview() {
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
    let mut findings: Vec<_> = audited
        .findings
        .into_iter()
        .map(lint::Finding::from)
        .collect();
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
            "finding_set_complete": !extra_findings.truncated,
            "summary": lint::Summary::from_findings(&findings),
            "metrics": lint::metrics_json(&audited.metrics),
            "images": audited.images.iter().map(lint::image_json).collect::<Vec<_>>(),
            "findings": findings,
    });
    if let Some(contacts) = &audited.contacts {
        audit["contacts"] = contact::report_json(contacts);
    }
    Ok((passed, audit, analysis))
}

fn plan_previews(
    args: &BuildArgs,
    scene: &Scene,
    pose: Option<&ScenePose>,
    contacts: &ContactAuditConfig,
    mut analysis: Option<ContactAnalysis>,
    cancellation: &CancellationToken,
    reports: &mut Vec<Value>,
) -> Result<Vec<PlannedFile>, Box<dyn Error>> {
    let mut planned = Vec::new();
    let Some(prefix) = &args.render else {
        return Ok(planned);
    };
    let config = render::preview_config(args.layout, args.view(), args.size);
    let modes = render::unique_modes(args.modes.as_deref().unwrap_or(&[RenderMode::Clay]));
    let multiple = modes.len() > 1;
    for mode in modes {
        let path = render::output_path(prefix, mode.as_str(), multiple)?;
        let config = config.with_mode(mode.into());
        let analysis = if mode == RenderMode::Contact {
            analysis.take()
        } else {
            None
        };
        let (bytes, report) =
            render::encode_preview(scene, pose, &config, Some(contacts), analysis, cancellation)
                .map_err(|error| format!("render {}: {error}", path.display()))?;
        reports.push(render::output_json(
            mode.as_str(),
            &path,
            bytes.len(),
            &report,
        ));
        planned.push((path, bytes));
    }
    Ok(planned)
}

impl BuildReport {
    fn new(args: &BuildArgs) -> Self {
        Self {
            recipe: args.recipe.display().to_string(),
            resolved_params: BTreeMap::new(),
            recipe_digest: None,
            build_key: None,
            output: args.out.display().to_string(),
            dry_run: args.dry_run,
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
mod tests {
    use std::ffi::OsStr;

    use clap::Parser;

    use super::*;
    use crate::cli::{Cli, ColorChoice, Command};

    #[test]
    fn build_lint_checks_the_truncated_delivery_tail_before_publishing() {
        let dir = tempfile::tempdir().unwrap();
        let recipe = dir.path().join("part.bzi");
        let destination = dir.path().join("part.glb");
        fs::write(
            &recipe,
            "bzi 1\npart = box(1,1,1)\nroot {source: part, ground: true}\n",
        )
        .unwrap();
        for (threshold, strict) in [("warning", false), ("error", true)] {
            let mut command = vec![
                OsStr::new("baozi"),
                OsStr::new("build"),
                recipe.as_os_str(),
                OsStr::new("--out"),
                destination.as_os_str(),
                OsStr::new("--target"),
                OsStr::new("unity"),
                OsStr::new("--lint"),
                OsStr::new("--fail-on"),
                OsStr::new(threshold),
            ];
            if strict {
                command.push(OsStr::new("--strict"));
            }
            let Command::Build(args) = Cli::try_parse_from(command).unwrap().command else {
                panic!("expected build command");
            };
            let cancellation = CancellationToken::new();
            let context = PassContext::default()
                .with_cancellation(cancellation.clone())
                .with_max_diagnostics(0);
            let mut report = BuildReport::new(&args);
            let mut output = OutputContext::new(ColorChoice::Never, true, true);
            let outcome = build(&args, &cancellation, context, &mut output, &mut report).unwrap();
            let lint = report.lint.unwrap();
            assert_eq!(lint["finding_set_complete"], false);
            let blockers = lint["findings"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|finding| matches!(finding["severity"].as_str(), Some("warning" | "error")))
                .collect::<Vec<_>>();
            assert_eq!(blockers.len(), 1, "{lint}");
            assert_eq!(blockers[0]["code"], "build.postprocess_diagnostic_omitted");
            assert_eq!(blockers[0]["severity"], "warning");
            assert_eq!(lint["passed"], false);
            assert!(matches!(outcome, Outcome::Failed));
            assert!(!destination.exists());
        }
    }
}
