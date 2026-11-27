#![forbid(unsafe_code)]

mod inspect;

use std::error::Error;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use baozi::export::formats::gltf::GltfBuffer;
use baozi::export::{ExportMode, Exporter};
use baozi::postprocess::PassContext;
use baozi::{
    Diagnostic, ImportMode, ImportReport, Importer, Pipeline, PostProcessFlags, SceneSpace,
};
use clap::{Args, Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(name = "baozi", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print an asset's scene summary and diagnostics.
    Inspect {
        input: PathBuf,
        /// Write one JSON report to stdout.
        #[arg(long)]
        json: bool,
        /// Import using Baozi's strict mode.
        #[arg(long)]
        strict: bool,
    },
    /// Import an asset and check its scene structure.
    Validate {
        input: PathBuf,
        /// Import using Baozi's strict mode.
        #[arg(long)]
        strict: bool,
    },
    /// Import an asset, apply requested passes, and export by file extension.
    Convert(Convert),
}

#[derive(Args)]
struct Convert {
    #[arg(value_name = "IN")]
    input: PathBuf,
    #[arg(value_name = "OUT")]
    output: PathBuf,
    /// Target scene conventions before export.
    #[arg(long, value_enum)]
    space: Option<Space>,
    /// Geometry processing preset.
    #[arg(long, value_enum, default_value_t = Preset::None)]
    preset: Preset,
    /// Reflect V when the target space does not specify a UV origin.
    #[arg(long)]
    flip_uvs: bool,
    /// Optimize materials, the scene graph, meshes, and vertex cache locality.
    #[arg(long)]
    optimize: bool,
    /// Use strict import and export modes.
    #[arg(long)]
    strict: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Space {
    Wgpu,
    Directx,
    Unity,
    Unreal,
    Gltf,
    Blender,
}

impl From<Space> for SceneSpace {
    fn from(space: Space) -> Self {
        match space {
            Space::Wgpu => Self::WGPU,
            Space::Directx => Self::DIRECTX,
            Space::Unity => Self::UNITY,
            Space::Unreal => Self::UNREAL,
            Space::Gltf => Self::GLTF,
            Space::Blender => Self::BLENDER,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Preset {
    None,
    Fast,
    Quality,
    Max,
}

impl Convert {
    fn pipeline(&self) -> Option<Pipeline> {
        use PostProcessFlags as Flags;

        let mut flags = Flags::empty();
        flags.set(Flags::FLIP_UVS, self.flip_uvs);
        if self.optimize {
            flags.insert(
                Flags::REMOVE_REDUNDANT_MATERIALS
                    | Flags::OPTIMIZE_GRAPH
                    | Flags::OPTIMIZE_MESHES
                    | Flags::OPTIMIZE_VERTEX_CACHE,
            );
            // glTF writes polygons as triangles, so optimize the eventual triangle order.
            let gltf_output = self
                .output
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.rsplit_once('.'))
                .is_some_and(|(_, ext)| {
                    ext.eq_ignore_ascii_case("glb") || ext.eq_ignore_ascii_case("gltf")
                });
            flags.set(Flags::TRIANGULATE, gltf_output);
        }

        let preset = match self.preset {
            Preset::None if flags.is_empty() && self.space.is_none() => return None,
            Preset::None => Pipeline::new(),
            Preset::Fast => Pipeline::realtime_fast(),
            Preset::Quality => Pipeline::realtime_quality(),
            Preset::Max => Pipeline::max_quality(),
        }
        .with_flags(flags);

        Some(match self.space {
            Some(space) => preset.with_target_space(space.into()),
            None => preset,
        })
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let result = run(cli.command, &mut stdout, &mut stderr)
        .and_then(|()| stdout.flush().map_err(Into::into));
    if let Err(error) = result {
        let _ = writeln!(stderr, "error: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(
    command: Command,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    match command {
        Command::Inspect {
            input,
            json,
            strict,
        } => {
            let report = import(&input, strict)?;
            if json {
                inspect::write_json(&report, stdout)?;
            } else {
                write_import_diagnostics(&report.diagnostics, stderr)?;
                inspect::write_text(&report, stdout)?;
            }
        }
        Command::Validate { input, strict } => {
            let report = import(&input, strict)?;
            write_import_diagnostics(&report.diagnostics, stderr)?;
            report
                .scene
                .validate()
                .map_err(|error| format!("validate {}: {error}", input.display()))?;
            writeln!(stdout, "Valid asset {}", input.display())?;
        }
        Command::Convert(args) => convert(args, stdout, stderr)?,
    }
    Ok(())
}

fn import(path: &Path, strict: bool) -> Result<ImportReport, String> {
    let mode = if strict {
        ImportMode::Strict
    } else {
        ImportMode::Lenient
    };
    Importer::default()
        .with_mode(mode)
        .read_file(path)
        .map_err(|error| format!("import {}: {error}", path.display()))
}

fn write_import_diagnostics(diagnostics: &[Diagnostic], stderr: &mut impl Write) -> io::Result<()> {
    for diagnostic in diagnostics {
        writeln!(stderr, "import: {diagnostic}")?;
    }
    Ok(())
}

fn convert(
    args: Convert,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let mut imported = import(&args.input, args.strict)?;
    write_import_diagnostics(&imported.diagnostics, stderr)?;

    if let Some(pipeline) = args.pipeline() {
        let mut context = PassContext::default();
        let result = pipeline.run_with(&mut imported.scene, &mut context);
        for diagnostic in context.diagnostics() {
            writeln!(
                stderr,
                "postprocess: warning[{}]: {}",
                diagnostic.pass, diagnostic.message
            )?;
        }
        result.map_err(|error| format!("postprocess {}: {error}", args.input.display()))?;
    }

    let mode = if args.strict {
        ExportMode::Strict
    } else {
        ExportMode::Lenient
    };
    let exported = Exporter::default()
        .with_mode(mode)
        .with_option(GltfBuffer::Embedded)
        .export_to_file(&args.output, &imported.scene)
        .map_err(|error| format!("export {}: {error}", args.output.display()))?;
    for diagnostic in exported.diagnostics {
        writeln!(stderr, "export: {diagnostic}")?;
    }
    writeln!(
        stdout,
        "Wrote {} ({})",
        args.output.display(),
        exported.format.name
    )?;
    Ok(())
}
