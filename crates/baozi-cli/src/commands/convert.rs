//! Import, condition, and export a scene with optional conversion reporting.

mod bake;
mod presets;
mod projection;

use std::error::Error;
use std::sync::Arc;

use baozi::export::formats::gltf::{GltfBufferLayout, GltfCompression, GltfImageLayout};
use baozi::export::formats::{UsdExportOptions, ply::PlyEncoding, stl::StlEncoding};
use baozi::export::{
    ExportDiagnostic, ExportError, ExportMode, ExportReport, Exporter, SidecarPolicy,
};
use baozi::import::Severity;
use baozi::postprocess::{
    NormalizeAnchor, NormalizeScene, PassContext, PostProcessError, PostProcessPass,
    PostProcessProgress,
};
use baozi::{CancellationToken, ImportLimits, Pipeline, Scene, SceneSpace, ThreadPoolBuilder};
use clap::ValueEnum as _;
use serde_json::{Value, json};

use super::{
    format_preserves_physics, importer, mating, paths::ProtectedInputs, pose, read, summary_counts,
    with_collision_geometry,
};
use crate::cli::{
    Buffer, BuildArgs, Compression, ConvertArgs, ExportFormatArg, Images, LossPolicy,
    NormalHandedness, Preset, Space, Unit, UsdPhysicsDialectArg, is_usd_output,
};
use crate::output::{OutputContext, diagnostic_json, diagnostics_json};
use presets::PresetOptions;

pub(super) fn export_severity(diagnostic: &ExportDiagnostic) -> Severity {
    if diagnostic.informational {
        Severity::Info
    } else {
        Severity::Warning
    }
}

pub(super) fn build_delivery(
    args: &BuildArgs,
    limits: ImportLimits,
    context: &mut PassContext<'_>,
) -> (Option<Pipeline>, GltfCompression, NormalHandedness) {
    let delivery = ConvertArgs {
        input: args.recipe.clone(),
        output: args
            .out()
            .map(|path| match args.format {
                Some(format) => path.with_extension(format.extension()),
                None => path.to_owned(),
            })
            .unwrap_or_default(),
        target: args.target,
        normal_handedness: Some(args.normal_handedness),
        space: None,
        unit: None,
        center: false,
        ground: false,
        normalize_extent: None,
        preset: Preset::None,
        flip_uvs: false,
        normalize_vrm: false,
        sanitize_animations: false,
        bake_euler: false,
        reorder_skin: false,
        split_clip: Vec::new(),
        keep_split_sources: false,
        uv: args.uv,
        spatial: args.spatial,
        usd_physics_dialect: args.usd_physics_dialect,
        optimize: None,
        loss_policy: LossPolicy::Lenient,
        scene: None,
        compress: None,
        texture_format: None,
        mipmaps: None,
        max_texture_size: None,
        ktx2_supercompression: None,
        jpeg_quality: None,
        simplify: None,
        project_albedo: Vec::new(),
        project_normal: Vec::new(),
        project_roughness: Vec::new(),
        project_resolution: None,
        bake_frame: None,
        bake_clip: None,
        gltf_buffer: Buffer::Embedded,
        gltf_images: Images::Embedded,
        stl_ascii: false,
        ply_ascii: false,
        overwrite: args.overwrite,
        dry_run: args.dry_run,
        threads: 1,
        progress: false,
        json: args.json,
        import: Default::default(),
    };
    let options = PresetOptions::resolve(&delivery);
    delivery.warn_target_profile(options.gltf_output, context);
    (
        options.pipeline(&delivery, limits, None),
        options.compress.into(),
        options.normal_handedness(&delivery),
    )
}

impl ConvertArgs {
    fn warn_target_profile(&self, gltf_output: bool, context: &mut PassContext<'_>) {
        if gltf_output
            && let Some((code, message)) = self.target.and_then(|target| target.gltf_profile())
        {
            context.warn_with_code("target", code, message);
        }
    }

