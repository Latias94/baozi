use std::{collections::BTreeMap, path::PathBuf};

use crate::audit::Evaluation;
use crate::build::{MaterializeFiles, RunOptions, deliver, preflight, protected_inputs};
use crate::diagnostics::AuditSnapshot;
use crate::edit::apply_ops;
use crate::error::invalid;
use crate::history::{
    HeadManifest, ReceiptIndex, check_expected, find_revision, head_conflict, previous_content,
    reachable_commit, read_revision,
};
use crate::store::{ObjectKind, object_id};
use crate::{
    ChangedParts, CheckpointRecord, CommitAction, CommitRecord, EditRequest, ExpectedHead,
    HistoryRequest, MaterializeSpec, RecipeRevision, SessionControl, SessionError,
    SessionErrorKind, SessionReceipt, SessionRequest, UndoTarget,
};

use super::Session;

struct Candidate {
    action: CommitAction,
    recipe_rev: Option<String>,
    undo_target: Option<UndoTarget>,
    audit: Option<AuditSnapshot>,
    checkpoints: BTreeMap<String, CheckpointRecord>,
    delivery: Option<Delivery>,
}

struct Delivery {
    spec: MaterializeSpec,
    files: MaterializeFiles,
    inputs: Vec<PathBuf>,
}

impl Session {
    pub(super) fn mutate(
        &self,
        request: &SessionRequest,
        request_id: &str,
        expected: &ExpectedHead,
        digest: String,
        control: &SessionControl,
    ) -> Result<SessionReceipt, SessionError> {
        let maint = self.store.maint(false, control)?;
        let baseline = maint.commit(false, control)?.read_head()?;
        let index = ReceiptIndex::load(&maint, &baseline)?;
        if let Some(receipt) = index.replay(&maint, &baseline.public, request_id, &digest)? {
            return Ok(receipt);
        }
        check_expected(expected, &baseline.public)?;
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
        };
        let mut receipt = SessionReceipt::new(baseline.public.clone());
        receipt.baseline_head = Some(baseline.public.clone());
        let previous = baseline.commit(&maint)?;
        let candidate = match request {
            SessionRequest::Edit(edit) => {
                self.edit(&evaluation, edit, previous.as_ref(), &mut receipt)
            }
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
        let record = CommitRecord {
            store_instance_id: baseline.public.store_instance_id.clone(),
            commit_seq,
            parent_commit: baseline.public.head_commit.clone(),
            undo_target: candidate.undo_target,
            recipe_rev: candidate.recipe_rev,
            action: candidate.action,
            artifacts: receipt.artifacts.clone(),
            build_key: receipt.build_key.clone(),
            audit: candidate.audit,
        };
        let mut next = HeadManifest {
            public: baseline.public.clone(),
            checkpoints: candidate.checkpoints,
            receipt_index_object: None,
        };
        next.public.commit_seq = commit_seq;
        next.public.recipe_rev.clone_from(&record.recipe_rev);
        {
            let guard = maint.commit(true, control)?;
            let current = guard.read_head()?;
            // A concurrent execution of this request can win even when the CAS baseline changed.
            let mut index = ReceiptIndex::load(&maint, &current)?;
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
            next.receipt_index_object = Some(maint.put_json(ObjectKind::ReceiptIndex, &index)?);
            control.check()?;
            receipt.durability_warning = guard.write_head(&next)?;
        }
        drop(maint);
        if let Some(Delivery {
            spec,
            files,
            inputs,
        }) = candidate.delivery
        {
            receipt.materialization = Some(deliver(
                self.store.root(),
                &spec,
                &files,
                &inputs,
                commit_seq,
                control,
            ));
        }
        Ok(receipt)
    }

    fn edit(
        &self,
        eval: &Evaluation<'_, '_>,
        request: &EditRequest,
        previous: Option<&CommitRecord>,
        receipt: &mut SessionReceipt,
    ) -> Result<Option<Candidate>, SessionError> {
        if request.ops.is_empty() || request.ops.len() > self.budget.max_edit_ops {
            return Err(invalid(
                "edit batch must contain operations within the session budget",
            ));
        }
        request.verify.validate()?;
        let prior = read_revision(eval.store, eval.head.public.recipe_rev.as_deref())?;
        let mut candidate = apply_ops(prior.as_ref(), &request.ops, &self.budget)?;
        let prior_policy = prior.as_ref().map(|revision| &revision.import_policy);
        let mut policy = request
            .import_policy
            .as_ref()
            .or(prior_policy)
            .cloned()
            .unwrap_or_default();
        let mut assets = eval.assets(
            &candidate.recipe,
            &policy,
            prior.as_ref().map(|revision| &revision.asset_lock),
            request.asset_ingest.as_ref(),
            candidate.refresh_assets,
        )?;
        policy
            .required_formats
            .extend(assets.lock.format_ids().map(str::to_owned));
        policy.required_formats.sort_unstable();
        policy.required_formats.dedup();
        assets.diagnostics.append(&mut candidate.diagnostics);
        let recipe = std::mem::take(&mut candidate.recipe);
        let revision = candidate.finish(assets.lock.clone(), policy)?;
        let revision_bytes = serde_json::to_vec(&revision).map_err(invalid)?;
        let revision_id = object_id(ObjectKind::RecipeRev, &revision_bytes);
        receipt.changed_parts = Some(ChangedParts::between(
            prior.as_ref(),
            Some(&revision),
            &self.budget.model,
        )?);
        let scene = eval.compile(&recipe, &revision, assets, request.verify.strict)?;
        let mut run = eval.evaluate(
            scene,
            &revision,
            &revision_id,
            RunOptions {
                outputs: &request.outputs,
                verify: &request.verify,
                lint: true,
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
        if let Some(prior_id) = &eval.head.public.recipe_rev {
            run.artifacts.add_source_revision(prior_id);
        }
        let mut delivery = None;
        if let Some(spec) = &request.materialize {
            let inputs = protected_inputs(eval.control, Some(&revision), run.input_paths);
            let inputs = protected_inputs(eval.control, prior.as_ref(), inputs);
            let files = preflight(
                self.store.root(),
                &request.materialize,
                &run.artifacts,
                &inputs,
                eval.control,
            )?;
            delivery = Some(Delivery {
                spec: spec.clone(),
                files,
                inputs,
            });
        }
        eval.control.check()?;
        eval.store
            .put_object(ObjectKind::RecipeRev, &revision_bytes)?;
        receipt.artifacts = run
            .artifacts
            .stage(eval.store, &eval.head.public.store_instance_id)?;
        let undo_target = if eval.head.public.recipe_rev.is_some() {
            previous_content(eval.store, eval.head)?
        } else {
            UndoTarget::Genesis
        };
        Ok(Some(Candidate {
            action: CommitAction::Edit,
            recipe_rev: Some(revision_id),
            undo_target: Some(undo_target),
            audit: Some(run.audit),
            checkpoints: eval.head.checkpoints.clone(),
            delivery,
        }))
    }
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
            HistoryRequest::CheckpointCreate { name, note, .. } => {
                if name.is_empty()
                    || name.len() > 256
                    || name.contains('\0')
                    || note.as_ref().is_some_and(|note| note.len() > 4096)
                {
                    return Err(invalid("invalid checkpoint name or note size"));
                }
                if checkpoints.contains_key(name) {
                    return Err(invalid(format!("checkpoint {name:?} already exists")));
                }
                if checkpoints.len() >= self.budget.max_checkpoints {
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
        let audit = restore.and_then(|commit| commit.audit);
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
            undo_target,
            audit,
            checkpoints,
            delivery: None,
        })
    }
}
