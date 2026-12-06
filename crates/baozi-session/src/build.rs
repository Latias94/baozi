use std::{collections::BTreeSet, path::PathBuf};

use baozi_core::SharedBytes;

use crate::artifact::{StagedArtifacts, check_filename};
use crate::audit::{Evaluation, PreparedScene, SceneBuild};
use crate::diagnostics::AuditSnapshot;
use crate::error::invalid;
use crate::history::{find_revision, read_revision};
use crate::query::lookup_artifacts;
use crate::{
    ArtifactRole, BuildAction, BuildOutputs, BuildRequest, DeliverySpec, ExportSpec, GateFailure,
    MaterializationReport, MaterializeSpec, MaterializedFileOutcome, MaterializedFileStatus,
    RecipeRevision, RenderMode, SessionControl, SessionError, SessionErrorKind, SessionReceipt,
    VerifySpec, materialize,
};

mod visual;

pub(crate) struct EvaluatedBuild {
    pub(crate) audit: AuditSnapshot,
    pub(crate) gate_failures: Vec<GateFailure>,
    pub(crate) artifacts: StagedArtifacts,
    pub(crate) build_key: String,
    pub(crate) input_paths: Vec<PathBuf>,
    pub(crate) data: serde_json::Value,
}

pub(crate) struct RunOptions<'a> {
    pub(crate) outputs: &'a BuildOutputs,
    pub(crate) verify: &'a VerifySpec,
    pub(crate) lint: bool,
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
        let mut prepared = self.prepare_scene(scene, delivery, &verify.pose, verify.strict)?;
        let key = self.profile_key(
            verify,
            &prepared.delivery,
            outputs,
            &prepared.pose_key,
            lint,
        )?;
        let mut data = serde_json::Map::new();
        let mut staged = StagedArtifacts::default();
        staged.add_source_revision(revision_id);
        let result = (|| -> Result<(), SessionError> {
            let wants_contacts = outputs
                .renders
                .iter()
                .any(|render| render.mode == RenderMode::Contact);
            if verify.contact_config.enabled || wants_contacts {
                self.contacts(&mut prepared, &verify.contact_config)?;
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
                let exported =
                    self.export_output(&mut prepared, unconditioned.as_ref(), spec, verify.strict)?;
                let (name, primary, sidecars) = exported.into_parts();
                // Publish dependencies before the primary file.
                for (name, bytes) in sidecars {
                    staged.push(self.budget, ArtifactRole::Sidecar, name, bytes)?;
                }
                staged.push(self.budget, ArtifactRole::Export, name, primary)?;
            }
            if let Some(diff) = &outputs.visual_diff {
                let output = self.visual_diff(&mut prepared, diff, verify)?;
                staged.add_source_revision(&output.revision_id);
                prepared.build.input_paths.extend(output.input_paths);
                staged.push(
                    self.budget,
                    ArtifactRole::VisualDiff,
                    diff.render.filename.clone(),
                    output.png,
                )?;
                data.insert("visual_diff".into(), output.report);
            }
            if let Some(checkout) = &outputs.checkout_recipe {
                staged.push(
                    self.budget,
                    ArtifactRole::Recipe,
                    checkout.filename.clone(),
                    revision.checkout(checkout.template)?,
                )?;
                if let Some(filename) = &checkout.asset_lock_filename {
                    staged.push(
                        self.budget,
                        ArtifactRole::AssetLock,
                        filename.clone(),
                        serde_json::to_vec_pretty(&revision.asset_lock).map_err(invalid)?,
                    )?;
                }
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
        let SceneBuild {
            build_key,
            findings,
            input_paths,
            ..
        } = prepared.build;
        let (audit, gate_failures) =
            findings.finish(key, Some(revision_id.to_owned()), verify.fail_on);
        Ok(EvaluatedBuild {
            audit,
            gate_failures,
            artifacts: staged,
            build_key,
            input_paths,
            data: serde_json::Value::Object(data),
        })
    }

    fn export_output(
        &self,
        prepared: &mut PreparedScene,
        unconditioned: Option<&(baozi_core::Scene, Vec<baozi_eval::ContactMatingExemption>)>,
        spec: &ExportSpec,
        strict: bool,
    ) -> Result<baozi_export::ExportedAssets, SessionError> {
        let findings = &mut prepared.build.findings;
        let delivery = prepared.delivery.for_export(spec);
        if let Some((scene, mating)) = unconditioned.filter(|_| delivery != prepared.delivery) {
            let mut scene = scene.clone();
            self.condition(&mut scene, &mut mating.clone(), findings, &delivery, strict)?;
            self.export(&scene, findings, &delivery, spec, strict)
        } else {
            self.export(&prepared.build.scene, findings, &delivery, spec, strict)
        }
    }

    pub(crate) fn build(
        &self,
        request: BuildRequest,
        session_dir: Option<&std::path::Path>,
    ) -> Result<SessionReceipt, SessionError> {
        let mut receipt = SessionReceipt::new(self.head.public.clone());
        let selected = find_revision(self.store, self.head, &request.revision)?;
        let revision = read_revision(self.store, selected.revision_id())?;
        if request.action == BuildAction::Materialize {
            if request.lint.is_some() || request.has_build_outputs() {
                return Err(invalid(
                    "materialize uses retained artifacts and cannot build outputs",
                ));
            }
            let spec = request
                .materialize
                .ok_or_else(|| invalid("materialize requires an output directory"))?;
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
            let files = receipt
                .artifacts
                .iter()
                .map(|artifact| {
                    self.control.check()?;
                    artifact.validate_handle(&self.head.public.store_instance_id)?;
                    Ok((artifact.filename.clone(), artifact.read(self.store)?))
                })
                .collect::<Result<Vec<_>, SessionError>>()?;
            let mut inputs = protected_inputs(self.control, revision.as_ref(), Vec::new());
            let sources: BTreeSet<_> = receipt
                .artifacts
                .iter()
                .flat_map(|artifact| &artifact.source_revisions)
                .collect();
            for source in sources {
                self.control.check()?;
                if Some(source.as_str()) != selected.revision_id() {
                    let source = read_revision(self.store, Some(source))?;
                    inputs = protected_inputs(self.control, source.as_ref(), inputs);
                }
            }
            let sequence = selected
                .record
                .as_ref()
                .map_or(0, |commit| commit.commit_seq);
            receipt.materialization = Some(materialize::materialize(
                session_dir,
                &spec,
                &files,
                &inputs,
                sequence,
                self.control,
            )?);
            return Ok(receipt);
        }
        if !request.artifact_ids.is_empty() {
            return Err(invalid("artifact_ids require action materialize"));
        }
        let (Some(revision_id), Some(revision)) = (selected.revision_id(), revision) else {
            return Err(SessionError::new(
                SessionErrorKind::NotFound,
                "selected history state has no recipe",
            ));
        };
        let spec = request.materialize.clone();
        let lint = request.lint.is_some();
        let verify = request.lint.clone().unwrap_or_else(|| VerifySpec {
            strict: false,
            pose: request.pose.clone(),
            ..VerifySpec::default()
        });
        let outputs = request.into_outputs();
        if spec.is_some() && !outputs.has_artifacts() {
            return Err(invalid(
                "materialization requires at least one build output",
            ));
        }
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
        let inputs = protected_inputs(self.control, Some(&revision), result.input_paths);
        let files = preflight(session_dir, &spec, &result.artifacts, &inputs, self.control)?;
        if self.budget.max_ephemeral_pins < result.artifacts.len() {
            return Err(SessionError::new(
                SessionErrorKind::BudgetExceeded,
                "standalone build exceeds its artifact pin allowance",
            ));
        }
        receipt.artifacts = result
            .artifacts
            .stage(self.store, &self.head.public.store_instance_id)?;
        {
            let _commit = self.store.commit(true, self.control)?;
            self.store.pin(
                &self.head.public.store_instance_id,
                &receipt.artifacts,
                self.budget.max_ephemeral_pins,
            )?;
        }
        if let Some(spec) = &spec {
            receipt.materialization = Some(deliver(
                session_dir,
                spec,
                &files,
                &inputs,
                receipt.head.commit_seq,
                self.control,
            ));
        }
        Ok(receipt)
    }

    pub(crate) fn rejected(
        &self,
        receipt: &mut SessionReceipt,
        error: SessionError,
    ) -> Result<SessionReceipt, SessionError> {
        if verification_error(&error) {
            receipt
                .gate_failures
                .push(GateFailure::new(error.code(), &error.message));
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
    Ok(ExportSpec {
        filename: format!("audit.{format}"),
        format: None,
        bake_at: None,
    })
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

pub(crate) fn protected_inputs(
    control: &SessionControl,
    revision: Option<&RecipeRevision>,
    mut observed: Vec<PathBuf>,
) -> Vec<PathBuf> {
    if let (Some(root), Some(revision)) = (&control.asset_root, revision) {
        observed.extend(
            revision
                .asset_lock
                .authorized_root_paths()
                .map(|path| root.join(path)),
        );
    }
    observed
}

pub(crate) type MaterializeFiles = Vec<(String, SharedBytes)>;

pub(crate) fn preflight(
    session_dir: Option<&std::path::Path>,
    spec: &Option<MaterializeSpec>,
    staged: &StagedArtifacts,
    inputs: &[PathBuf],
    control: &SessionControl,
) -> Result<MaterializeFiles, SessionError> {
    let Some(spec) = spec else {
        return Ok(Vec::new());
    };
    let files = staged.materialize_files();
    if files.is_empty() {
        return Err(invalid("materialization requires at least one output"));
    }
    materialize::preflight_materialization(session_dir, spec, &files, inputs, control)?;
    Ok(files)
}

pub(crate) fn deliver(
    session_dir: Option<&std::path::Path>,
    spec: &MaterializeSpec,
    files: &MaterializeFiles,
    inputs: &[PathBuf],
    sequence: u64,
    control: &SessionControl,
) -> MaterializationReport {
    materialize::materialize(session_dir, spec, files, inputs, sequence, control).unwrap_or_else(
        |error| {
            let mut report = MaterializationReport::failed(sequence, &error);
            report
                .files
                .extend(files.iter().map(|(filename, _)| MaterializedFileStatus {
                    filename: filename.clone(),
                    status: MaterializedFileOutcome::Skipped,
                }));
            report
        },
    )
}
