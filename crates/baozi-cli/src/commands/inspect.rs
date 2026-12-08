//! Summarize imported scenes, optional feature audits, and surface quality.

pub(super) mod tree;

use std::error::Error;
use std::io::{self, Write};

use baozi::eval::preview::PreviewBudget;
use baozi::eval::quality::{MeshQualityReport, analyze_scene_quality_with_cancellation};
use baozi::eval::{EvalError, visible_occurrence_labels};
use baozi::formats::gltf::GltfOptions;
use baozi::scene::SceneFeatureReport;
use baozi::{CancellationToken, Importer, Scene};
use serde_json::{Value, json};

use super::{
    discovery, importer, read,
    recipe_input::{self, SceneInput, SceneInputOptions},
    summary_counts, with_import_progress,
};
use crate::cli::{InspectArgs, is_recipe};
use crate::output::{OutputContext, diagnostics_json};
use tree::{SceneTree, TreeNode};

pub(super) fn run(
    args: InspectArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<(), Box<dyn Error>> {
    if args.scenes {
        return discovery::list_scenes(&args, cancellation, output);
    }
    if args.deps {
        return discovery::list_dependencies(&args, cancellation, output);
    }
    let report = load_input(&args, cancellation, output)?;
    let features = args.features.then(|| report.scene.inspect_features());
    let quality = args
        .quality
        .is_some()
        .then(|| analyze_scene_quality_with_cancellation(&report.scene, Some(cancellation)))
        .transpose()
        .map_err(|error| format!("inspect quality {}: {error}", args.input.display()))?;
    check_cancelled(cancellation)?;
    let tree = (args.tree && (args.json || !output.quiet()))
        .then(|| SceneTree::collect(&report.scene, cancellation))
        .transpose()?;
    if args.json {
        write_json(
            &report,
            features.as_ref(),
            quality.as_ref(),
            tree.as_ref(),
            cancellation,
            output,
        )?;
    } else if !output.quiet() {
        write_text(
            &report,
            features.as_ref(),
            quality.as_ref(),
            tree.as_ref(),
            output,
        )?;
        if args.parts {
            write_parts(&report.scene, cancellation, output)?;
        }
    }
    check_cancelled(cancellation)?;
    Ok(())
}

fn load_input(
    args: &InspectArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<SceneInput, Box<dyn Error>> {
    let progress = args.progress && !output.quiet();
    if args.ignore_baozi_extras && !is_recipe(&args.input) {
        let importer = importer(
            args.import.strict,
            args.import.gltf_strict_preset,
            (&args.import.limits).into(),
            args.scene,
            cancellation,
        );
        let importer = with_import_progress(ignore_baozi_extras(importer), progress);
        let report = read(&importer, &args.input, args.scene, !args.json, output)?;
        return Ok(SceneInput {
            scene: report.scene,
            format: report.format,
            diagnostics: diagnostics_json(&report.diagnostics),
            inputs: vec![args.input.clone()],
        });
    }
    recipe_input::load_scene(
        &args.input,
        &recipe_input::param_pairs(&args.params)?,
        &SceneInputOptions {
            quality: args.quality.unwrap_or_default(),
            import: &args.import,
            scene: args.scene,
            human: !args.json,
            progress,
        },
        cancellation,
        output,
    )
}

pub(super) fn ignore_baozi_extras(importer: Importer) -> Importer {
    let options = importer
        .option::<GltfOptions>()
        .cloned()
        .unwrap_or_default();
    importer.with_option(options.with_ignore_baozi_extras(true))
}

fn check_cancelled(cancellation: &CancellationToken) -> io::Result<()> {
    if cancellation.is_cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "inspect cancelled",
        ));
    }
    Ok(())
}

