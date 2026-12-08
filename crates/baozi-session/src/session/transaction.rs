use std::collections::BTreeMap;
use std::path::Path;

use crate::audit::Evaluation;
use crate::build::{MaterializeFiles, RunOptions, deliver, preflight};
use crate::diagnostics::AuditSnapshot;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
use crate::disk_recipe::{ModulePreparation, ModuleWrite};
use crate::edit::{apply_ops_with_control, locate_bzi_error};
use crate::error::{corrupt, invalid};
use crate::history::{
    HeadManifest, ReceiptIndex, check_expected, check_request_id, encode_revision, find_revision,
    head_conflict, load_commit, previous_content, reachable_commit, read_commit_revision,
    read_revision,
};
use crate::materialize::{DeliveryScope, ObservedTargets, protection::InputProtection};
use crate::request::validate_render_outputs;
use crate::revision::{BziBudget, bzi_control};
use crate::store::{Maintenance, ObjectKind, object_id};
use crate::{
    ChangedParts, CheckpointRecord, CommitAction, CommitRecord, DiskRecipeBinding, EditOp,
    EditRequest, GltfStrictPresetRecord, HistoryRequest, ImportPolicyRecord, MaterializeSpec,
    RecipeRevision, SessionControl, SessionError, SessionErrorKind, SessionHead, SessionReceipt,
    SessionRequest, UndoTarget,
};

use super::{BaselineEditPlan, RecipeErrorFormatter, Session};

type EditResolver<'a, 'plan> =
    dyn Fn(Option<&RecipeRevision>) -> Result<BaselineEditPlan<'plan>, SessionError> + 'a;

#[derive(Default)]
struct EditAnnotations<'a> {
    legacy_replay_policy: Option<ImportPolicyRecord>,
    format_recipe_error: Option<&'a RecipeErrorFormatter<'a>>,
    disk_recipe: Option<Option<DiskRecipeBinding>>,
}

struct Candidate {
    action: CommitAction,
    recipe_rev: Option<String>,
    input_protection: Option<String>,
    undo_target: Option<UndoTarget>,
    audit: Option<AuditSnapshot>,
    checkpoints: BTreeMap<String, CheckpointRecord>,
    delivery: Option<Delivery>,
}

struct Delivery {
    spec: MaterializeSpec,
    files: MaterializeFiles,
    inputs: InputProtection,
    observed: ObservedTargets,
}

