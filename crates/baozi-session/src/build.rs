use std::collections::BTreeSet;
use std::path::Path;

use baozi_core::SharedBytes;
use baozi_model::recipe::compute_build_key;

use crate::artifact::{StagedArtifacts, check_filename};
use crate::audit::{Evaluation, PreparedScene, SceneBuild};
use crate::diagnostics::AuditSnapshot;
use crate::error::invalid;
use crate::history::{find_revision, read_commit_revision, read_revision_with_inputs};
use crate::materialize::{DeliveryScope, ObservedTargets, protection::InputProtection};
use crate::query::lookup_artifacts;
use crate::revision::{BziBudget, bzi_control};
use crate::store::ObjectKind;
use crate::{
    ArtifactRole, BuildAction, BuildOutputs, BuildRequest, CheckoutRecipeSpec, DeliverySpec,
    ExportSpec, GateFailure, MaterializationReport, MaterializeSpec, MaterializedFileOutcome,
    MaterializedFileStatus, PoseRequest, RecipeRevision, RenderMode, SessionError,
    SessionErrorKind, SessionReceipt, VerifySpec, materialize,
};

mod visual;

pub(crate) struct EvaluatedBuild {
    pub(crate) audit: AuditSnapshot,
    pub(crate) gate_failures: Vec<GateFailure>,
    pub(crate) artifacts: StagedArtifacts,
    pub(crate) build_key: String,
    pub(crate) input_protection: InputProtection,
    pub(crate) data: serde_json::Value,
}

pub(crate) struct RunOptions<'a> {
    pub(crate) outputs: &'a BuildOutputs,
    pub(crate) verify: &'a VerifySpec,
    pub(crate) lint: bool,
    pub(crate) summarize_spatial: bool,
    pub(crate) bzi_budget: Option<&'a mut BziBudget>,
}

