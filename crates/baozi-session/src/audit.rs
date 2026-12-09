use baozi_core::{Primitive, Scene};
use baozi_eval::audit::{
    AuditConfig, AuditSeverity, AuditSubject, ContactAnalysis, ContactMatingExemption,
};
use baozi_eval::{BakeOptions, EvalError, SceneEvaluator, ScenePose, evaluate_pose_request};
use baozi_model::csg::CsgControl;
use baozi_model::external::{
    ExternalAssetRequest, ExternalAssetResolver, ResolvedExternalAsset, ResolvedImageAsset,
};
use baozi_model::{
    DiagnosticSeverity, ExternalCleanupControl, ExternalCleanupReport, ExternalCleanupStep,
    ModelError, ModelErrorKind, ModelLedger, Recipe, compile_recipe,
};
use baozi_postprocess::{PassContext, PostProcessErrorKind, UnifyAndJoinVertices};

use crate::assets::{AssetContext, LockedAssetResolver, PreparedAssets};
use crate::diagnostics::{DiagnosticSubject, FindingSeverity, Findings};
use crate::error::{eval_error, invalid};
use crate::history::HeadManifest;
use crate::materialize::protection::InputProtection;
use crate::session::RecipeErrorFormatter;
use crate::store::{Maintenance, sha256_hex};
use crate::{
    AssetIngest, BuildOutputs, ContactConfig, DeliverySpec, DeliveryTarget, ExportSpec,
    ImportPolicyRecord, PoseRequest, RecipeRevision, SessionBudget, SessionControl, SessionError,
    SessionErrorKind, SessionHost, VerifySpec, assets, mating,
};

mod contacts;
mod spatial;
mod sweep;

pub(crate) struct Evaluation<'a, 'store> {
    pub(crate) store: &'a Maintenance<'store>,
    pub(crate) head: &'a HeadManifest,
    pub(crate) host: &'a dyn SessionHost,
    pub(crate) budget: &'a SessionBudget,
    pub(crate) control: &'a SessionControl,
    pub(crate) dry_run: bool,
}

pub(crate) struct SceneBuild {
    pub(crate) scene: Scene,
    pub(crate) build_key: String,
    pub(crate) mating: Vec<ContactMatingExemption>,
    pub(crate) findings: Findings,
    pub(crate) cleanup_reports: Vec<ExternalCleanupReport>,
    pub(crate) input_protection: InputProtection,
    pub(crate) validate_f32_export_precision: bool,
    import_policy: ImportPolicyRecord,
}

pub(crate) struct PreparedScene {
    pub(crate) build: SceneBuild,
    pub(crate) pose: Option<ScenePose>,
    pub(crate) pose_key: AuditSceneProfile,
    pub(crate) contacts: Option<ContactAnalysis>,
    pub(crate) delivery: DeliverySpec,
}

pub(crate) struct AuditSceneProfile {
    pose: serde_json::Value,
    import_policy: ImportPolicyRecord,
}

impl PreparedScene {
    pub(crate) fn new(mut build: SceneBuild, delivery: DeliverySpec) -> Self {
        let import_policy = std::mem::take(&mut build.import_policy);
        Self {
            build,
            pose: None,
            pose_key: AuditSceneProfile {
                pose: serde_json::Value::Null,
                import_policy,
            },
            contacts: None,
            delivery,
        }
    }
}

struct HostedAssetResolver<'a> {
    resolver: &'a mut LockedAssetResolver,
    host: &'a dyn SessionHost,
}