impl Session {
    pub(super) fn mutate(
        &self,
        mut request: SessionRequest,
        resolver: Option<&EditResolver<'_, '_>>,
        control: &SessionControl,
        dry_run: bool,
        authorized_entry: Option<&Path>,
    ) -> Result<SessionReceipt, SessionError> {
        if !dry_run {
            self.authorize_write(control)?;
        }
        control.check()?;
        if let SessionRequest::Edit(edit) = &request {
            validate_render_outputs(&edit.outputs.renders, edit.outputs.visual_diff.as_ref())?;
        }
        let (request_id, expected) = request.mutation().expect("mutation request");
        check_request_id(request_id)?;
        // The intent and replay index use the caller's policy before revision defaults apply.
        let digest = resolver
            .is_none()
            .then(|| self.intent_digest(&request))
            .transpose()?;
        let maint = self.store.maint(false, control)?;
        let baseline = maint.commit(false, control)?.read_head()?;
        let index = ReceiptIndex::load(&maint, &baseline)?;
        if let Some(digest) = &digest
            && let Some(receipt) = index.replay(&maint, &baseline.public, request_id, digest)?
        {
            return Ok(receipt);
        }
        if let Some(resolve) = resolver
            && index.entries.contains_key(request_id)
        {
            return self.replay_resolved(&maint, &baseline, &index, request, resolve);
        }
        check_expected(expected, &baseline.public)?;
        let (digest, mut annotations) = if let Some(digest) = digest {
            (digest, EditAnnotations::default())
        } else {
            let revision = read_revision(&maint, baseline.public.recipe_rev.as_deref())?;
            let annotations = resolve_edit_plan(
                &mut request,
                revision.as_ref(),
                resolver.expect("edit resolver"),
            )?;
            (self.intent_digest(&request)?, annotations)
        };
        let mut receipt = SessionReceipt::new(baseline.public.clone());
        receipt.baseline_head = Some(baseline.public.clone());
        let mut module_control = None;
        #[cfg(all(feature = "fs", not(target_family = "wasm")))]
        let mut module_write = None;
        if let Some(entry) = authorized_entry {
            let SessionRequest::Edit(edit) = &mut request else {
                return Err(invalid("write_module requires an edit request"));
            };
            let [EditOp::WriteModule { path, content }] = edit.ops.as_slice() else {
                return Err(invalid("write_module must be the only edit operation"));
            };
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            {
                let prepared = match ModuleWrite::prepare(
                    entry,
                    baseline.disk_recipe.as_ref(),
                    path,
                    content,
                    &self.budget,
                    control,
                )? {
                    ModulePreparation::Ready(prepared) => prepared,
                    ModulePreparation::Invalid(diagnostic) => {
                        diagnostic.reject(&mut receipt);
                        return Ok(receipt);
                    }
                };
                edit.ops = vec![prepared.replacement];
                if edit.asset_ingest.is_none() && control.asset_root.is_some() {
                    edit.asset_ingest = Some(crate::AssetIngest {
                        asset_root: control.asset_root.clone(),
                        ..Default::default()
                    });
                }
                let mut local = control.clone();
                local.input_paths.extend(prepared.inputs);
                module_control = Some(local);
                annotations.disk_recipe = Some(Some(prepared.binding));
                module_write = Some(prepared.write);
            }
            #[cfg(not(all(feature = "fs", not(target_family = "wasm"))))]
            {
                let _ = (entry, path, content, &mut annotations, &mut module_control);
                return Err(invalid("write_module requires native filesystem support"));
            }
        }
        let control = module_control.as_ref().unwrap_or(control);
        let (request_id, _) = request.mutation().expect("mutation request");
        let commit_seq = baseline.public.commit_seq.checked_add(1).ok_or_else(|| {
            SessionError::new(
                SessionErrorKind::BudgetExceeded,
                "commit sequence is exhausted",
            )
        })?;
        let evaluation = Evaluation {
            store: &maint,
            head: &baseline,
            host: &*self.host,
            budget: &self.budget,
            control,
            dry_run,
        };
        let previous = baseline.commit(&maint)?;
        let candidate = match &request {
            SessionRequest::Edit(edit) => self.edit(
                &evaluation,
                edit,
                previous.as_ref(),
                &mut receipt,
                annotations.format_recipe_error,
            ),
            SessionRequest::History(action) => evaluation
                .history_edit(action, previous.as_ref(), &mut receipt)
                .map(Some),
            _ => unreachable!("only edit and history requests mutate"),
        };
        let candidate = match candidate {
            Ok(Some(candidate)) => candidate,
            Ok(None) => return Ok(receipt),
            Err(error) => return evaluation.rejected(&mut receipt, error),
        };
        let message = match &request {
            SessionRequest::Edit(edit) => edit.message.clone(),
            SessionRequest::History(
                HistoryRequest::Undo { message, .. }
                | HistoryRequest::Redo { message, .. }
                | HistoryRequest::Rollback { message, .. },
            ) => message.clone(),
            _ => None,
        };
        if let Some(message) = &message {
            receipt.data["message"] = serde_json::json!(message);
        }
        if dry_run {
            control.check()?;
            return Ok(receipt);
        }
        let record = CommitRecord {
            store_instance_id: baseline.public.store_instance_id.clone(),
            commit_seq,
            parent_commit: baseline.public.head_commit.clone(),
            undo_target: candidate.undo_target,
            recipe_rev: candidate.recipe_rev,
            input_protection: candidate.input_protection,
            action: candidate.action,
            artifacts: receipt.artifacts.clone(),
            build_key: receipt.build_key.clone(),
            message,
            audit: candidate.audit,
        };
        let mut next = HeadManifest {
            public: baseline.public.clone(),
            checkpoints: candidate.checkpoints,
            receipt_index_object: None,
            disk_recipe: annotations
                .disk_recipe
                .unwrap_or_else(|| baseline.disk_recipe.clone()),
        };
        next.public.commit_seq = commit_seq;
        next.public.recipe_rev.clone_from(&record.recipe_rev);
        {
            let guard = maint.commit(true, control)?;
            let current = guard.read_head()?;
            // A concurrent execution of this request can win even when the CAS baseline changed.
            let mut index = ReceiptIndex::load(&maint, &current)?;
            if let Some(resolve) = resolver
                && index.entries.contains_key(request_id)
            {
                // Resolving from the winner's baseline can be expensive. Release COMMIT first.
                drop(guard);
                return self.replay_resolved(&maint, &current, &index, request, resolve);
            }
            if let Some(receipt) = index.replay(&maint, &current.public, request_id, &digest)? {
                return Ok(receipt);
            }
            if current != baseline {
                return Err(head_conflict(&current.public));
            }
            next.public.head_commit = Some(maint.put_json(ObjectKind::Commit, &record)?);
            receipt.committed = true;
            receipt.head.clone_from(&next.public);
            index.insert(
                request_id.to_owned(),
                digest,
                &receipt,
                &maint,
                &self.budget,
            )?;
            index.bind(&next.public);
            next.receipt_index_object = Some(maint.put_json(ObjectKind::ReceiptIndex, &index)?);
            control.check()?;
            let publish_head = || guard.write_head(&next);
            #[cfg(all(feature = "fs", not(target_family = "wasm")))]
            let publish_head = || match module_write {
                Some(write) => write.publish(control, publish_head),
                None => publish_head(),
            };
            receipt.durability_warning = publish_head()?;
        }
        if let Some(Delivery {
            spec,
            files,
            inputs,
            observed,
        }) = candidate.delivery
        {
            receipt.materialization = Some(deliver(
                &DeliveryScope {
                    session_dir: self.store.root(),
                    inputs: &inputs,
                    control,
                },
                &spec,
                &files,
                &observed,
                commit_seq,
                || {
                    // A newer commit may have published matching bytes without replacing the
                    // file. Check the committed tip while holding the publication locks too.
                    if maint.commit(false, control)?.read_head()?.public != next.public {
                        return Err(SessionError::new(
                            SessionErrorKind::MaterializationConflict,
                            "a newer commit superseded this automatic delivery",
                        ));
                    }
                    Ok(())
                },
            ));
        }
        Ok(receipt)
    }