impl Evaluation<'_, '_> {
    pub(crate) fn evaluate(
        &self,
        scene: SceneBuild,
        revision: &RecipeRevision,
        revision_id: &str,
        options: RunOptions<'_>,
    ) -> Result<EvaluatedBuild, SessionError> {
        let RunOptions {
            outputs,
            verify,
            lint,
            summarize_spatial,
            bzi_budget,
        } = options;
        verify.validate()?;
        let count = outputs
            .renders
            .len()
            .saturating_add(outputs.exports.len())
            .saturating_add(usize::from(outputs.visual_diff.is_some()))
            .saturating_add(usize::from(outputs.checkout_recipe.is_some()));
        if count > self.budget.max_artifacts {
            return Err(SessionError::new(
                SessionErrorKind::BudgetExceeded,
                "too many requested outputs",
            ));
        }
        let delivery = effective_delivery(outputs, verify);
        let audit_export = if lint {
            verify.for_export.as_deref().map(audit_export).transpose()?
        } else {
            None
        };
        let exports = outputs.exports.iter().chain(&audit_export);
        let unconditioned = exports
            .clone()
            .any(|spec| delivery.for_export(spec) != delivery)
            .then(|| (scene.scene.clone(), scene.mating.clone()));
        let mut prepared = PreparedScene::new(scene, delivery);
        let mut data = serde_json::Map::new();
        let cleanup_reports = &prepared.build.cleanup_reports;
        if !cleanup_reports.is_empty() {
            data.insert(
                "cleanup".into(),
                serde_json::to_value(cleanup_reports).map_err(invalid)?,
            );
        }
        let mut export_data = Vec::with_capacity(outputs.exports.len());
        let mut staged = StagedArtifacts::default();
        staged.add_source_revision(revision_id);
        let result = (|| -> Result<(), SessionError> {
            self.prepare_scene(&mut prepared, &verify.pose, verify.strict)?;
            if verify.contact_config.enabled
                || outputs
                    .renders
                    .iter()
                    .any(|render| render.mode == RenderMode::Contact)
            {
                self.audit_contacts(&mut prepared, &verify.contact_config)?;
            } else if outputs
                .renders
                .iter()
                .any(|render| render.vlm_hud == Some(true))
            {
                prepared.contacts = Some(self.analyze_contacts(&prepared, &verify.contact_config)?);
            }
            let sweep = self.kinematic_sweep(&mut prepared, verify, summarize_spatial)?;
            let sweep_passed = sweep.as_ref().map(|report| report.passed);
            if let Some(report) = sweep {
                data.insert(
                    "kinematic_sweep".into(),
                    serde_json::to_value(report).map_err(invalid)?,
                );
            }
            if summarize_spatial {
                data.insert(
                    "spatial_summary".into(),
                    self.spatial_summary(&prepared, sweep_passed)?,
                );
            }
            if lint {
                data.insert("lint".into(), self.audit(&mut prepared, verify)?);
            }
            if let Some(spec) = &audit_export {
                self.export_output(&mut prepared, unconditioned.as_ref(), spec, verify.strict)?;
            }
            for render in &outputs.renders {
                self.control.check()?;
                check_filename(&render.filename)?;
                let png = self.preview(&mut prepared, render, verify.strict)?;
                staged.push(
                    self.budget,
                    ArtifactRole::Preview,
                    render.filename.clone(),
                    png,
                )?;
            }
            for spec in &outputs.exports {
                self.control.check()?;
                let (exported, loss_occurred) =
                    self.export_output(&mut prepared, unconditioned.as_ref(), spec, verify.strict)?;
                let (name, primary, sidecars) = exported.into_parts();
                export_data.push(serde_json::json!({
                    "filename": name, "loss_occurred": loss_occurred,
                }));
                // Publish dependencies before the primary file.
                for (name, bytes) in sidecars {
                    staged.push(self.budget, ArtifactRole::Sidecar, name, bytes)?;
                }
                staged.push(self.budget, ArtifactRole::Export, name, primary)?;
            }
            if let Some(diff) = &outputs.visual_diff {
                let output = self.visual_diff(&mut prepared, diff, verify)?;
                staged.add_source_revision(&output.revision_id);
                prepared
                    .build
                    .input_protection
                    .merge(output.input_protection);
                staged.push(
                    self.budget,
                    ArtifactRole::VisualDiff,
                    diff.render.filename.clone(),
                    output.png,
                )?;
                data.insert("visual_diff".into(), output.report);
            }
            if let Some(checkout) = &outputs.checkout_recipe {
                self.stage_checkout(&mut staged, revision, checkout, bzi_budget)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            if !verification_error(&error) {
                return Err(error);
            }
            prepared.build.findings.incomplete();
            prepared.build.findings.gate(error.code(), error.message);
        }
        if !outputs.exports.is_empty() {
            data.insert("exports".into(), serde_json::Value::Array(export_data));
        }
        let (key, legacy_key) = self.profile_key(
            verify,
            &prepared.delivery,
            outputs,
            &prepared.pose_key,
            &revision.asset_lock,
            lint,
        )?;
        let SceneBuild {
            build_key,
            findings,
            input_protection,
            ..
        } = prepared.build;
        let build_key = if outputs.exports.iter().any(|spec| spec.clip.is_some()) {
            let exports = serde_json::to_string(&outputs.exports).map_err(invalid)?;
            compute_build_key(&build_key, &Default::default(), &exports)
        } else {
            build_key
        };
        let (audit, gate_failures) = findings.finish(
            key,
            legacy_key,
            Some(revision_id.to_owned()),
            verify.fail_on,
        );
        Ok(EvaluatedBuild {
            audit,
            gate_failures,
            artifacts: staged,
            build_key,
            input_protection,
            data: serde_json::Value::Object(data),
        })
    }

    fn stage_checkout(
        &self,
        staged: &mut StagedArtifacts,
        revision: &RecipeRevision,
        checkout: &CheckoutRecipeSpec,
        bzi_budget: Option<&mut BziBudget>,
    ) -> Result<(), SessionError> {
        self.control.check()?;
        check_filename(&checkout.filename)?;
        let needed = 1 + usize::from(checkout.asset_lock_filename.is_some());
        if needed > self.budget.max_artifacts.saturating_sub(staged.len()) {
            return Err(SessionError::new(
                SessionErrorKind::BudgetExceeded,
                "too many requested outputs",
            ));
        }
        let mut standalone_budget;
        let bzi_budget = match bzi_budget {
            Some(budget) => budget,
            None => {
                standalone_budget = BziBudget::for_session(&self.budget);
                &mut standalone_budget
            }
        };
        staged.push(
            self.budget,
            ArtifactRole::Recipe,
            checkout.filename.clone(),
            revision.checkout_with_budgets(
                checkout.template,
                checkout.format,
                &self.budget.model,
                &self.budget.templates,
                staged.remaining_bytes(self.budget),
                (bzi_budget, bzi_control(self.control)),
            )?,
        )?;
        if let Some(filename) = &checkout.asset_lock_filename {
            staged.push(
                self.budget,
                ArtifactRole::AssetLock,
                filename.clone(),
                serde_json::to_vec_pretty(&revision.asset_lock).map_err(invalid)?,
            )?;
        }
        Ok(())
    }

    fn export_output(
        &self,
        prepared: &mut PreparedScene,
        unconditioned: Option<&(baozi_core::Scene, Vec<baozi_eval::ContactMatingExemption>)>,
        spec: &ExportSpec,
        strict: bool,
    ) -> Result<(baozi_export::ExportedAssets, bool), SessionError> {
        let findings = &mut prepared.build.findings;
        let delivery = prepared.delivery.for_export(spec);
        if let Some((scene, mating)) = unconditioned.filter(|_| delivery != prepared.delivery) {
            let mut scene = scene.clone();
            self.condition(
                &mut scene,
                &mut mating.clone(),
                findings,
                &delivery,
                strict,
                prepared.build.validate_f32_export_precision,
            )?;
            self.export(&scene, findings, &delivery, spec, strict)
        } else {
            self.export(&prepared.build.scene, findings, &delivery, spec, strict)
        }
    }

    pub(crate) fn build(
        &self,
        mut request: BuildRequest,
        session_dir: Option<&Path>,
    ) -> Result<SessionReceipt, SessionError> {
        request.validate_shape()?;
        let mut receipt = SessionReceipt::new(self.head.public.clone());
        let selected = find_revision(self.store, self.head, &request.revision)?;
        let revision = read_commit_revision(self.store, selected.record.as_ref())?;
        if request.action == BuildAction::Materialize {
            let spec = request.materialize.expect("materialize shape validated");
            if request.artifact_ids.len() > self.budget.max_artifacts {
                return Err(delivery_budget());
            }
            receipt.artifacts = if request.artifact_ids.is_empty() {
                selected
                    .record
                    .as_ref()
                    .map(|commit| commit.artifacts.clone())
                    .unwrap_or_default()
            } else {
                lookup_artifacts(self.store, self.head, &request.artifact_ids, self.control)?
            };
            if receipt.artifacts.is_empty() {
                return Err(SessionError::new(
                    SessionErrorKind::NotFound,
                    "no retained artifacts match this request",
                ));
            }
            if receipt.artifacts.len() > self.budget.max_artifacts
                || receipt
                    .artifacts
                    .iter()
                    .try_fold(
                        self.budget.max_artifact_bytes as u64,
                        |remaining, artifact| remaining.checked_sub(artifact.byte_len),
                    )
                    .is_none()
            {
                return Err(delivery_budget());
            }
            let mut inputs = revision.map_or_else(InputProtection::default, |(_, inputs)| inputs);
            let mut protection_ids = BTreeSet::new();
            let mut sources = BTreeSet::new();
            for artifact in &receipt.artifacts {
                self.control.check()?;
                artifact.validate_handle(&self.head.public.store_instance_id)?;
                if let Some(id) = &artifact.input_protection {
                    if protection_ids.insert(id) {
                        inputs.merge(self.store.read_json(ObjectKind::InputProtection, id)?);
                    }
                } else {
                    // Old handles may also have depended on host-provided paths that were
                    // never recorded. Existing files may only be matched byte for byte.
                    inputs.legacy_unknown = true;
                    sources.extend(&artifact.source_revisions);
                }
            }
            for revision_id in sources {
                if Some(revision_id.as_str()) != selected.revision_id()
                    && let Some((_, source)) =
                        read_revision_with_inputs(self.store, Some(revision_id))?
                {
                    inputs.merge(source);
                }
            }
            let sequence = selected
                .record
                .as_ref()
                .map_or(0, |commit| commit.commit_seq);
            receipt.materialization = materialize::deliver_retained(
                &DeliveryScope {
                    session_dir,
                    inputs: &inputs,
                    control: self.control,
                },
                &spec,
                &receipt.artifacts,
                self.store,
                sequence,
                self.dry_run,
            )?;
            return Ok(receipt);
        }
        let (Some(revision_id), Some((revision, mut inputs))) = (selected.revision_id(), revision)
        else {
            return Err(SessionError::new(
                SessionErrorKind::NotFound,
                "selected history state has no recipe",
            ));
        };
        let spec = request.materialize.take();
        let lint = request.lint.is_some();
        let verify = request.lint.take().unwrap_or_else(|| VerifySpec {
            pose: request.pose.clone(),
            ..VerifySpec::default()
        });
        let outputs = request.into_outputs();
        let checkout_only = outputs.checkout_recipe.as_ref().filter(|_| {
            !lint
                && matches!(verify.pose, PoseRequest::Rest {})
                && outputs.delivery == DeliverySpec::default()
                && outputs.exports.is_empty()
                && outputs.renders.is_empty()
                && outputs.visual_diff.is_none()
        });
        let artifacts = if let Some(checkout) = checkout_only {
            let mut staged = StagedArtifacts::default();
            staged.add_source_revision(revision_id);
            if let Err(error) = self.stage_checkout(&mut staged, &revision, checkout, None) {
                return self.rejected(&mut receipt, error);
            }
            staged
        } else {
            let build = self
                .compile_locked(&revision, verify.strict)
                .and_then(|scene| {
                    self.evaluate(
                        scene,
                        &revision,
                        revision_id,
                        RunOptions {
                            outputs: &outputs,
                            verify: &verify,
                            lint,
                            summarize_spatial: true,
                            bzi_budget: None,
                        },
                    )
                });
            let result = match build {
                Ok(result) => result,
                Err(error) => return self.rejected(&mut receipt, error),
            };
            result.audit.list_in(&mut receipt, None, None);
            receipt.gate_failures = result.gate_failures;
            receipt.data = result.data;
            receipt.build_key = Some(result.build_key);
            if receipt.rejected() || !outputs.has_artifacts() {
                return Ok(receipt);
            }
            inputs.merge(result.input_protection);
            result.artifacts
        };
        inputs.add_paths(&self.control.input_paths, self.control)?;
        let scope = DeliveryScope {
            session_dir,
            inputs: &inputs,
            control: self.control,
        };
        if checkout_only.is_some()
            && !self.dry_run
            && let Some(spec) = &spec
        {
            receipt.materialization = Some(materialize::deliver_checkout(
                &scope,
                spec,
                &artifacts.materialize_files(),
                receipt.head.commit_seq,
            )?);
            return Ok(receipt);
        }
        let delivery = spec
            .as_ref()
            .map(|spec| preflight(&scope, spec, &artifacts))
            .transpose()?;
        if self.budget.max_ephemeral_pins < artifacts.len() {
            return Err(SessionError::new(
                SessionErrorKind::BudgetExceeded,
                "standalone build exceeds its artifact pin allowance",
            ));
        }
        receipt.artifacts = artifacts.stage(
            self.store,
            &self.head.public.store_instance_id,
            &inputs,
            self.dry_run,
        )?;
        if self.dry_run {
            self.control.check()?;
            return Ok(receipt);
        }
        {
            self.pin_outputs(&mut receipt)?;
        }
        if let (Some(spec), Some((files, observed))) = (&spec, delivery) {
            receipt.materialization = Some(deliver(
                &scope,
                spec,
                &files,
                &observed,
                receipt.head.commit_seq,
                || Ok(()),
            ));
        }
        Ok(receipt)
    }

    pub(crate) fn pin_outputs(&self, receipt: &mut SessionReceipt) -> Result<(), SessionError> {
        let _commit = self.store.commit(true, self.control)?;
        receipt.durability_warning = self.store.pin(
            &self.head.public.store_instance_id,
            &receipt.artifacts,
            self.budget.max_ephemeral_pins,
        )?;
        Ok(())
    }

    pub(crate) fn rejected(
        &self,
        receipt: &mut SessionReceipt,
        error: SessionError,
    ) -> Result<SessionReceipt, SessionError> {
        if verification_error(&error) {
            if let Some(diagnostic) = error.bzi_diagnostic {
                diagnostic.reject(receipt);
            } else {
                receipt
                    .gate_failures
                    .push(GateFailure::new(error.code(), &error.message));
            }
            receipt.delta_mode = crate::DeltaMode::Partial;
            Ok(receipt.clone())
        } else {
            Err(error)
        }
    }
}

fn verification_error(error: &SessionError) -> bool {
    matches!(
        error.kind,
        SessionErrorKind::InvalidRecipe
            | SessionErrorKind::CompileFailed
            | SessionErrorKind::ValidationFailed
            | SessionErrorKind::BudgetExceeded
            | SessionErrorKind::ExportFailed
    )
}

fn delivery_budget() -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        "retained artifacts exceed the delivery budget",
    )
}