    fn writes(&self, extension: &str) -> bool {
        self.output
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.rsplit_once('.'))
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case(extension))
    }

    fn is_gltf_output(&self) -> bool {
        self.writes("gltf") || self.writes("glb")
    }

    fn normalization(&self) -> Option<NormalizeCoordinates> {
        let anchor = if self.center {
            NormalizeAnchor::Center
        } else if self.ground {
            NormalizeAnchor::GroundOnUpAxis
        } else {
            NormalizeAnchor::None
        };
        let pass = NormalizeScene::new(anchor);
        if let Some(extent) = self.normalize_extent {
            Some(NormalizeCoordinates(pass.with_target_extent(extent)))
        } else {
            (anchor != NormalizeAnchor::None).then_some(NormalizeCoordinates(pass))
        }
    }

    pub(crate) fn check_flags(&self) -> Result<(), &'static str> {
        projection::check_flags(self)?;
        if self.usd_physics_dialect != UsdPhysicsDialectArg::Core
            && !self
                .output
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(is_usd_output)
        {
            return Err("--usd-physics-dialect requires OpenUSD output.");
        }
        let options = PresetOptions::resolve(self);
        if options.gltf_output {
            if !matches!(self.space, None | Some(Space::Gltf)) {
                return Err(
                    "glTF and GLB outputs use glTF conventions. Omit --space or use --space gltf.",
                );
            }
            if !matches!(self.unit, None | Some(Unit::M)) {
                return Err("glTF and GLB use meters. Omit --unit or use --unit m.");
            }
            if self.writes("glb") && matches!(self.gltf_buffer, Buffer::Separate) {
                return Err("A separate glTF buffer requires .gltf output.");
            }
        } else if options.texture_format.requires_gltf() {
            return Err("Web, WebP, and KTX2 texture formats require .gltf or .glb output.");
        } else if !matches!(options.compress, Compression::None)
            || !matches!(self.gltf_buffer, Buffer::Embedded)
            || !matches!(self.gltf_images, Images::Embedded)
        {
            return Err("Compression and glTF resource placement require .gltf or .glb output.");
        }
        options.check_texture_flags(self)?;
        if self.stl_ascii && !self.writes("stl") {
            return Err("--stl-ascii requires .stl output.");
        }
        if self.ply_ascii && !self.writes("ply") {
            return Err("--ply-ascii requires .ply output.");
        }
        Ok(())
    }

    pub(super) fn run(
        self,
        cancellation: &CancellationToken,
        output: &mut OutputContext,
    ) -> Result<(), Box<dyn Error>> {
        let options = PresetOptions::resolve(&self);
        let limits = ImportLimits::from(&self.import.limits);
        let protected = if self.project_albedo.is_empty() {
            None
        } else {
            let inputs =
                projection::input_paths(&self).chain(std::iter::once(self.input.as_path()));
            let protected = ProtectedInputs::snapshot(inputs)?;
            protected.check_outputs([self.output.as_path()])?;
            Some(protected)
        };
        let projection = projection::load(&self, limits, cancellation)?;
        let progress = self.progress && !output.quiet();
        let pool = match self.threads {
            1 => None,
            0 => Some(ThreadPoolBuilder::new().build()?),
            count => Some(ThreadPoolBuilder::new().num_threads(count).build()?),
        }
        .map(Arc::new);
        let mut importer = importer(
            self.import.strict,
            self.import.gltf_strict_preset,
            limits,
            self.scene,
            cancellation,
        );
        let robotics_output = self.writes("urdf") || self.writes("mjcf");
        if ExportFormatArg::value_variants()
            .iter()
            .copied()
            .any(|format| format_preserves_physics(format) && self.writes(format.extension()))
        {
            importer = with_collision_geometry(importer);
        }
        if let Some(pool) = &pool {
            importer = importer.with_thread_pool(Arc::clone(pool));
        }
        if progress {
            importer = importer.with_progress(|event| {
                OutputContext::progress("import", event.stage, event.fraction);
            });
        }
        let mut imported = read(&importer, &self.input, self.scene, !self.json, output)?;
        let input_space = imported.scene.space;
        let counts_before = self
            .json
            .then(|| Value::from_iter(summary_counts(&imported.scene)));
        let projection_trace = (projection.is_some()
            && self.bake_frame.is_none()
            && mating::has_metadata(&imported.scene))
        .then(|| Arc::new(mating::ProjectionTrace::default()));
        let projection =
            projection.map(|pass| mating::TrackedProjection::new(pass, projection_trace.clone()));
        let pipeline = options.pipeline(&self, limits, projection);
        let conditions_scene = pipeline.is_some() || self.bake_frame.is_some();
        let (mut relations, mut dropped_mating) = if conditions_scene {
            mating::read_metadata(&imported.scene, imported.format.id == "gltf", cancellation)?
        } else {
            (Vec::new(), 0)
        };

        if let Some(seconds) = self.bake_frame {
            if progress {
                OutputContext::progress("bake", "evaluate", None);
            }
            let request = pose::request(seconds, self.bake_clip.as_deref())
                .map_err(|error| format!("bake {}: {error}", self.input.display()))?;
            bake::bake(&mut imported.scene, &request, limits, cancellation)
                .map_err(|error| format!("bake {}: {error}", self.input.display()))?;
            // Baking rebuilds placements and their local frames without an arena remap.
            dropped_mating += relations.len();
            relations.clear();
            if progress {
                OutputContext::progress("bake", "complete", Some(1.0));
            }
        }

        let mut postprocess_diagnostics: Vec<Value> = Vec::new();
        if conditions_scene {
            let report = |event: PostProcessProgress<'_>| {
                OutputContext::progress("postprocess", event.pass, Some(event.fraction));
            };
            let mut context = PassContext::default().with_cancellation(cancellation.clone());
            self.warn_target_profile(options.gltf_output, &mut context);
            if let Some(pool) = pool.as_deref() {
                context = context.with_thread_pool(pool);
            }
            if progress {
                context = context.with_progress(&report);
            }
            let result = (|| -> Result<(), Box<dyn Error>> {
                if let Some(pipeline) = pipeline {
                    dropped_mating += mating::run_conversion(
                        &pipeline,
                        &mut imported.scene,
                        &mut context,
                        &mut relations,
                        projection_trace.as_deref(),
                        cancellation,
                    )?;
                }
                if self.normalize_extent.is_some() {
                    // A physical size fit can change the declared world-meter gap.
                    dropped_mating += relations.len();
                    relations.clear();
                }
                mating::write_conversion_metadata(&mut imported.scene, &relations);
                if let Some(message) = mating::unmapped_message(dropped_mating) {
                    context.warn_with_code("contact", mating::UNMAPPED_CODE, message);
                }
                Ok(())
            })();
            if self.json && result.is_ok() {
                postprocess_diagnostics.extend(context.diagnostics().iter().map(|diagnostic| {
                    diagnostic_json(
                        Severity::Warning,
                        diagnostic.code,
                        &diagnostic.message,
                        None,
                    )
                }));
            } else {
                for diagnostic in context.diagnostics() {
                    output.diagnostic("postprocess", Severity::Warning, diagnostic)?;
                }
            }
            result.map_err(|error| format!("postprocess {}: {error}", self.input.display()))?;
        }

        let mut exporter = Exporter::default()
            .with_cancellation(cancellation.clone())
            .with_mode(self.loss_policy.into())
            .with_option(GltfBufferLayout::from(self.gltf_buffer))
            .with_option(GltfCompression::from(options.compress))
            .with_option(GltfImageLayout::from(self.gltf_images))
            .with_option(
                UsdExportOptions::default().with_physics_dialect(self.usd_physics_dialect.into()),
            );
        if self.overwrite {
            exporter = exporter.with_option(SidecarPolicy::Overwrite);
        }
        if self.stl_ascii {
            exporter = exporter.with_option(StlEncoding::Ascii);
        }
        if self.ply_ascii {
            exporter = exporter.with_option(PlyEncoding::Ascii);
        }
        if progress {
            exporter = exporter.with_progress(|event| {
                OutputContext::progress("export", event.stage, event.fraction);
            });
        }
        let (exported, dry_run) = self
            .export(&exporter, &imported.scene, protected.as_ref())
            .map_err(|error| format!("export {}: {error}", self.output.display()))?;
        if let Some(counts_before) = counts_before {
            let output_space = if options.gltf_output {
                SceneSpace::GLTF
            } else if robotics_output {
                SceneSpace::BLENDER
            } else {
                imported.scene.space
            };
            let export_diagnostics: Vec<_> = exported
                .diagnostics
                .iter()
                .map(|diagnostic| {
                    diagnostic_json(
                        export_severity(diagnostic),
                        diagnostic.code,
                        &diagnostic.message,
                        None,
                    )
                })
                .collect();
            let mut summary = json!({
                "input": self.input.to_string_lossy(),
                "output": self.output.to_string_lossy(),
                "input_format": imported.format.id,
                "output_format": exported.format.id,
                "input_space": input_space,
                "output_space": output_space,
                "counts_before": counts_before,
                "counts_after": Value::from_iter(summary_counts(&imported.scene)),
                "diagnostics": {
                    "import": diagnostics_json(&imported.diagnostics),
                    "postprocess": postprocess_diagnostics,
                    "export": export_diagnostics,
                },
            });
            if let Some(target) = self.target {
                summary["target"] = json!(target);
            }
            if let Some(dry_run) = dry_run {
                summary["dry_run"] = json!(true);
                summary["output_bytes"] = json!(dry_run.output_bytes);
                summary["sidecar_count"] = json!(dry_run.sidecar_count);
            }
            output.json(&summary)?;
        } else {
            for diagnostic in &exported.diagnostics {
                output.diagnostic("export", export_severity(diagnostic), diagnostic)?;
            }
            if !output.quiet() {
                let path = self.output.display();
                let format = exported.format.name;
                if let Some(DryRun {
                    output_bytes,
                    sidecar_count,
                }) = dry_run
                {
                    output.heading(
                        "Dry run:",
                        format_args!(" would write {path} ({format}, {output_bytes} bytes, {sidecar_count} sidecar(s))"),
                    )?;
                } else {
                    output.heading("Wrote", format_args!(" {path} ({format})"))?;
                }
            }
        }
        Ok(())
    }

    fn export(
        &self,
        exporter: &Exporter,
        scene: &Scene,
        protected: Option<&ProtectedInputs>,
    ) -> Result<(ExportReport, Option<DryRun>), Box<dyn Error>> {
        if !self.dry_run && protected.is_none() {
            return exporter
                .export_to_file(&self.output, scene)
                .map(|report| (report, None))
                .map_err(Into::into);
        }
        let raw_filename = self
            .output
            .as_os_str()
            .as_encoded_bytes()
            .rsplit(|&byte| std::path::is_separator(char::from(byte)))
            .next();
        if matches!(raw_filename, Some(b"" | b".")) {
            return Err(ExportError::invalid_data(
                "expected an output filename without a trailing separator or dot component",
            )
            .into());
        }
        let output_name = self
            .output
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .ok_or_else(|| ExportError::invalid_data("expected a UTF-8 output filename"))?;
        let (assets, report) = exporter.export_to_memory(output_name, scene)?;
        if let Some(protected) = protected {
            let sidecars = assets
                .sidecars
                .iter()
                .map(|(name, _)| self.output.with_file_name(name))
                .collect::<Vec<_>>();
            protected.check_outputs(
                std::iter::once(self.output.as_path()).chain(sidecars.iter().map(|p| p.as_path())),
            )?;
        }
        if !self.dry_run {
            // Native publication uses the same deterministic asset names and the exporter’s
            // staged sidecar rollback and cancellation handling.
            drop(assets);
            return Ok((exporter.export_to_file(&self.output, scene)?, None));
        }
        let dry_run = DryRun {
            output_bytes: assets.primary.len(),
            sidecar_count: assets.sidecars.len(),
        };
        Ok((report, Some(dry_run)))
    }
}

