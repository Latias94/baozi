//! Compile recipes, condition the final scene, and publish the complete build.

mod assets;
mod publish;

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::PathBuf;

use baozi::eval::audit::{AuditConfig, AuditTarget, audit_scene};
use baozi::export::formats::gltf::{GltfBufferLayout, GltfImageLayout};
use baozi::export::{ExportMode, Exporter};
use baozi::model::csg::CsgControl;
use baozi::model::lower::validate_f32_quantization_safety;
use baozi::model::recipe::{ParamValue, compute_build_key};
use baozi::model::{CompileOptions, DiagnosticSeverity, ModelBudget, compile_recipe};
use baozi::postprocess::{PackUvs, UvPackDestination, UvPackScope, UvTexelDensity};
use baozi::{CancellationToken, ImportLimits, PassContext, Scene, Severity};
use serde::Serialize;
use serde_json::{Value, json};

use super::{Outcome, convert, lint, paths::FileIdentity, render, sample_pose, summary_counts};
use crate::cli::{BuildArgs, FailOn, RenderMode};
use crate::output::{OutputContext, diagnostic_json, diagnostics_json};

#[derive(Serialize)]
struct BuildReport {
    recipe: String,
    resolved_params: BTreeMap<String, ParamValue>,
    recipe_digest: Option<String>,
    build_key: Option<String>,
    output: String,
    dry_run: bool,
    counts: BTreeMap<&'static str, usize>,
    diagnostics: Vec<Value>,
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
    let mut report = BuildReport {
        recipe: args.recipe.display().to_string(),
        resolved_params: BTreeMap::new(),
        recipe_digest: None,
        build_key: None,
        output: args.out.display().to_string(),
        dry_run: args.dry_run,
        counts: BTreeMap::new(),
        diagnostics: Vec::new(),
        lint: None,
        renders: Vec::new(),
        planned_files: Vec::new(),
        written_files: Vec::new(),
    };
    let result = build(&args, cancellation, output, &mut report);
    if let Err(error) = &result {
        report.diagnostics.push(diagnostic_json(
            Severity::Error,
            "build.failed",
            &error.to_string(),
            None,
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
    let pairs = param_pairs(&args.params)?;
    let resolved = assets::read_recipe(&recipe_path, &pairs, &budget)
        .map_err(|error| format!("read recipe {}: {error}", args.recipe.display()))?;
    report.resolved_params = resolved.resolved_params;
    let mut resolver = assets::Resolver::new(asset_root, recipe_path, args.strict, cancellation)?;
    let control = CsgControl {
        cancel: Some(cancellation),
        deadline: None,
    };
    let options = CompileOptions {
        default_engine: args.engine(),
        validate_f32_export_precision: !args.no_f32_precision_check,
        check_coarse_overlap: args.check_overlap,
        ..CompileOptions::default()
    };
    let mut compiled = compile_recipe(&resolved.recipe, &budget, &options, &mut resolver, control)?;
    let mut context = PassContext::default().with_cancellation(cancellation.clone());
    let (pipeline, compression, normal_handedness) =
        convert::build_delivery(args, ImportLimits::default(), &mut context);
    let mut key_options = json!({
        "format": extension,
        "target": args.target,
        "normal_handedness": normal_handedness,
        "strict": args.strict,
    });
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
    if let Some(pipeline) = pipeline {
        pipeline.run_with(&mut compiled.scene, &mut context)?;
        if options.validate_f32_export_precision {
            control.check()?;
            validate_f32_quantization_safety(&compiled.scene)?;
        }
    }
    let scene = &compiled.scene;
    report.counts = summary_counts(scene).into();
    report.diagnostics = diagnostics_json(&resolver.diagnostics);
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
    for diagnostic in context.diagnostics() {
        output.diagnostic("postprocess", Severity::Warning, diagnostic)?;
        report.diagnostics.push(diagnostic_json(
            Severity::Warning,
            diagnostic.code,
            &diagnostic.message,
            None,
        ));
    }
    if args.lint {
        let (passed, audit) = audit(args, scene, cancellation, output)?;
        report.lint = Some(audit);
        if !passed {
            output.error("lint threshold reached");
            return Ok(Outcome::Failed);
        }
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
    let mut planned: Vec<_> = exported
        .sidecars
        .into_iter()
        .map(|(name, bytes)| (args.out.with_file_name(name), bytes))
        .collect();
    plan_previews(args, scene, cancellation, &mut planned, &mut report.renders)?;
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

fn param_pairs(entries: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut seen = BTreeSet::new();
    entries
        .iter()
        .map(|entry| {
            let (key, value) = entry
                .split_once('=')
                .filter(|(key, _)| !key.is_empty())
                .ok_or_else(|| format!("expected --param KEY=VALUE, got {entry:?}"))?;
            if !seen.insert(key) {
                return Err(format!("duplicate --param key {key:?}"));
            }
            Ok((key.to_owned(), value.to_owned()))
        })
        .collect()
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
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<(bool, Value), Box<dyn Error>> {
    let config = AuditConfig::for_target(args.target.map_or(AuditTarget::None, Into::into));
    let images = scene
        .images
        .iter()
        .map(|image| lint::image_input(&image.data))
        .collect::<Vec<_>>();
    let audited = audit_scene(scene, &config, Some(&images), Some(cancellation))?;
    let fail_on = args.fail_on.unwrap_or(FailOn::Error);
    let passed = !audited
        .findings
        .iter()
        .any(|finding| fail_on.reached(finding.severity));
    for finding in &audited.findings {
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
    Ok((
        passed,
        json!({
            "target": audited.target.as_str(),
            "fail_on": fail_on,
            "passed": passed,
            "summary": {"errors": audited.error_count(), "warnings": audited.warning_count(), "infos": audited.info_count()},
            "metrics": lint::metrics_json(&audited.metrics),
            "images": audited.images.iter().map(lint::image_json).collect::<Vec<_>>(),
            "findings": audited.findings.iter().map(|finding| json!({
                "severity": finding.severity.as_str(),
                "code": finding.code,
                "message": finding.message,
                "metric": finding.metric,
                "hint": finding.hint,
            })).collect::<Vec<_>>(),
        }),
    ))
}

fn plan_previews(
    args: &BuildArgs,
    scene: &Scene,
    cancellation: &CancellationToken,
    planned: &mut Vec<(PathBuf, Vec<u8>)>,
    reports: &mut Vec<Value>,
) -> Result<(), Box<dyn Error>> {
    let Some(prefix) = &args.render else {
        return Ok(());
    };
    let pose = args
        .pose_at
        .map(|seconds| sample_pose(scene, seconds, args.clip, cancellation))
        .transpose()?;
    let config = render::preview_config(args.layout, args.view(), args.size);
    let modes = render::unique_modes(args.modes.as_deref().unwrap_or(&[RenderMode::Clay]));
    let multiple = modes.len() > 1;
    for mode in modes {
        let path = render::output_path(prefix, mode.as_str(), multiple)?;
        let config = config.with_mode(mode.into());
        let (bytes, report) = render::encode_preview(scene, pose.as_ref(), &config, cancellation)
            .map_err(|error| format!("render {}: {error}", path.display()))?;
        reports.push(render::output_json(
            mode.as_str(),
            &path,
            bytes.len(),
            &report,
        ));
        planned.push((path, bytes));
    }
    Ok(())
}

impl BuildReport {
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