fn audit_export(format: &str) -> Result<ExportSpec, SessionError> {
    if format.is_empty()
        || !format
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(invalid("for_export needs a format ID or extension"));
    }
    Ok(ExportSpec::new(format!("audit.{format}")))
}

fn effective_delivery(outputs: &BuildOutputs, verify: &VerifySpec) -> DeliverySpec {
    let mut delivery = outputs.delivery.clone();
    if delivery.output_format.is_none() {
        delivery.output_format = verify.for_export.clone().or_else(|| {
            outputs
                .exports
                .first()?
                .format_hint()
                .map(str::to_ascii_lowercase)
        });
    }
    delivery
}

pub(crate) type MaterializeFiles = Vec<(String, SharedBytes)>;

pub(crate) fn preflight(
    scope: &DeliveryScope<'_>,
    spec: &MaterializeSpec,
    staged: &StagedArtifacts,
) -> Result<(MaterializeFiles, ObservedTargets), SessionError> {
    let files = staged.materialize_files();
    if files.is_empty() {
        return Err(invalid("materialization requires at least one output"));
    }
    let observed = materialize::observe_generated(scope, spec, &files)?;
    Ok((files, observed))
}

pub(crate) fn deliver(
    scope: &DeliveryScope<'_>,
    spec: &MaterializeSpec,
    files: &MaterializeFiles,
    observed: &ObservedTargets,
    sequence: u64,
    confirm_head: impl FnOnce() -> Result<(), SessionError>,
) -> MaterializationReport {
    materialize::deliver_generated(scope, spec, files, observed, sequence, confirm_head)
        .unwrap_or_else(|error| {
            let mut report = MaterializationReport::failed(sequence, &error);
            report.files.extend(files.iter().map(|(filename, _)| {
                MaterializedFileStatus {
                    filename: spec
                        .target_filenames
                        .get(filename)
                        .unwrap_or(filename)
                        .clone(),
                    status: MaterializedFileOutcome::Skipped,
                }
            }));
            report
        })
}