struct DryRun {
    output_bytes: usize,
    sidecar_count: usize,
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

impl From<LossPolicy> for ExportMode {
    fn from(policy: LossPolicy) -> Self {
        match policy {
            LossPolicy::Lenient => Self::Lenient,
            LossPolicy::Strict => Self::Strict,
        }
    }
}

impl Unit {
    const fn meters(self) -> f64 {
        match self {
            Self::Mm => 0.001,
            Self::Cm => 0.01,
            Self::M => 1.0,
            Self::In => 0.0254,
        }
    }
}

impl From<Buffer> for GltfBufferLayout {
    fn from(buffer: Buffer) -> Self {
        match buffer {
            Buffer::Auto => Self::Auto,
            Buffer::Embedded => Self::Embedded,
            Buffer::Separate => Self::Separate,
        }
    }
}

impl From<Images> for GltfImageLayout {
    fn from(images: Images) -> Self {
        match images {
            Images::Embedded => Self::EmbeddedInBuffer,
            Images::Separate => Self::SeparateFiles,
        }
    }
}

struct NormalizeCoordinates(NormalizeScene);

impl PostProcessPass for NormalizeCoordinates {
    fn name(&self) -> &'static str {
        self.0.name()
    }

    fn validate(&self, scene: &Scene) -> Result<(), PostProcessError> {
        self.0.validate(scene)
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        let unit = scene.space.unit_scale_to_meters.take();
        let result = self.0.run(scene, context);
        scene.space.unit_scale_to_meters = unit;
        result
    }
}
