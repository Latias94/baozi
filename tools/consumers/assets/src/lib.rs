#![forbid(unsafe_code)]

//! A concrete offline consumer using only public Baozi and native-candidate APIs.

mod animation;
mod buffers;
pub mod comparison;
mod evaluation;
mod normal_policy;

pub use animation::{AnimationCurve, AnimationTimeTrack, Channel, ChannelTarget, Clip};
pub use buffers::*;
pub use evaluation::*;
pub use normal_policy::{NormalIntent, NormalPolicyCause, NormalPolicyFailure};

use std::{path::Path, time::Instant};

use baozi::{
    AssetIo, AssetPath, Axis, FrontFaceWinding, Handedness, ImportConfigOverlay, ImportEvidence,
    ImportOperationControl, ImportRequest, ImportRequestLayer, Importer, OptionCompileLimits,
    ResourceLimitsOverlay, TargetSpace,
    postprocess::{
        LengthRounding, NormalOrientation, PostProcessBudgets, PostProcessControl,
        PostProcessOutcome, PostProcessReport, SpaceConversionOptions, TrianglePreparationOptions,
        convert_scene_space, prepare_scene_triangles, prepare_triangles,
    },
};
use baozi_native_io_candidate::{FileSystemAssetIo, NativeDirectoryCapability};
use normal_policy::{PreparationIntent, PreparationPlan};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub target: TargetSpace,
    pub source_assumptions: Option<TargetSpace>,
    pub max_work_units: u64,
    pub postprocess_budgets: PostProcessBudgets,
    /// Field completion or an explicit geometry edit; this does not certify rendered shading.
    pub normal_intent: NormalIntent,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            target: TargetSpace::try_new(
                Handedness::Left,
                Axis::PositiveY,
                Axis::NegativeZ,
                0.01,
                FrontFaceWinding::CounterClockwise,
            )
            .expect("fixed application coordinate convention is valid"),
            source_assumptions: None,
            max_work_units: 200_000_000,
            postprocess_budgets: PostProcessBudgets::default(),
            normal_intent: NormalIntent::SourceFormat,
        }
    }
}

#[derive(Debug, Default)]
pub struct Metrics {
    pub import_micros: u128,
    pub postprocess_micros: u128,
    pub buffers_micros: u128,
    pub import_peak_live_bytes: u64,
    pub import_work: u64,
    pub postprocess_work_actions: u64,
    pub postprocess_work_action_contract: Option<&'static str>,
    /// Maximum operation-local peak, not a sum or an aggregate physical-memory peak.
    pub max_postprocess_peak_live_bytes: u64,
    pub changed_operations: usize,
    pub selected_geometry_reconstructions: u32,
}

#[derive(Debug)]
pub struct Output {
    pub asset: ApplicationAsset,
    pub metrics: Metrics,
    /// The original import evidence remains readable after Scene destruction.
    pub import_evidence: ImportEvidence,
}

pub fn process_file(root: &Path, relative: &str, options: Options) -> Result<Output> {
    let io = FileSystemAssetIo::from_capability(NativeDirectoryCapability::open_ambient(root)?);
    process(&io, AssetPath::new(relative)?, options)
}

/// Load a file in [`TargetSpace::STANDARD`], completing missing glTF normals on lit surfaces.
pub fn process_file_for_render(root: &Path, relative: &str) -> Result<Output> {
    let io = FileSystemAssetIo::from_capability(NativeDirectoryCapability::open_ambient(root)?);
    process_with_intent(
        &io,
        AssetPath::new(relative)?,
        Options {
            target: TargetSpace::STANDARD,
            ..Options::default()
        },
        PreparationIntent::Render,
    )
}

pub fn process(io: &dyn AssetIo, source: AssetPath, options: Options) -> Result<Output> {
    process_with_intent(
        io,
        source,
        options,
        PreparationIntent::WholeScene(options.normal_intent),
    )
}

fn process_with_intent(
    io: &dyn AssetIo,
    source: AssetPath,
    options: Options,
    intent: PreparationIntent,
) -> Result<Output> {
    let importer = Importer::new()?;
    let mut limits = ResourceLimitsOverlay::default();
    limits.max_work_units = Some(options.max_work_units);
    let request = importer.plan(
        &ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
            ImportConfigOverlay::default().with_resource_limits(limits),
        )),
        OptionCompileLimits::default(),
    )?;
    let started = Instant::now();
    let report = request
        .read_asset(io, source, ImportOperationControl::default())
        .map_err(baozi::Error::from)?;
    let mut metrics = Metrics {
        import_micros: started.elapsed().as_micros(),
        import_peak_live_bytes: report.resource_usage().peak_live_bytes(),
        import_work: report.resource_usage().consumed_work(),
        ..Metrics::default()
    };
    let started = Instant::now();
    let PreparationPlan {
        normals,
        tangents,
        targets,
    } = match normal_policy::plan(&report, intent) {
        Ok(plan) => plan,
        Err(cause) => return Err(Box::new(NormalPolicyFailure::new(report, cause))),
    };
    let (mut scene, import_evidence) = report.into_parts();
    let preparation = TrianglePreparationOptions {
        normals,
        tangents,
        orientation: NormalOrientation::SceneFrontFace {
            assume_unknown: options
                .source_assumptions
                .map(TargetSpace::front_face_winding),
        },
        budgets: options.postprocess_budgets,
        ..TrianglePreparationOptions::default()
    };
    let control = PostProcessControl::default();
    // Conversion from glTF to STANDARD keeps winding. ApplicationAsset expands the remaining
    // triangle strips and fans during extraction.
    let preparation_report = match targets {
        Some(targets) if targets.is_empty() => None,
        Some(targets) => Some(prepare_triangles(
            &mut scene,
            &targets,
            preparation,
            control,
        )?),
        None => Some(prepare_scene_triangles(&mut scene, preparation, control)?),
    };
    if let Some(report) = preparation_report {
        record(&mut metrics, &report);
        metrics.selected_geometry_reconstructions = match report.outcome() {
            PostProcessOutcome::Geometry(preparation) => {
                preparation.geometry_reconstruction_count()
            }
            PostProcessOutcome::Unchanged | PostProcessOutcome::SpaceConversion(_) => 0,
        };
    }
    let report = convert_scene_space(
        &mut scene,
        SpaceConversionOptions {
            target: options.target,
            source_assumptions: options.source_assumptions,
            length_rounding: LengthRounding::Allow,
        },
        PostProcessControl::default(),
    )?;
    record(&mut metrics, &report);
    drop(report);
    metrics.postprocess_micros = started.elapsed().as_micros();

    let started = Instant::now();
    let asset = ApplicationAsset::from_scene(&scene)?;
    metrics.buffers_micros = started.elapsed().as_micros();
    drop(scene);
    // Only application-owned buffers and detached import evidence escape this function.
    Ok(Output {
        asset,
        metrics,
        import_evidence,
    })
}

fn record(metrics: &mut Metrics, report: &PostProcessReport) {
    let resources = report.resources();
    metrics.postprocess_work_actions += resources.consumed_work_actions();
    metrics.postprocess_work_action_contract = Some(resources.work_action_contract());
    metrics.max_postprocess_peak_live_bytes = metrics
        .max_postprocess_peak_live_bytes
        .max(resources.peak_live_bytes());
    metrics.changed_operations += usize::from(matches!(
        report.disposition(),
        baozi::postprocess::PostProcessRunDisposition::Changed
    ));
}
