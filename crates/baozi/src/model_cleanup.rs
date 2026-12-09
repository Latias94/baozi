//! Post-process conditioning for recipe external assets.

use baozi_core::Scene;
use baozi_model::external::{
    ExternalAssetRequest, ExternalAssetResolver, ResolvedExternalAsset, validate_cleanup_steps,
};
use baozi_model::{
    ExternalCleanupControl, ExternalCleanupDiagnostic, ExternalCleanupReport,
    ExternalCleanupSeverity, ExternalCleanupStep, ExternalCleanupStepReport,
    ExternalCleanupStepStatus, ModelError, ModelErrorKind, ModelLedger,
};
use baozi_postprocess::{
    FixInfacingNormals, GenerateBounds, GenerateNormals, GenerateReferencedBounds,
    GenerateTangents, NormalMode, PassContext, PostProcessBudget, PostProcessDiagnosticSubject,
    PostProcessError, PostProcessErrorKind, PostProcessPass, PostProcessReport, RemoveDegenerates,
    SanitizeInvalidData, Severity, SimplifyMesh, Triangulate, UnifyAndJoinVertices,
};

mod accounting;
mod primitive_sources;

use accounting::{Geometry, pass_budget};
use primitive_sources::{PrimitiveSources, warn_empty_primitives};

const MAX_STEP_DIAGNOSTICS: usize = 1024;

/// Versioned identity of the shared cleanup adapter.
pub const CLEANUP_ADAPTER_TAG: &str = concat!("baozi/model-cleanup/v1/", env!("CARGO_PKG_VERSION"));

/// An asset resolver that uses the facade's post-process passes for external cleanup.
#[derive(Debug)]
pub struct PostProcessAssetResolver<R>(pub R);

impl<R> PostProcessAssetResolver<R> {
    /// Wraps an existing asset resolver.
    pub fn new(inner: R) -> Self {
        Self(inner)
    }

    /// Returns the wrapped resolver by value.
    pub fn into_inner(self) -> R {
        self.0
    }

    /// Borrows the wrapped resolver.
    pub fn inner(&self) -> &R {
        &self.0
    }

    /// Mutably borrows the wrapped resolver.
    pub fn inner_mut(&mut self) -> &mut R {
        &mut self.0
    }
}

impl<R: ExternalAssetResolver> ExternalAssetResolver for PostProcessAssetResolver<R> {
    fn resolve(
        &mut self,
        req: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError> {
        self.0.resolve(req, ledger)
    }

    fn condition_external(
        &self,
        scene: &mut Scene,
        steps: &[ExternalCleanupStep],
        def_name: &str,
        logical_ref: &str,
        ledger: &mut ModelLedger,
        control: &ExternalCleanupControl<'_>,
    ) -> Result<ExternalCleanupReport, ModelError> {
        condition_external_scene(scene, steps, def_name, logical_ref, ledger, control)
    }
}

/// Runs authored cleanup steps in the scene's source space.
///
/// Accepts one to 32 steps with valid parameters. Diagnostics use the input scene's indices.
/// The caller owns the working scene and its initial ledger charges. If a pass fails,
/// the caller should discard the working scene, which may contain completed edits.
pub fn condition_external_scene(
    scene: &mut Scene,
    steps: &[ExternalCleanupStep],
    def_name: &str,
    logical_ref: &str,
    ledger: &mut ModelLedger,
    control: &ExternalCleanupControl<'_>,
) -> Result<ExternalCleanupReport, ModelError> {
    check_control(control)?;
    validate_cleanup_steps(steps).map_err(|error| error.at_node(def_name))?;
    ledger.charge_buffer(steps.len(), size_of::<ExternalCleanupStepReport>())?;
    for text in [logical_ref, def_name, CLEANUP_ADAPTER_TAG] {
        ledger.charge_memory(text.len())?;
    }
    let mut reports = Vec::new();
    reports.try_reserve_exact(steps.len()).map_err(|error| {
        ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string()).at_node(def_name)
    })?;
    let mut primitive_sources = PrimitiveSources::default();