impl ExternalAssetResolver for HostedAssetResolver<'_> {
    fn resolve(
        &mut self,
        request: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError> {
        self.resolver.resolve(request, ledger)
    }

    fn resolve_image(
        &mut self,
        request: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedImageAsset, ModelError> {
        self.resolver.resolve_image(request, ledger)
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
        self.host
            .condition_external(scene, steps, def_name, logical_ref, ledger, control)
    }
}

impl Evaluation<'_, '_> {
    pub(crate) fn assets(
        &self,
        recipe: &Recipe,
        policy: &ImportPolicyRecord,
        prior: Option<&RecipeRevision>,
        ingest: Option<&AssetIngest>,
        refresh: bool,
    ) -> Result<PreparedAssets, SessionError> {
        assets::prepare(
            recipe,
            prior.map(|revision| (&revision.asset_lock, revision.model_kernel_version.as_str())),
            ingest,
            refresh,
            &AssetContext {
                host: self.host,
                store: self.store,
                policy,
                budget: self.budget,
                control: self.control,
                persist: !self.dry_run,
            },
        )
    }

    pub(crate) fn compile_locked(
        &self,
        revision: &RecipeRevision,
        strict: bool,
    ) -> Result<SceneBuild, SessionError> {
        let recipe = revision.recipe(&self.budget.model)?;
        let assets = self.assets(
            &recipe,
            &revision.import_policy,
            Some(revision),
            None,
            false,
        )?;
        self.compile(&recipe, revision, assets, strict, None)
    }

    pub(crate) fn compile(
        &self,
        recipe: &Recipe,
        revision: &RecipeRevision,
        mut assets: PreparedAssets,
        strict: bool,
        format_recipe_error: Option<&RecipeErrorFormatter<'_>>,
    ) -> Result<SceneBuild, SessionError> {
        let result = compile_recipe(
            recipe,
            &assets.resolver.compile_budget(&self.budget.model),
            &revision.compile_profile.into(),
            &mut HostedAssetResolver {
                resolver: &mut assets.resolver,
                host: self.host,
            },
            CsgControl::new(Some(&self.control.cancellation), None),
        )
        .map_err(|error| {
            let kind = match error.kind {
                ModelErrorKind::Cancelled => SessionErrorKind::Cancelled,
                ModelErrorKind::CsgBackendUnavailable => SessionErrorKind::UnsupportedFeature,
                ModelErrorKind::BudgetExceeded => SessionErrorKind::BudgetExceeded,
                _ => SessionErrorKind::CompileFailed,
            };
            let message = match format_recipe_error {
                Some(format) => format(&error),
                None => error.to_string(),
            };
            SessionError::new(kind, message)
        })?;
        let mut findings = Findings::default();
        for diagnostic in assets.diagnostics {
            findings.producer_scoped(diagnostic.diagnostic, Some(diagnostic.logical_ref));
        }
        findings.truncation(assets.diagnostics_truncated, strict, "import");
        // In lenient mode a dropped observation can still reach the caller's severity threshold.
        if let Some(severity) = assets.max_dropped_diagnostic_severity {
            findings.push(
                "session.import_diagnostic_omitted",
                severity.into(),
                DiagnosticSubject::Scene,
                "An import diagnostic at this severity was omitted by the producer",
            );
        }
        for diagnostic in result.diagnostics {
            findings.push(
                diagnostic.code,
                match diagnostic.severity {
                    DiagnosticSeverity::Info => FindingSeverity::Info,
                    _ => FindingSeverity::Warning,
                },
                diagnostic
                    .node
                    .map_or(DiagnosticSubject::Scene, |node| DiagnosticSubject::Node {
                        node,
                    }),
                diagnostic.message,
            );
        }
        for report in &result.cleanup_reports {
            findings.cleanup(report, strict);
        }
        Ok(SceneBuild {
            scene: result.scene,
            build_key: result.build_key,
            mating: result
                .mating_relations
                .into_iter()
                .map(mating::exemption)
                .collect(),
            findings,
            cleanup_reports: result.cleanup_reports,
            input_protection: assets.input_protection,
            validate_f32_export_precision: revision.compile_profile.validate_f32_export_precision,
            import_policy: revision.effective_import_policy(),
        })
    }

    pub(crate) fn prepare_scene(
        &self,
        prepared: &mut PreparedScene,
        pose_request: &PoseRequest,
        strict: bool,
    ) -> Result<(), SessionError> {
        let build = &mut prepared.build;
        self.condition(
            &mut build.scene,
            &mut build.mating,
            &mut build.findings,
            &prepared.delivery,
            strict,
            build.validate_f32_export_precision,
        )?;
        (prepared.pose, prepared.pose_key.pose) = if matches!(pose_request, PoseRequest::Rest {}) {
            (None, serde_json::json!("rest"))
        } else {
            let (pose, key) = self.sample(&build.scene, pose_request)?;
            (Some(pose), key)
        };
        Ok(())
    }

    pub(crate) fn condition(
        &self,
        scene: &mut Scene,
        mating: &mut Vec<ContactMatingExemption>,
        findings: &mut Findings,
        delivery: &DeliverySpec,
        strict: bool,
        validate_f32_export_precision: bool,
    ) -> Result<(), SessionError> {
        let diagnostics = self
            .host
            .condition_scene(scene, delivery, mating, self.control)?;
        findings.host(diagnostics, strict, "post-process");
        scene
            .validate_with_cancellation(&self.control.cancellation)
            .map_err(|error| {
                self.control
                    .check()
                    .err()
                    .unwrap_or_else(|| SessionError::new(SessionErrorKind::ValidationFailed, error))
            })?;
        if validate_f32_export_precision {
            baozi_model::lower::validate_f32_quantization_safety(scene).map_err(|error| {
                let kind = if error.kind == ModelErrorKind::BudgetExceeded {
                    SessionErrorKind::BudgetExceeded
                } else {
                    SessionErrorKind::ValidationFailed
                };
                SessionError::new(kind, error)
            })?;
        }
        self.control.check()
    }

    pub(crate) fn sample(
        &self,
        scene: &Scene,
        request: &PoseRequest,
    ) -> Result<(ScenePose, serde_json::Value), SessionError> {
        let evaluator = SceneEvaluator::new();
        let mut pose = ScenePose::default();
        let resolved = evaluate_pose_request(
            &evaluator,
            scene,
            &request.into(),
            &mut pose,
            Some(&self.control.cancellation),
        )
        .map_err(eval_error)?;
        let key = match (resolved, request) {
            (Some(id), PoseRequest::AtTime { time_seconds, .. }) => serde_json::json!({
                "index": id.index(),
                "name": scene.animations[id.index()].name,
                "time_bits": time_seconds.to_bits(),
            }),
            (None, PoseRequest::AtTime { .. }) => serde_json::json!("sampled_rest"),
            _ => serde_json::json!("rest"),
        };
        Ok((pose, key))
    }

    pub(crate) fn export(
        &self,
        scene: &Scene,
        findings: &mut Findings,
        delivery: &DeliverySpec,
        spec: &ExportSpec,
        strict: bool,
    ) -> Result<(baozi_export::ExportedAssets, bool), SessionError> {
        crate::artifact::check_filename(&spec.filename)?;
        spec.validate_clip(delivery)?;
        if spec.clip.is_some() && !self.host.supports_usd_clip_selection() {
            return Err(SessionError::new(
                SessionErrorKind::UnsupportedFeature,
                "OpenUSD clip selection is unavailable in this session host",
            ));
        }
        let baked = if let Some(request) = &spec.bake_at {
            let (pose, _) = self.sample(scene, request)?;
            let context = PassContext::new().with_cancellation(self.control.cancellation.clone());
            let unify = |primitive: &Primitive, vertices, indices| {
                UnifyAndJoinVertices::unify_primitive(primitive, vertices, indices, &context)
                    .map_err(|error| match error.kind() {
                        PostProcessErrorKind::Cancelled => EvalError::Cancelled,
                        PostProcessErrorKind::Allocation(_) => EvalError::Allocation,
                        _ => EvalError::InvalidData("vertex unification during pose bake"),
                    })
            };
            let mut options = BakeOptions::default().with_vertex_unifier(&unify);
            options.cancellation = Some(self.control.cancellation.clone());
            options.max_vertices = self.budget.model.max_vertices;
            options.max_indices = self.budget.model.max_triangles.saturating_mul(3);
            options.max_meshes = self.budget.model.max_nodes;
            Some(
                SceneEvaluator::new()
                    .bake_pose_with(scene, &pose, &options)
                    .map_err(eval_error)?,
            )
        } else {
            None
        };
        let export = self.host.export_scene(
            baked.as_ref().unwrap_or(scene),
            spec,
            delivery,
            strict,
            self.control,
        )?;
        if export.loss_occurred {
            let message = || format!("Export of {:?} lost scene data", spec.filename);
            if export.diagnostics.diagnostics.is_empty() {
                findings.push(
                    "session.export_loss",
                    FindingSeverity::Warning,
                    DiagnosticSubject::Scene,
                    message(),
                );
            }
            if strict {
                findings.gate("session.export_loss", message());
            }
        }
        findings.host(export.diagnostics, strict, "export");
        Ok((export.assets, export.loss_occurred))
    }

    pub(crate) fn audit(
        &self,
        prepared: &mut PreparedScene,
        verify: &VerifySpec,
    ) -> Result<serde_json::Value, SessionError> {
        let mut config = AuditConfig::for_target(audit_target(prepared.delivery.target));
        config.max_texture_dimension = verify
            .max_texture_size
            .or(prepared.delivery.max_texture_size);
        config.contacts = self.contact_config(prepared, &verify.contact_config);
        let scene = &prepared.build.scene;
        let images = self.host.image_metadata(scene);
        let cancel = Some(&self.control.cancellation);
        let pose = prepared.pose.as_ref();
        let report = if let Some(contacts) = &prepared.contacts {
            baozi_eval::audit::audit_scene_with_contact_report(
                scene,
                pose,
                &config,
                Some(&images),
                &contacts.report,
                cancel,
            )
        } else if let Some(pose) = pose {
            baozi_eval::audit::audit_scene_at_pose(scene, pose, &config, Some(&images), cancel)
        } else {
            baozi_eval::audit::audit_scene(scene, &config, Some(&images), cancel)
        }
        .map_err(eval_error)?;
        for entry in report.findings {
            if matches!(
                entry.code,
                "contact.intersecting" | "contact.unknown" | "contact.near_gap"
            ) {
                continue;
            }
            let severity = match entry.severity {
                AuditSeverity::Info => FindingSeverity::Info,
                AuditSeverity::Warning => FindingSeverity::Warning,
                _ => FindingSeverity::Error,
            };
            let subject = match entry.subject {
                Some(AuditSubject::Primitive { mesh, primitive }) => {
                    DiagnosticSubject::Primitive { mesh, primitive }
                }
                Some(AuditSubject::Image(image_index)) => DiagnosticSubject::Image { image_index },
                Some(AuditSubject::Material(material_index)) => {
                    DiagnosticSubject::Material { material_index }
                }
                _ => DiagnosticSubject::Scene,
            };
            let finding =
                prepared
                    .build
                    .findings
                    .push(entry.code, severity, subject, entry.message);
            finding.metric = entry.metric.filter(|value| value.is_finite());
            finding.hint = entry.hint;
        }
        let metrics = report.metrics;
        let contacts = report.contacts.map(|report| {
            serde_json::json!({
                "body_count": report.body_count,
                "status_counts": {
                    "intersecting": report.status_counts.intersecting,
                    "unknown": report.status_counts.unknown,
                    "near_gap": report.status_counts.near_gap,
                    "contact": report.status_counts.contact,
                    "disjoint": report.status_counts.disjoint,
                },
                "unexamined_pairs": report.unexamined_pairs,
                "budget_incomplete": report.budget_incomplete,
                "mating_budget_exceeded": report.diagnostics.mating_budget_exceeded,
            })
        });
        Ok(serde_json::json!({
            "mesh_count": metrics.mesh_count,
            "instance_count": metrics.instance_count,
            "material_count": metrics.material_count,
            "image_count": metrics.image_count,
            "stored_vertices": metrics.stored_vertices,
            "stored_triangles": metrics.stored_triangles,
            "evaluated_vertices": metrics.evaluated_vertices,
            "evaluated_triangles": metrics.evaluated_triangles,
            "is_watertight": metrics.is_watertight,
            "bounds_min_meters": metrics.bounds_min_meters,
            "bounds_max_meters": metrics.bounds_max_meters,
            "contacts": contacts,
        }))
    }

    pub(crate) fn profile_key(
        &self,
        verify: &VerifySpec,
        delivery: &DeliverySpec,
        outputs: &BuildOutputs,
        pose_key: &AuditSceneProfile,
        asset_lock: &crate::AssetLockManifest,
        lint: bool,
    ) -> Result<(String, Option<String>), SessionError> {
        let mut profile = serde_json::json!({
            "version": "baozi-session-audit-profile-v3",
            "fail_on": verify.fail_on,
            "strict": verify.strict,
            "max_texture_size": verify.max_texture_size,
            "for_export": verify.for_export,
            "contact_config": verify.contact_config,
            "delivery": delivery,
            "pose_key": pose_key.pose,
            "import_policy": pose_key.import_policy,
            "lint": lint,
            "host_capabilities": self.host.capabilities_tag(),
            "model_kernel": baozi_model::CRATE_VERSION,
            "csg_enabled": baozi_model::has_csg_backend(),
            "contact_memory_cap": self.budget.model.max_memory_bytes,
            "contact_body_cap": self.budget.model.max_instances,
            "contact_work_cap": baozi_model::ModelLedger::new(&self.budget.model).max_work_steps(),
            "exports": outputs.exports,
            "renders": outputs.renders,
            "visual_diff": outputs.visual_diff,
            "preview_texture_bytes": self.budget.max_preview_texture_bytes,
        });
        if let Some(role) = verify.contact_config.legacy_role_name() {
            profile["contact_config"]["role_filter"] = serde_json::json!(role);
        }
        if let Some(sweep) = &verify.kinematic_sweep {
            profile["kinematic_sweep"] = serde_json::json!(sweep);
        }
        let hash = |profile: &serde_json::Value| {
            serde_json::to_vec(profile)
                .map(|bytes| sha256_hex(&bytes))
                .map_err(invalid)
        };
        let key = hash(&profile)?;
        // Older snapshots may already store a hash of the equivalent union-only policy.
        let legacy_key = pose_key
            .import_policy
            .equivalent_legacy_policy(asset_lock)
            .map(|legacy| {
                profile["import_policy"] = serde_json::json!(legacy);
                hash(&profile)
            })
            .transpose()?;
        Ok((key, legacy_key))
    }
}

fn audit_target(target: DeliveryTarget) -> baozi_eval::audit::AuditTarget {
    use baozi_eval::audit::AuditTarget;
    match target {
        DeliveryTarget::None => AuditTarget::None,
        DeliveryTarget::Unity => AuditTarget::Unity,
        DeliveryTarget::Unreal => AuditTarget::Unreal,
        DeliveryTarget::Godot => AuditTarget::Godot,
        DeliveryTarget::Bevy => AuditTarget::Bevy,
        DeliveryTarget::Web => AuditTarget::Web,
    }
}
