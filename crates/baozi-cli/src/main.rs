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
use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum, error::ErrorKind};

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
    /// Target scene conventions before export. glTF and GLB accept only `gltf`.
    ///
    /// For glTF and GLB, `gltf` is equivalent to omitting this option.
    #[arg(long, value_enum)]
    space: Option<Space>,
    /// Geometry processing preset.
    #[arg(long, value_enum, default_value_t = Preset::None)]
    preset: Preset,
    /// Reflect V when postprocessing does not set a target UV origin.
    #[arg(long)]
    flip_uvs: bool,
    /// Optimize materials, the scene graph, meshes, and vertex cache locality.
    #[arg(long)]
    optimize: bool,
    /// Import using Baozi's strict mode.
    #[arg(long)]
    strict: bool,
    /// Warn about export representation losses (lenient) or reject them (strict).
    #[arg(long, value_enum, default_value_t = LossPolicy::Lenient)]
    loss_policy: LossPolicy,
}

#[derive(Clone, Copy, ValueEnum)]
enum Space {
    Wgpu,
    Vulkan,
    Opengl,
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
            Space::Vulkan => Self::VULKAN,
            Space::Opengl => Self::OPENGL,
            Space::Directx => Self::DIRECTX,
            Space::Unity => Self::UNITY,
            Space::Unreal => Self::UNREAL,
            Space::Gltf => Self::GLTF,
            Space::Blender => Self::BLENDER,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum LossPolicy {
    Lenient,
    Strict,
}

impl From<LossPolicy> for ExportMode {
    fn from(policy: LossPolicy) -> Self {
        match policy {
            LossPolicy::Lenient => Self::Lenient,
            LossPolicy::Strict => Self::Strict,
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
    fn is_gltf_output(&self) -> bool {
        self.output
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.rsplit_once('.'))
            .is_some_and(|(_, ext)| {
                ext.eq_ignore_ascii_case("glb") || ext.eq_ignore_ascii_case("gltf")
            })
    }

    fn pipeline(&self) -> Option<Pipeline> {
        use PostProcessFlags as Flags;

        let gltf_output = self.is_gltf_output();
        // Leave source declarations intact for the glTF exporter's normalization and loss checks.
        let target_space = self.space.filter(|_| !gltf_output);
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
            flags.set(Flags::TRIANGULATE, gltf_output);
        }

        let preset = match self.preset {
            Preset::None if flags.is_empty() && target_space.is_none() => return None,
            Preset::None => Pipeline::new(),
            Preset::Fast => Pipeline::realtime_fast(),
            Preset::Quality => Pipeline::realtime_quality(),
            Preset::Max => Pipeline::max_quality(),
        }
        .with_flags(flags);

        Some(match target_space {
            Some(space) => preset.with_target_space(space.into()),
            None => preset,
        })
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Command::Convert(args) = &cli.command
        && args.is_gltf_output()
        && !matches!(args.space, None | Some(Space::Gltf))
    {
        Cli::command()
            .error(
                ErrorKind::ArgumentConflict,
                "glTF and GLB outputs use glTF conventions. Omit --space or use --space gltf.",
            )
            .exit();
    }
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

    let exported = Exporter::default()
        .with_mode(args.loss_policy.into())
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