    for (step_index, &step) in steps.iter().enumerate() {
        let before = Geometry::measure(scene, control)?;
        let mut accounted = before;
        let (step_name, passes) = match step {
            ExternalCleanupStep::RemoveDegenerates {} => ("remove_degenerates", 4),
            ExternalCleanupStep::WeldVertices {} => ("weld_vertices", 2),
            ExternalCleanupStep::FixInfacingNormals {} => ("fix_infacing_normals", 1),
            ExternalCleanupStep::Simplify { .. } => ("simplify", 1),
            ExternalCleanupStep::RecomputeNormals {
                recompute_tangents, ..
            } => ("recompute_normals", 1 + usize::from(recompute_tangents)),
            _ => return Err(unsupported_step(def_name)),
        };
        ledger.charge_work(before.work().saturating_mul(passes))?;
        let budget = pass_budget(ledger, before, step);
        let mut context = pass_context(control, budget).with_max_diagnostics(MAX_STEP_DIAGNOSTICS);
        let pass_error = |error| postprocess_error(error, def_name, step_index, step_name);

        let mut diagnostics = StepDiagnostics::default();
        let status = match step {
            ExternalCleanupStep::RemoveDegenerates {} => {
                Triangulate.run(scene, &mut context).map_err(&pass_error)?;
                // A later removal can hide the extra indices and triangles created here.
                accounted = Geometry::measure(scene, control)?;
                accounted.charge_growth(before, ledger)?;
                let sanitized = SanitizeInvalidData
                    .run_with_stats(scene, &mut context)
                    .map_err(&pass_error)?;
                context.check_cancelled().map_err(&pass_error)?;
                let removed = RemoveDegenerates
                    .run_with_stats(scene, &mut context)
                    .map_err(&pass_error)?;
                let dropped_empty =
                    warn_empty_primitives(scene, &mut context).map_err(&pass_error)?;
                if dropped_empty {
                    // Diagnostics emitted so far address the primitives before compaction.
                    diagnostics.append(
                        context.into_report(),
                        &primitive_sources,
                        ledger,
                        def_name,
                    )?;
                    primitive_sources
                        .drop_empty(scene, ledger, control)
                        .map_err(|error| error.at_node(def_name))?;
                    context = pass_context(control, pass_budget(ledger, accounted, step))
                        .with_max_diagnostics(MAX_STEP_DIAGNOSTICS - diagnostics.retained.len());
                }
                let bounds = GenerateReferencedBounds
                    .run_with_stats(scene, &mut context)
                    .map_err(&pass_error)?;
                outcome(
                    before.has_triangulatable_topology
                        || sanitized.primitives_sanitized != 0
                        || removed.faces_removed != 0
                        || dropped_empty
                        || bounds.primitives_updated != 0,
                    false,
                )
            }
            ExternalCleanupStep::WeldVertices {} => {
                let stats = UnifyAndJoinVertices
                    .run_with_stats(scene, &mut context)
                    .map_err(&pass_error)?;
                context.check_cancelled().map_err(&pass_error)?;
                let bounds = GenerateBounds
                    .run_with_stats(scene, &mut context)
                    .map_err(&pass_error)?;
                outcome(
                    stats.primitives_updated != 0 || bounds.primitives_updated != 0,
                    false,
                )
            }
            ExternalCleanupStep::FixInfacingNormals {} => {
                let stats = FixInfacingNormals
                    .run_with_stats(scene, &mut context)
                    .map_err(&pass_error)?;
                ledger.charge_work(stats.nesting_work_used)?;
                outcome(
                    stats.shells_fixed != 0,
                    stats.shells_skipped_geometry != 0 || stats.shells_skipped_budget != 0,
                )
            }
            ExternalCleanupStep::Simplify {
                target_ratio,
                target_triangles,
                max_error,
                lock_boundaries,
                lock_seams,
            } => {
                let stats = simplifier(target_ratio, target_triangles, max_error)
                    .with_lock_borders(lock_boundaries)
                    .with_preserve_seams(lock_seams)
                    .run_with_stats(scene, &mut context)
                    .map_err(&pass_error)?;
                outcome(
                    stats.primitives_simplified != 0 || stats.primitives_partial != 0,
                    stats.primitives_skipped != 0 || stats.primitives_partial != 0,
                )
            }
            ExternalCleanupStep::RecomputeNormals {
                smooth_angle_deg,
                overwrite_existing,
                recompute_tangents,
            } => {
                let normals = normal_mode(smooth_angle_deg)
                    .with_overwrite(overwrite_existing)
                    .run_with_stats(scene, &mut context)
                    .map_err(&pass_error)?;
                let mut changed = normals.primitives_updated != 0;
                let mut skipped = normals.primitives_skipped != 0;
                if recompute_tangents {
                    accounted = Geometry::measure(scene, control)?;
                    accounted.charge_growth(before, ledger)?;
                    context = context.with_budget(pass_budget(ledger, accounted, step));
                    let space = scene.space;
                    let tangents = GenerateTangents::default()
                        .with_overwrite(true)
                        .with_material_uvs()
                        .run_with_stats(scene, &mut context);
                    // Tangent generation can fill in an unspecified UV origin.
                    scene.space = space;
                    let tangents = tangents.map_err(&pass_error)?;
                    changed |= tangents.tangents_modified != 0;
                    skipped |= tangents.primitives_skipped != 0;
                }
                outcome(changed, skipped)
            }
            _ => return Err(unsupported_step(def_name)),
        };

        let after = Geometry::measure(scene, control)?;
        after.charge_growth(accounted, ledger)?;
        diagnostics.append(context.into_report(), &primitive_sources, ledger, def_name)?;
        ledger.charge_memory(step_name.len())?;
        reports.push(ExternalCleanupStepReport {
            step_index,
            step_name: step_name.into(),
            status,
            triangles_before: before.triangles,
            triangles_after: after.triangles,
            vertices_before: before.vertices,
            vertices_after: after.vertices,
            dropped_diagnostics: diagnostics.dropped,
            max_dropped_severity: diagnostics.max_dropped_severity.map(cleanup_severity),
            diagnostics: diagnostics.retained,
        });
    }
    check_control(control)?;
    Ok(ExternalCleanupReport {
        logical_ref: logical_ref.into(),
        def_name: def_name.into(),
        adapter_tag: CLEANUP_ADAPTER_TAG.into(),
        steps: reports,
    })
}