    fn replay_resolved(
        &self,
        store: &Maintenance<'_>,
        head: &HeadManifest,
        index: &ReceiptIndex,
        mut request: SessionRequest,
        resolve: &EditResolver<'_, '_>,
    ) -> Result<SessionReceipt, SessionError> {
        let (request_id, expected) = request.mutation().expect("mutation request");
        let entry = &index.entries[request_id];
        // Read the cached outcome for its baseline; return it only after checking this intent.
        let replay = match index.replay(store, &head.public, request_id, &entry.request_digest) {
            Ok(Some(receipt)) => Ok(receipt),
            Err(error) if error.kind == SessionErrorKind::IdempotencyExpired => Err(error),
            Err(error) => return Err(error),
            Ok(None) => unreachable!("request ID is in the index"),
        };
        let baseline = match replay
            .as_ref()
            .ok()
            .and_then(|receipt| receipt.baseline_head.clone())
        {
            Some(baseline) => baseline,
            None => prior_head(store, head, &entry.commit_id, entry.commit_seq)?,
        };
        check_expected(expected, &baseline).map_err(|_| intent_conflict())?;
        let revision = read_revision(store, baseline.recipe_rev.as_deref())?;
        let annotations = resolve_edit_plan(&mut request, revision.as_ref(), resolve).map_err(
            |error| match error.kind {
                SessionErrorKind::InvalidRequest
                | SessionErrorKind::InvalidRecipe
                | SessionErrorKind::TemplateDetached
                | SessionErrorKind::NotFound => intent_conflict(),
                _ => error,
            },
        )?;
        let digest = self.intent_digest(&request);
        if digest
            .as_ref()
            .is_ok_and(|digest| digest == &entry.request_digest)
        {
            return replay;
        }
        if let Some(policy) = annotations.legacy_replay_policy {
            let SessionRequest::Edit(edit) = &mut request else {
                unreachable!("only edits have a legacy import policy");
            };
            edit.import_policy = Some(policy);
            if self.intent_digest(&request)? == entry.request_digest {
                return replay;
            }
        }
        digest?;
        Err(intent_conflict())
    }

