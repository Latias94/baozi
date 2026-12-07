//! Dispatch commands and share import policy, scene selection, and reporting helpers.

mod build;
mod check;
mod contact;
mod convert;
mod diff;
mod discovery;
mod fmt;
mod formats;
mod inspect;
mod lint;
mod mating;
mod packaging;
mod paths;
mod pose;
mod recipe_input;
mod render;
mod session;
mod sweep;

pub(crate) use session::CliHost;
mod validate;

use std::error::Error;
use std::path::Path;

use baozi::formats::gltf::{GltfOptions, GltfSceneSelection, GltfStrictPreset};
use baozi::scene::{Primitive, TopologyKind};
use baozi::{
    CancellationToken, Diagnostic, ImportLimits, ImportMode, ImportReport, Importer, Scene,
};

use crate::cli::{Command, ExportFormatArg, GltfStrictPresetArg};
use crate::output::OutputContext;

pub(crate) enum Outcome {
    Success,
    Different,
    UsageError,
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
        Command::Check(args) => return check::run(args, cancellation, output),
        Command::Fmt(args) => return fmt::run(args, cancellation, output),
        Command::Convert(args) => args.run(cancellation, output)?,
        Command::Formats { json } => formats::run(json, output)?,
        Command::Completions { shell } => packaging::completions(shell, output)?,
        Command::Man { out_dir } => packaging::man(out_dir.as_deref(), output)?,
        session_command @ (Command::Session(_)
        | Command::Apply(_)
        | Command::CheckoutRecipe(_)
        | Command::Checkpoint(_)
        | Command::Undo(_)
        | Command::Rollback(_)
        | Command::Describe(_)) => return session::run(session_command, cancellation, output),
        Command::Mcp(_) => unreachable!("MCP owns its stdio transport"),
    }
    Ok(Outcome::Success)
}

fn importer(
    strict: bool,
    preset: Option<GltfStrictPresetArg>,
    limits: ImportLimits,
    scene: Option<usize>,
    cancellation: &CancellationToken,
) -> Importer {
    let mode = if strict {
        ImportMode::Strict
    } else {
        ImportMode::Lenient
    };
    let mut importer = Importer::default()
        .with_mode(mode)
        .with_limits(limits)
        .with_cancellation(cancellation.clone());
    if let Some(preset) = preset {
        importer = importer.with_option(GltfStrictPreset::from(preset));
    }
    if let Some(index) = scene {
        importer.with_option(
            GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(index)),
        )
    } else {
        importer
    }
}

fn with_collision_geometry(importer: Importer) -> Importer {
    use baozi::formats::mjcf::{MjcfGeometryMode, MjcfOptions};
    use baozi::formats::urdf::{UrdfGeometryMode, UrdfOptions};

    importer
        .with_option(
            UrdfOptions::default().with_geometry_mode(UrdfGeometryMode::VisualAndCollision),
        )
        .with_option(MjcfOptions::default().with_geometry_mode(MjcfGeometryMode::AllGeoms))
}

fn format_preserves_physics(format: ExportFormatArg) -> bool {
    matches!(
        format,
        ExportFormatArg::Urdf
            | ExportFormatArg::Mjcf
            | ExportFormatArg::Usda
            | ExportFormatArg::Usdc
            | ExportFormatArg::Usdz
    )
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