fn pass_context(
    control: &ExternalCleanupControl<'_>,
    budget: PostProcessBudget,
) -> PassContext<'static> {
    let context = PassContext::new()
        .with_cancellation(control.cancellation.clone())
        .with_budget(budget);
    #[cfg(all(not(target_family = "wasm"), not(target_arch = "wasm32")))]
    let context = match control.deadline {
        Some(deadline) => context.with_deadline(deadline),
        None => context,
    };
    context
}

#[derive(Default)]
struct StepDiagnostics {
    retained: Vec<ExternalCleanupDiagnostic>,
    dropped: usize,
    max_dropped_severity: Option<Severity>,
}

impl StepDiagnostics {
    fn append(
        &mut self,
        report: PostProcessReport,
        primitive_sources: &PrimitiveSources,
        ledger: &mut ModelLedger,
        def_name: &str,
    ) -> Result<(), ModelError> {
        let count = report.diagnostics().len();
        ledger.charge_buffer(count, size_of::<ExternalCleanupDiagnostic>())?;
        self.retained.try_reserve_exact(count).map_err(|error| {
            ModelError::new(ModelErrorKind::BudgetExceeded, error.to_string()).at_node(def_name)
        })?;
        self.dropped += report.dropped_diagnostics();
        self.max_dropped_severity = self.max_dropped_severity.max(report.max_dropped_severity());
        for diagnostic in report.into_diagnostics() {
            ledger.charge_memory(diagnostic.code.len())?;
            ledger.charge_memory(diagnostic.message.capacity())?;
            let (source_mesh, source_primitive) = match diagnostic.subject {
                Some(PostProcessDiagnosticSubject::Mesh(mesh)) => (Some(mesh.index() as u32), None),
                Some(PostProcessDiagnosticSubject::Primitive { mesh, primitive }) => (
                    Some(mesh as u32),
                    primitive_sources.source_index(mesh, primitive),
                ),
                _ => (None, None),
            };
            self.retained.push(ExternalCleanupDiagnostic {
                code: diagnostic.code.into(),
                severity: cleanup_severity(diagnostic.severity),
                message: diagnostic.message,
                source_mesh,
                source_primitive,
            });
        }
        Ok(())
    }
}