    fn edit(
        &self,
        eval: &Evaluation<'_, '_>,
        request: &EditRequest,
        previous: Option<&CommitRecord>,
        receipt: &mut SessionReceipt,
        format_recipe_error: Option<&RecipeErrorFormatter<'_>>,
    ) -> Result<Option<Candidate>, SessionError> {
        if request.ops.is_empty() || request.ops.len() > self.budget.max_edit_ops {
            return Err(invalid(
                "edit batch must contain operations within the session budget",
            ));
        }
        request.verify.validate()?;
        let prior = read_commit_revision(eval.store, previous)?;
        let prior_revision = prior.as_ref().map(|(revision, _)| revision);
        let mut policy = match &request.import_policy {
            Some(policy) => {
                let mut policy = policy.clone();
                if policy.strict {
                    policy
                        .gltf_strict_preset
                        .get_or_insert(GltfStrictPresetRecord::KhronosValidator);
                } else if policy.gltf_strict_preset.is_some() {
                    return Err(invalid("gltf_strict_preset requires strict imports"));
                }
                policy
            }
            // Keep the stored preset, including the omitted value used by legacy Strict revisions.
            None => prior_revision
                .map(RecipeRevision::import_policy_for_edit)
                .unwrap_or_default(),
        };
        let mut bzi_budget = BziBudget::new(&self.budget.model);
        let mut candidate = apply_ops_with_control(
            prior_revision,
            &request.ops,
            &self.budget,
            format_recipe_error,
            &mut bzi_budget,
            bzi_control(eval.control),
        )?;
        if request.asset_ingest.is_none() {
            candidate.check_bzi_asset_capture(prior_revision)?;
        }
        let assets = eval.assets(
            &candidate.recipe,
            &policy,
            prior_revision,
            request.asset_ingest.as_ref(),
            candidate.refresh_assets,
        )?;
        policy.record_formats(&assets.lock);
        let mut inputs = assets.input_protection.clone();
        let prior_inputs = prior.as_ref().map(|(_, inputs)| inputs);
        if request.asset_ingest.is_none()
            && !candidate.refresh_assets
            && let Some(prior_inputs) = prior_inputs
        {
            inputs.merge(prior_inputs.clone());
        }
        inputs.add_paths(&eval.control.input_paths, eval.control)?;
        let mut recipe = std::mem::take(&mut candidate.recipe);
        let bzi_expansion = candidate.bzi_expansion.take().map(|mut parsed| {
            parsed.resolved.recipe = std::mem::take(&mut recipe);
            parsed
        });
        let diagnostics = std::mem::take(&mut candidate.diagnostics);
        let revision = candidate.finish(assets.lock.clone(), policy)?;
        let revision_bytes = encode_revision(&revision)?;
        let revision_id = object_id(ObjectKind::RecipeRev, &revision_bytes);
        receipt.changed_parts = Some(ChangedParts::between(
            prior_revision,
            Some(&revision),
            &self.budget.model,
        )?);
        let mut scene = if let Some((parsed, source)) = bzi_expansion
            .as_ref()
            .zip(revision.template_bzi_source.as_deref())
        {
            eval.compile(
                parsed.recipe(),
                &revision,
                assets,
                request.verify.strict,
                Some(&|error| locate_bzi_error(parsed, source, error)),
            )
        } else {
            eval.compile(
                &recipe,
                &revision,
                assets,
                request.verify.strict,
                format_recipe_error,
            )
        }?;
        for diagnostic in diagnostics {
            scene.findings.producer(diagnostic);
        }
        let mut run = eval.evaluate(
            scene,
            &revision,
            &revision_id,
            RunOptions {
                outputs: &request.outputs,
                verify: &request.verify,
                lint: true,
                summarize_spatial: false,
                bzi_budget: Some(&mut bzi_budget),
            },
        )?;
        let old_audit = previous.and_then(|commit| commit.audit.as_ref());
        run.audit
            .list_in(receipt, old_audit, eval.head.public.recipe_rev.as_deref());
        receipt.gate_failures = run.gate_failures;
        receipt.build_key = Some(run.build_key);
        receipt.data = run.data;
        if receipt.rejected() {
            return Ok(None);
        }
        let input_protection = (!eval.dry_run && !inputs.is_empty())
            .then(|| eval.store.put_json(ObjectKind::InputProtection, &inputs))
            .transpose()?;
        if let Some(prior_id) = &eval.head.public.recipe_rev {
            run.artifacts.add_source_revision(prior_id);
        }
        if let Some(prior_inputs) = prior_inputs {
            inputs.merge(prior_inputs.clone());
        }
        inputs.merge(run.input_protection);
        let mut delivery = None;
        if let Some(spec) = &request.materialize {
            let (files, observed) = preflight(
                &DeliveryScope {
                    session_dir: self.store.root(),
                    inputs: &inputs,
                    control: eval.control,
                },
                spec,
                &run.artifacts,
            )?;
            if !eval.dry_run {
                delivery = Some(Delivery {
                    spec: spec.clone(),
                    files,
                    inputs: inputs.clone(),
                    observed,
                });
            }
        }
        eval.control.check()?;
        if !eval.dry_run {
            eval.store
                .put_object(ObjectKind::RecipeRev, &revision_bytes)?;
        }
        receipt.artifacts = run.artifacts.stage(
            eval.store,
            &eval.head.public.store_instance_id,
            &inputs,
            eval.dry_run,
        )?;
        let undo_target = if eval.head.public.recipe_rev.is_some() {
            previous_content(eval.store, eval.head)?
        } else {
            UndoTarget::Genesis
        };
        Ok(Some(Candidate {
            action: CommitAction::Edit,
            recipe_rev: Some(revision_id),
            input_protection,
            undo_target: Some(undo_target),
            audit: Some(run.audit),
            checkpoints: eval.head.checkpoints.clone(),
            delivery,
        }))
    }
}