fn occurrences(
    scene: &Scene,
    cancellation: &CancellationToken,
) -> Result<Option<Vec<String>>, EvalError> {
    match visible_occurrence_labels(
        scene,
        PreviewBudget::default().max_memory_bytes,
        Some(cancellation),
    ) {
        Ok(labels) => Ok(Some(labels)),
        Err(EvalError::LimitExceeded(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

fn write_parts(
    scene: &Scene,
    cancellation: &CancellationToken,
    out: &mut OutputContext,
) -> Result<(), Box<dyn Error>> {
    let labels = occurrences(scene, cancellation)?;
    out.heading("Parts:", "")?;
    let out = out.stdout();
    match labels {
        None => writeln!(out, "  (truncated)")?,
        Some(labels) if labels.is_empty() => writeln!(out, "  (none)")?,
        Some(labels) => {
            for label in labels {
                writeln!(out, "  {label}")?;
            }
        }
    }
    Ok(())
}

fn write_json(
    report: &SceneInput,
    features: Option<&SceneFeatureReport>,
    quality: Option<&MeshQualityReport>,
    tree: Option<&SceneTree<'_>>,
    cancellation: &CancellationToken,
    out: &mut OutputContext,
) -> Result<(), Box<dyn Error>> {
    #[derive(serde::Serialize)]
    struct JsonReport<'a> {
        #[serde(flatten)]
        summary: Value,
        occurrences: &'a [String],
        #[serde(skip_serializing_if = "Option::is_none")]
        occurrences_truncated: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        features: Option<&'a SceneFeatureReport>,
        #[serde(skip_serializing_if = "Option::is_none")]
        quality: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tree: Option<&'a [TreeNode<'a>]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tree_truncated: Option<bool>,
    }

    let scene = &report.scene;
    let occurrences = occurrences(scene, cancellation)?;
    let bounds = scene
        .compute_bounds()
        .map(|bounds| json!({"min": bounds.min.to_array(), "max": bounds.max.to_array()}));
    let summary = Value::from_iter([
        ("format", json!(report.format.id)),
        ("name", json!(scene.name)),
        ("scene_space", json!(scene.space)),
        ("bounds", bounds.unwrap_or(Value::Null)),
        ("counts", Value::from_iter(summary_counts(scene))),
        ("diagnostics", Value::Array(report.diagnostics.clone())),
    ]);
    out.json(&JsonReport {
        summary,
        occurrences: occurrences.as_deref().unwrap_or_default(),
        occurrences_truncated: occurrences.is_none().then_some(true),
        features,
        quality: quality.map(quality_json),
        tree: tree.map(|tree| tree.roots.as_slice()),
        tree_truncated: tree.is_some_and(|tree| tree.truncated).then_some(true),
    })?;
    Ok(())
}

fn write_text(
    report: &SceneInput,
    features: Option<&SceneFeatureReport>,
    quality: Option<&MeshQualityReport>,
    tree: Option<&SceneTree<'_>>,
    out: &mut OutputContext,
) -> io::Result<()> {
    let scene = &report.scene;
    out.heading(
        "Format:",
        format_args!(" {} ({})", report.format.name, report.format.id),
    )?;
    out.heading(
        "Name:",
        format_args!(" {}", scene.name.as_deref().unwrap_or("(unnamed)")),
    )?;
    out.heading("Scene space:", format_args!(" {}", scene.space))?;
    if let Some(bounds) = scene.compute_bounds() {
        let [min_x, min_y, min_z] = bounds.min.to_array();
        let [max_x, max_y, max_z] = bounds.max.to_array();
        let [size_x, size_y, size_z] = bounds.extents().to_array();
        out.heading(
            "Bounds:",
            format_args!(
                " [{min_x}, {min_y}, {min_z}] to [{max_x}, {max_y}, {max_z}] (size: [{size_x}, {size_y}, {size_z}])"
            ),
        )?;
    } else {
        out.heading("Bounds:", " unavailable")?;
    }
    out.heading("Counts:", "")?;
    for (name, count) in summary_counts(scene) {
        writeln!(out.stdout(), "  {name}: {count}")?;
    }
    if let Some(tree) = tree {
        out.heading("Scene tree:", "")?;
        tree.write_text(scene, out.stdout())?;
    }
    if let Some(features) = features {
        out.heading("Features:", "")?;
        let out = out.stdout();
        if features.is_empty() {
            writeln!(out, "  (none)")?;
        }
        for (feature, entities) in features.iter() {
            write!(out, "  {feature:?}:")?;
            let mut separator = " ";
            for entity in entities {
                write!(out, "{separator}{entity}")?;
                separator = ", ";
            }
            writeln!(out)?;
        }
    }
    if let Some(quality) = quality {
        out.heading("Mesh quality:", "")?;
        let out = out.stdout();
        writeln!(
            out,
            "  Watertight: {}",
            if quality.is_watertight { "yes" } else { "no" }
        )?;
        writeln!(out, "  Surface area: {}", quality.surface_area)?;
        writeln!(out, "  Signed volume: {}", quality.signed_volume)?;
        writeln!(out, "  Surface vertices: {}", quality.vertex_count)?;
        writeln!(out, "  Surface triangles: {}", quality.triangle_count)?;
        writeln!(out, "  Boundary edges: {}", quality.boundary_edges)?;
        writeln!(out, "  Non-manifold edges: {}", quality.non_manifold_edges)?;
        writeln!(
            out,
            "  Non-manifold vertices: {}",
            quality.non_manifold_vertices
        )?;
        writeln!(
            out,
            "  Inconsistent winding edges: {}",
            quality.inconsistent_winding_edges
        )?;
        writeln!(
            out,
            "  Degenerate triangles: {}",
            quality.degenerate_triangles
        )?;
        writeln!(
            out,
            "  Duplicate triangles: {}",
            quality.duplicate_triangles
        )?;
    }
    Ok(())
}

pub(super) fn quality_json(report: &MeshQualityReport) -> Value {
    json!({
        "vertex_count": report.vertex_count,
        "triangle_count": report.triangle_count,
        "boundary_edges": report.boundary_edges,
        "non_manifold_edges": report.non_manifold_edges,
        "non_manifold_vertices": report.non_manifold_vertices,
        "inconsistent_winding_edges": report.inconsistent_winding_edges,
        "degenerate_triangles": report.degenerate_triangles,
        "duplicate_triangles": report.duplicate_triangles,
        "is_watertight": report.is_watertight,
        "surface_area": report.surface_area,
        "signed_volume": report.signed_volume,
    })
}