fn outcome(changed: bool, skipped: bool) -> ExternalCleanupStepStatus {
    use ExternalCleanupStepStatus::{Applied, NoChange, Partial, Skipped};
    match (changed, skipped) {
        (true, true) => Partial,
        (true, false) => Applied,
        (false, true) => Skipped,
        (false, false) => NoChange,
    }
}

fn simplifier(ratio: Option<f64>, triangles: Option<u32>, max_error: Option<f64>) -> SimplifyMesh {
    let pass = match (ratio, triangles) {
        // Positive ratios below f32 precision still target one triangle.
        (Some(ratio), None) => SimplifyMesh::new((ratio as f32).max(f32::from_bits(1))),
        (None, Some(triangles)) => {
            SimplifyMesh::default().with_target_triangles(Some(triangles as usize))
        }
        _ => unreachable!("cleanup steps were validated"),
    };
    pass.with_max_error(max_error.map(|error| error as f32))
}

fn normal_mode(angle: Option<f64>) -> GenerateNormals {
    let angle = angle.unwrap_or(45.0);
    GenerateNormals::new(if angle == 0.0 {
        NormalMode::Flat
    } else {
        NormalMode::Smooth {
            max_angle_radians: angle.to_radians() as f32,
        }
    })
}

fn postprocess_error(
    error: PostProcessError,
    def_name: &str,
    index: usize,
    step: &str,
) -> ModelError {
    let kind = match error.kind() {
        PostProcessErrorKind::Cancelled => ModelErrorKind::Cancelled,
        PostProcessErrorKind::Allocation(_) | PostProcessErrorKind::LimitExceeded(_) => {
            ModelErrorKind::BudgetExceeded
        }
        PostProcessErrorKind::Invalid(message)
            if message.ends_with(" overflow")
                || matches!(
                    message.as_str(),
                    "polygon exceeds earcut's vertex limit" | "remapped vertex index exceeds u32"
                ) =>
        {
            ModelErrorKind::BudgetExceeded
        }
        _ => ModelErrorKind::ExternalAssetError,
    };
    ModelError::new(
        kind,
        format!("external cleanup step {index} ({step}): {error}"),
    )
    .at_node(def_name)
}

fn check_control(control: &ExternalCleanupControl<'_>) -> Result<(), ModelError> {
    control.check().map_err(|mut error| {
        if error.kind == ModelErrorKind::DeadlineExceeded {
            error.kind = ModelErrorKind::Cancelled;
        }
        error
    })
}

fn cleanup_severity(severity: Severity) -> ExternalCleanupSeverity {
    match severity {
        Severity::Info => ExternalCleanupSeverity::Info,
        Severity::Warning => ExternalCleanupSeverity::Warning,
        _ => ExternalCleanupSeverity::Error,
    }
}

fn unsupported_step(def_name: &str) -> ModelError {
    ModelError::new(
        ModelErrorKind::InvalidRecipe,
        "unsupported external cleanup step",
    )
    .at_node(def_name)
}