fn resolve_edit_plan<'a>(
    request: &mut SessionRequest,
    revision: Option<&RecipeRevision>,
    resolve: &EditResolver<'_, 'a>,
) -> Result<EditAnnotations<'a>, SessionError> {
    let SessionRequest::Edit(edit) = request else {
        unreachable!("only edit operations are resolved from a baseline");
    };
    let plan = resolve(revision)?;
    edit.ops = plan.ops;
    edit.import_policy = plan.import_policy;
    Ok(EditAnnotations {
        legacy_replay_policy: plan.legacy_replay_policy,
        format_recipe_error: plan.format_recipe_error,
        disk_recipe: plan.disk_recipe,
    })
}

fn prior_head(
    store: &Maintenance<'_>,
    head: &HeadManifest,
    commit_id: &str,
    commit_seq: u64,
) -> Result<SessionHead, SessionError> {
    if commit_seq > head.public.commit_seq {
        return Err(corrupt("receipt index sequence is ahead of HEAD"));
    }
    let commit = load_commit(store, head, commit_id, commit_seq)?;
    let commit_seq = commit.commit_seq - 1;
    let recipe_rev = commit
        .parent_commit
        .as_deref()
        .map(|id| load_commit(store, head, id, commit_seq).map(|parent| parent.recipe_rev))
        .transpose()?
        .flatten();
    Ok(SessionHead {
        store_instance_id: commit.store_instance_id,
        commit_seq,
        recipe_rev,
        head_commit: commit.parent_commit,
    })
}

fn intent_conflict() -> SessionError {
    SessionError::new(
        SessionErrorKind::IdempotencyConflict,
        "request_id already identifies a different intent",
    )
}

