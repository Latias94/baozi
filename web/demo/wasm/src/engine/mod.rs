pub mod diff;
pub mod inspect;
pub mod meshlets;
pub mod modeling;
pub mod pipeline;
pub mod zip_writer;

use baozi::formats::mjcf::MjcfImporter;
use baozi::import::{FormatImporter, MatchConfidence, ProbeInput};
use baozi::io::AssetHandle;
use baozi::scene::Scene;
use baozi::{
    AssetIo, AssetPath, CustomPropertiesOptions, ImportLimits, ImportMode, ImportOptions,
    ImportReport, Importer, IoError, MemoryAssetIo, SharedBytes, ZipAssetIo,
};
use serde::{Deserialize, Serialize};

use self::diff::{SceneDiffDto, diff_scenes};
use self::inspect::{
    BudgetDto, DiagnosticDto, ObservationDto, QualityAndHashDto, SceneInspectionDto,
    build_inspection, compute_quality_and_hash, diagnostic_dto, observation_dto, total_image_bytes,
};
use self::meshlets::{MeshletGeometryPayload, build_scene_meshlets};
use self::pipeline::{
    ExportConfig, ExportOutput, PipelineConfig, PipelineSummaryDto, build_preview_glb,
    export_scene, run_pipeline,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LoadConfig {
    pub strict: bool,
    pub capture_custom_properties: bool,
    pub max_file_mb: u64,
    pub max_total_mb: u64,
    pub max_image_mb: u64,
}

impl Default for LoadConfig {
    fn default() -> Self {
        Self {
            strict: false,
            capture_custom_properties: true,
            max_file_mb: 64,
            max_total_mb: 192,
            max_image_mb: 128,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LoadedSummaryResponse {
    pub inspection: SceneInspectionDto,
    pub preview_glb_bytes: usize,
}

pub struct LoadedOutcome {
    pub summary: LoadedSummaryResponse,
    pub preview_glb: Vec<u8>,
}

pub struct PipelinePreviewOutcome {
    pub inspection: SceneInspectionDto,
    pub summary: PipelineSummaryDto,
    pub preview_glb: Vec<u8>,
}

#[derive(Default)]
pub struct WorkbenchSession {
    modeling_session: Option<baozi::session::Session>,
    modeling_source: String,
    modeling_history_truncated: bool,
    modeling_preview_limits: Option<ImportLimits>,
    original_scene: Option<Scene>,
    active_scene: Option<Scene>,
    format_id: String,
    format_name: String,
    primary_name: String,
    diagnostics: Vec<DiagnosticDto>,
    observations: Vec<ObservationDto>,
    budget: Option<BudgetDto>,
}

impl WorkbenchSession {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load_files(
        &mut self,
        files: Vec<(String, Vec<u8>)>,
        primary_hint: Option<String>,
        config: &LoadConfig,
        mut on_progress: impl FnMut(&str, Option<f32>),
    ) -> Result<LoadedOutcome, String> {
        if files.is_empty() {
            return Err("no files provided".into());
        }

        let limits = ImportLimits::default()
            .with_max_files(512)
            .with_max_file_bytes(config.max_file_mb.clamp(1, 256) * 1024 * 1024)
            .with_max_total_bytes(config.max_total_mb.clamp(2, 512) * 1024 * 1024)
            .with_max_image_bytes(config.max_image_mb.clamp(1, 256) * 1024 * 1024)
            .with_max_vertices(8_000_000)
            .with_max_indices(24_000_000);

        let total_input_bytes: u64 = files.iter().map(|(_, b)| b.len() as u64).sum();

        let mode = if config.strict {
            ImportMode::Strict
        } else {
            ImportMode::Lenient
        };

        let mut options = ImportOptions::default().with_mode(mode).with_limits(limits);
        if config.capture_custom_properties {
            options = options.with_option(CustomPropertiesOptions::CaptureAll);
        }

        on_progress("import", Some(0.15));
        let (primary_name, report) = import_bundle(files, primary_hint, &limits, &options)?;

        on_progress("inspect", Some(0.65));
        let (format_id, format_name) = (report.format.id, report.format.name);
        on_progress("preview", Some(0.85));
        let preview_glb = build_preview_glb(&report.scene)?;
        let preview_glb_bytes = preview_glb.len();
        let inspection = self.install_scene(
            report,
            format_id,
            format_name,
            &primary_name,
            total_input_bytes,
            &limits,
        );

        on_progress("complete", Some(1.0));
        Ok(LoadedOutcome {
            summary: LoadedSummaryResponse {
                inspection,
                preview_glb_bytes,
            },
            preview_glb,
        })
    }

    fn install_scene(
        &mut self,
        report: ImportReport,
        format_id: &str,
        format_name: &str,
        primary_name: &str,
        total_input_bytes: u64,
        limits: &ImportLimits,
    ) -> SceneInspectionDto {
        let diagnostics: Vec<DiagnosticDto> = report
            .diagnostics
            .iter()
            .map(|d| diagnostic_dto(d))
            .collect();
        let observations: Vec<ObservationDto> =
            report.observed_assets.iter().map(observation_dto).collect();
        let loaded_files = observations.iter().filter(|o| o.status == "loaded").count();
        let missing_files = observations
            .iter()
            .filter(|o| o.status == "missing")
            .count();
        let failed_files = observations.iter().filter(|o| o.status == "failed").count();

        let budget = BudgetDto {
            input_bytes: total_input_bytes,
            loaded_files,
            missing_files,
            failed_files,
            total_image_bytes: total_image_bytes(&report.scene),
            max_file_bytes: limits.max_file_bytes,
            max_total_bytes: limits.max_total_bytes,
            max_image_bytes: limits.max_image_bytes,
        };

        let inspection = build_inspection(
            &report.scene,
            format_id,
            format_name,
            primary_name,
            diagnostics.clone(),
            observations.clone(),
            budget.clone(),
            false,
        );

        self.format_id = format_id.to_owned();
        self.format_name = format_name.to_owned();
        self.primary_name = primary_name.to_owned();
        self.diagnostics = diagnostics;
        self.observations = observations;
        self.budget = Some(budget);
        self.active_scene = Some(report.scene.clone());
        self.original_scene = Some(report.scene);

        inspection
    }

    pub fn apply_pipeline(
        &mut self,
        config: &PipelineConfig,
    ) -> Result<PipelinePreviewOutcome, String> {
        let original = self
            .original_scene
            .as_ref()
            .ok_or_else(|| "no scene loaded".to_owned())?;
        let (processed, summary) = run_pipeline(original, config)?;
        let preview_glb = build_preview_glb(&processed)?;
        let mut budget = self.budget.clone().unwrap_or(BudgetDto {
            input_bytes: 0,
            loaded_files: 0,
            missing_files: 0,
            failed_files: 0,
            total_image_bytes: 0,
            max_file_bytes: 64 * 1024 * 1024,
            max_total_bytes: 192 * 1024 * 1024,
            max_image_bytes: 128 * 1024 * 1024,
        });
        budget.total_image_bytes = total_image_bytes(&processed);

        let mut combined_diags = self.diagnostics.clone();
        combined_diags.extend(summary.diagnostics.clone());
        let inspection = build_inspection(
            &processed,
            &self.format_id,
            &self.format_name,
            &self.primary_name,
            combined_diags,
            self.observations.clone(),
            budget,
            false,
        );
        self.active_scene = Some(processed);
        Ok(PipelinePreviewOutcome {
            inspection,
            summary,
            preview_glb,
        })
    }

    pub fn compute_quality_and_hash(&self) -> Result<QualityAndHashDto, String> {
        let scene = self
            .active_scene
            .as_ref()
            .or(self.original_scene.as_ref())
            .ok_or_else(|| "no scene loaded".to_owned())?;
        Ok(compute_quality_and_hash(scene))
    }

    pub fn build_meshlets(
        &self,
        max_vertices: usize,
        max_triangles: usize,
        cone_weight: f32,
        preview_visibility: &[(usize, bool)],
    ) -> Result<MeshletGeometryPayload, String> {
        let scene = self
            .active_scene
            .as_ref()
            .or(self.original_scene.as_ref())
            .ok_or_else(|| "no scene loaded".to_owned())?;
        build_scene_meshlets(
            scene,
            max_vertices,
            max_triangles,
            cone_weight,
            preview_visibility,
        )
    }

    pub fn export(
        &self,
        pipe: &PipelineConfig,
        export: &ExportConfig,
    ) -> Result<ExportOutput, String> {
        let original = self
            .original_scene
            .as_ref()
            .ok_or_else(|| "no scene loaded".to_owned())?;
        export_scene(original, &self.primary_name, pipe, export)
    }

    pub fn diff_with_files(
        &self,
        files: Vec<(String, Vec<u8>)>,
        primary_hint: Option<String>,
        config: &LoadConfig,
    ) -> Result<SceneDiffDto, String> {
        let left = self
            .active_scene
            .as_ref()
            .or(self.original_scene.as_ref())
            .ok_or_else(|| "load a primary scene first".to_owned())?;
        let limits = ImportLimits::default()
            .with_max_files(512)
            .with_max_file_bytes(config.max_file_mb.clamp(1, 256) * 1024 * 1024)
            .with_max_total_bytes(config.max_total_mb.clamp(2, 512) * 1024 * 1024)
            .with_max_image_bytes(config.max_image_mb.clamp(1, 256) * 1024 * 1024);
        let mode = if config.strict {
            ImportMode::Strict
        } else {
            ImportMode::Lenient
        };
        let options = ImportOptions::default().with_mode(mode).with_limits(limits);
        let (right_name, right_report) = import_bundle(files, primary_hint, &limits, &options)?;
        Ok(diff_scenes(
            &self.primary_name,
            left,
            &right_name,
            &right_report.scene,
        ))
    }
}

fn import_bundle(
    files: Vec<(String, Vec<u8>)>,
    primary_hint: Option<String>,
    limits: &ImportLimits,
    options: &ImportOptions,
) -> Result<(String, ImportReport), String> {
    let importer = Importer::default();
    if files.len() == 1 && is_zip_archive(&files[0].0) {
        let (_, bytes) = files.into_iter().next().unwrap();
        let archive = SharedBytes::from(bytes);
        let zip = ZipAssetIo::from_bytes(archive.clone(), limits)
            .map_err(|err| format!("invalid ZIP archive: {err}"))?;
        let entry_paths: Vec<String> = zip
            .entries()
            .map(|path| path.as_str())
            .filter(|path| !is_ignored_archive_entry(path))
            .map(str::to_owned)
            .collect();
        let chosen = select_primary(&entry_paths, primary_hint.as_deref(), |path| {
            // A probe can decompress and cache the whole entry. Give each candidate
            // its own budget and leave the import's ZIP reader untouched.
            let probe = ZipAssetIo::from_bytes(archive.clone(), limits)
                .map_err(|err| format!("could not prepare ZIP XML probe for {path}: {err}"))?;
            is_mujoco_xml(&probe, path)
        })?
        .ok_or_else(|| "no supported 3D model found inside ZIP archive".to_owned())?;
        let asset_path = AssetPath::new(&chosen)
            .map_err(|err| format!("invalid archive path {chosen}: {err}"))?;
        let report = importer
            .read_asset_with(&zip, &asset_path, options)
            .map_err(|err| format!("{err}"))?;
        return Ok((chosen, report));
    }

    let mut io = MemoryAssetIo::new();
    let mut normalized_paths = Vec::with_capacity(files.len());
    for (raw_path, data) in files {
        let norm = normalize_virtual_path(&raw_path);
        if norm.is_empty() || is_ignored_archive_entry(&norm) {
            continue;
        }
        let asset_path =
            AssetPath::new(&norm).map_err(|err| format!("invalid asset path {norm}: {err}"))?;
        io.insert(asset_path, data);
        normalized_paths.push(norm);
    }
    normalized_paths.sort_unstable();
    let chosen = select_primary(&normalized_paths, primary_hint.as_deref(), |path| {
        is_mujoco_xml(&io, path)
    })?
    .or_else(|| normalized_paths.first().cloned())
    .ok_or_else(|| "no loadable files found".to_owned())?;
    let asset_path =
        AssetPath::new(&chosen).map_err(|err| format!("invalid primary path {chosen}: {err}"))?;
    let report = importer
        .read_asset_with(&io, &asset_path, options)
        .map_err(|err| format!("{err}"))?;
    Ok((chosen, report))
}

fn is_zip_archive(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("zip"))
}

fn is_ignored_archive_entry(path: &str) -> bool {
    path.starts_with("__MACOSX/")
        || path.contains("/__MACOSX/")
        || path
            .rsplit('/')
            .next()
            .is_some_and(|f| f.starts_with("._") || f == ".DS_Store")
}

fn normalize_virtual_path(raw: &str) -> String {
    raw.replace('\\', "/")
        .trim_start_matches('/')
        .trim_start_matches("./")
        .to_owned()
}

fn select_primary(
    paths: &[String],
    hint: Option<&str>,
    probe_xml: impl Fn(&str) -> Result<bool, String>,
) -> Result<Option<String>, String> {
    if let Some(hint) = hint {
        let norm = normalize_virtual_path(hint);
        if let Some(found) = paths.iter().find(|p| *p == &norm) {
            return Ok(Some(found.clone()));
        }
    }
    const PRIORITY_EXTS: &[&str] = &[
        "urdf", "mjcf", "bvh", "glb", "gltf", "vrm", "usdz", "usdc", "usda", "usd", "fbx", "dae",
        "3mf", "obj", "ply", "stl",
    ];
    let mut candidates: Vec<_> = paths.iter().map(String::as_str).collect();
    candidates.sort_unstable_by_key(|&path| (path.matches('/').count(), path));
    for ext in PRIORITY_EXTS {
        if let Some(&found) = candidates.iter().find(|path| has_extension(path, ext)) {
            return Ok(Some(found.to_owned()));
        }
        // MuJoCo's generic extension also appears in unrelated sidecars. Probe these
        // candidates before choosing geometry that could belong to the robot.
        if *ext == "mjcf" {
            let mut first_error = None;
            for &path in candidates.iter().filter(|path| has_extension(path, "xml")) {
                match probe_xml(path) {
                    Ok(true) => return Ok(Some(path.to_owned())),
                    Ok(false) => {}
                    Err(error) => {
                        first_error.get_or_insert(error);
                    }
                }
            }
            if let Some(error) = first_error {
                return Err(error);
            }
        }
    }
    Ok(None)
}

fn has_extension(path: &str, extension: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, actual)| actual.eq_ignore_ascii_case(extension))
}

fn is_mujoco_xml(io: &dyn AssetIo, path: &str) -> Result<bool, String> {
    let asset_path =
        AssetPath::new(path).map_err(|err| format!("invalid XML path {path}: {err}"))?;
    let bytes = match io.open(&asset_path) {
        Ok(AssetHandle::Bytes(bytes)) => bytes,
        Err(err @ IoError::LimitExceeded { .. }) => {
            return Err(format!("could not probe XML model {path}: {err}"));
        }
        _ => return Ok(false),
    };
    let header = &bytes[..bytes.len().min(4096)];
    Ok(MjcfImporter.can_read(&ProbeInput::new(
        header,
        Some("xml"),
        Some(bytes.len() as u64),
    )) == MatchConfidence::High)
}

pub fn supported_formats_json() -> String {
    let importer = Importer::default();
    let formats: Vec<serde_json::Value> = importer
        .registry()
        .formats()
        .map(|f| {
            serde_json::json!({
                "id": f.id,
                "name": f.name,
                "extensions": f.extensions,
            })
        })
        .collect();
    serde_json::to_string(&formats).unwrap_or_else(|_| "[]".into())
}

#[allow(dead_code)]
fn _assert_asset_io_object_safe(_: &dyn AssetIo) {}
