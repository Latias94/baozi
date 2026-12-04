//! Dispatch commands and share import policy, scene selection, and reporting helpers.

mod build;
mod convert;
mod diff;
mod discovery;
mod formats;
mod inspect;
mod lint;
mod packaging;
mod paths;
mod render;
mod validate;

use std::error::Error;
use std::path::Path;

use baozi::eval::{EvalError, SceneEvaluator, ScenePose};
use baozi::formats::gltf::{GltfOptions, GltfSceneSelection};
use baozi::scene::{AnimationClipId, Primitive, TopologyKind};
use baozi::{
    CancellationToken, Diagnostic, ImportLimits, ImportMode, ImportReport, Importer, Scene,
};

use crate::cli::Command;
use crate::output::OutputContext;

pub(crate) enum Outcome {
    Success,
    Different,
    Failed,
}

pub(crate) fn run(
    command: Command,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    match command {
        Command::Inspect(args) => inspect::run(args, cancellation, output)?,
        Command::Validate(args) => return validate::run(args, cancellation, output),
        Command::ListScenes(args) => discovery::list_scenes(args, cancellation, output)?,
        Command::ListDeps(args) => discovery::list_dependencies(args, cancellation, output)?,
        Command::Diff(args) => return diff::run(args, cancellation, output),
        Command::Lint(args) => return lint::run(args, cancellation, output),
        Command::Render(args) => render::run(args, cancellation, output)?,
        Command::Build(args) => return build::run(args, cancellation, output),
        Command::Convert(args) => args.run(cancellation, output)?,
        Command::Formats { json } => formats::run(json, output)?,
        Command::Completions { shell } => packaging::completions(shell, output)?,
        Command::Man { out_dir } => packaging::man(out_dir.as_deref(), output)?,
    }
    Ok(Outcome::Success)
}

fn importer(
    strict: bool,
    limits: ImportLimits,
    scene: Option<usize>,
    cancellation: &CancellationToken,
) -> Importer {
    let mode = if strict {
        ImportMode::Strict
    } else {
        ImportMode::Lenient
    };
    let importer = Importer::default()
        .with_mode(mode)
        .with_limits(limits)
        .with_cancellation(cancellation.clone());
    if let Some(index) = scene {
        importer.with_option(
            GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(index)),
        )
    } else {
        importer
    }
}

fn with_import_progress(importer: Importer, enabled: bool) -> Importer {
    if enabled {
        importer
            .with_progress(|event| OutputContext::progress("import", event.stage, event.fraction))
    } else {
        importer
    }
}

fn read(
    importer: &Importer,
    path: &Path,
    scene: Option<usize>,
    diagnostics_on_success: bool,
    output: &mut OutputContext,
) -> Result<ImportReport, Box<dyn Error>> {
    match importer.read_file(path) {
        Ok(report) => {
            if diagnostics_on_success {
                write_import_diagnostics(&report.diagnostics, output)?;
            }
            check_scene_selection(scene, &report)?;
            Ok(report)
        }
        Err(error) => {
            write_import_diagnostics(error.diagnostics(), output)?;
            Err(format!("import {}: {error}", path.display()).into())
        }
    }
}

fn check_scene_selection(scene: Option<usize>, report: &ImportReport) -> Result<(), &'static str> {
    if scene.is_some() && report.format.id != "gltf" {
        return Err("--scene requires a glTF, GLB, or VRM input");
    }
    Ok(())
}

fn write_import_diagnostics(
    diagnostics: &[Diagnostic],
    output: &mut OutputContext,
) -> std::io::Result<()> {
    for diagnostic in diagnostics {
        output.diagnostic("import", diagnostic.severity, diagnostic)?;
    }
    Ok(())
}

fn animation_clip(scene: &Scene, index: usize) -> Result<Option<AnimationClipId>, String> {
    let count = scene.animations.len();
    if count == 0 {
        Ok(None)
    } else if let Ok(clip) = AnimationClipId::try_from(index)
        && index < count
    {
        Ok(Some(clip))
    } else {
        Err(format!(
            "animation clip index {index} is out of range ({count} clips)"
        ))
    }
}

fn sample_pose(
    scene: &Scene,
    seconds: f64,
    clip: Option<usize>,
    cancellation: &CancellationToken,
) -> Result<ScenePose, Box<dyn Error>> {
    if cancellation.is_cancelled() {
        return Err(EvalError::Cancelled.into());
    }
    if let Some(index) = clip
        && scene.animations.is_empty()
    {
        return Err(format!("animation clip index {index} is out of range (0 clips)").into());
    }
    // The public pose evaluator accepts no token. Audit and preview poll it after sampling.
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    if let Some(clip) = animation_clip(scene, clip.unwrap_or(0))? {
        evaluator.evaluate_clip(scene, clip, seconds, &mut pose)?;
    } else {
        evaluator.evaluate_rest(scene, &mut pose)?;
    }
    if cancellation.is_cancelled() {
        return Err(EvalError::Cancelled.into());
    }
    Ok(pose)
}

fn summary_counts(scene: &Scene) -> [(&'static str, usize); 10] {
    let (mut primitives, mut vertices, mut triangles) = (0, 0, 0);
    for primitive in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        primitives += 1;
        vertices += primitive.positions.len();
        triangles += surface_triangles(primitive);
    }
    [
        ("nodes", scene.nodes.len()),
        ("meshes", scene.meshes.len()),
        ("primitives", primitives),
        ("vertices", vertices),
        ("triangles", triangles),
        ("materials", scene.materials.len()),
        ("images", scene.images.len()),
        ("skins", scene.skins.len()),
        ("animations", scene.animations.len()),
        ("variants", scene.material_variants.len()),
    ]
}

fn surface_triangles(primitive: &Primitive) -> usize {
    match primitive.topology {
        TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
            primitive.face_count()
        }
        TopologyKind::Polygons => primitive
            .polygon_face_sizes
            .iter()
            .flatten()
            .map(|&corners| (corners as usize).saturating_sub(2))
            .sum(),
        _ => 0,
    }
}