impl Evaluation<'_, '_> {
    fn history_edit(
        &self,
        request: &HistoryRequest,
        previous: Option<&CommitRecord>,
        receipt: &mut SessionReceipt,
    ) -> Result<Candidate, SessionError> {
        let mut checkpoints = self.head.checkpoints.clone();
        let (action, restore, undo_target) = match request {
            HistoryRequest::CheckpointCreate {
                name,
                note,
                overwrite,
                ..
            } => {
                if name.is_empty()
                    || name.len() > 256
                    || name.contains('\0')
                    || note.as_ref().is_some_and(|note| note.len() > 4096)
                {
                    return Err(invalid("invalid checkpoint name or note size"));
                }
                let exists = checkpoints.contains_key(name);
                if exists && !overwrite {
                    return Err(invalid(format!("checkpoint {name:?} already exists")));
                }
                if !exists && checkpoints.len() >= self.budget.max_checkpoints {
                    return Err(SessionError::new(
                        SessionErrorKind::BudgetExceeded,
                        "checkpoint budget exceeded",
                    ));
                }
                let target = self
                    .head
                    .public
                    .head_commit
                    .clone()
                    .map_or(UndoTarget::Genesis, UndoTarget::Commit);
                checkpoints.insert(
                    name.clone(),
                    CheckpointRecord {
                        store_instance_id: self.head.public.store_instance_id.clone(),
                        target,
                        commit_seq: self.head.public.commit_seq,
                        note: note.clone(),
                    },
                );
                (
                    CommitAction::CheckpointCreate,
                    previous.cloned(),
                    previous.and_then(|commit| commit.undo_target.clone()),
                )
            }
            HistoryRequest::CheckpointDelete { name, .. } => {
                checkpoints.remove(name).ok_or_else(|| {
                    SessionError::new(
                        SessionErrorKind::NotFound,
                        format!("unknown checkpoint {name:?}"),
                    )
                })?;
                (
                    CommitAction::CheckpointDelete,
                    previous.cloned(),
                    previous.and_then(|commit| commit.undo_target.clone()),
                )
            }
            HistoryRequest::Undo { .. } => {
                let target = previous
                    .and_then(|commit| commit.undo_target.as_ref())
                    .ok_or_else(|| {
                        SessionError::new(
                            SessionErrorKind::NotFound,
                            "there is no earlier logical undo state",
                        )
                    })?;
                let restore = match target {
                    UndoTarget::Genesis => None,
                    UndoTarget::Commit(id) => Some(reachable_commit(self.store, self.head, id)?),
                };
                let undo_target = restore
                    .as_ref()
                    .and_then(|commit| commit.undo_target.clone());
                (CommitAction::Undo, restore, undo_target)
            }
            HistoryRequest::Redo { .. } => {
                let undo_target = previous_content(self.store, self.head)?;
                let undone = match &undo_target {
                    UndoTarget::Genesis => None,
                    UndoTarget::Commit(id) => Some(reachable_commit(self.store, self.head, id)?),
                };
                let (id, seq) = undone
                    .filter(|commit| commit.action == CommitAction::Undo)
                    .and_then(|commit| commit.parent_commit.map(|id| (id, commit.commit_seq - 1)))
                    .ok_or_else(|| {
                        SessionError::new(SessionErrorKind::NotFound, "there is no undo to redo")
                    })?;
                let restore = load_commit(self.store, self.head, &id, seq)?;
                (CommitAction::Rollback, Some(restore), Some(undo_target))
            }
            HistoryRequest::Rollback { target, .. } => {
                let selected = find_revision(self.store, self.head, target)?;
                let undo_target = previous_content(self.store, self.head)?;
                (CommitAction::Rollback, selected.record, Some(undo_target))
            }
            _ => return Err(invalid("read-only history action cannot publish a commit")),
        };
        let recipe_rev = restore
            .as_ref()
            .and_then(|commit| commit.recipe_rev.clone());
        if action == CommitAction::Undo || action == CommitAction::Rollback {
            let before: Option<RecipeRevision> =
                read_revision(self.store, self.head.public.recipe_rev.as_deref())?;
            let after: Option<RecipeRevision> = read_revision(self.store, recipe_rev.as_deref())?;
            receipt.changed_parts = Some(ChangedParts::between(
                before.as_ref(),
                after.as_ref(),
                &self.budget.model,
            )?);
        }
        receipt.build_key = restore.as_ref().and_then(|commit| commit.build_key.clone());
        let (input_protection, audit) = restore
            .map(|commit| (commit.input_protection, commit.audit))
            .unwrap_or_default();
        if let Some(audit) = &audit {
            audit.list_in(
                receipt,
                previous.and_then(|commit| commit.audit.as_ref()),
                self.head.public.recipe_rev.as_deref(),
            );
        }
        Ok(Candidate {
            action,
            recipe_rev,
            input_protection,
            undo_target,
            audit,
            checkpoints,
            delivery: None,
        })
    }
}

#[cfg(test)]
mod tests;
