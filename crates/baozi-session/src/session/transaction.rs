use std::collections::BTreeMap;

use crate::audit::Evaluation;
use crate::build::{MaterializeFiles, RunOptions, deliver, preflight};
use crate::diagnostics::AuditSnapshot;
use crate::edit::apply_ops;
use crate::error::{corrupt, invalid};
use crate::history::{
    HeadManifest, ReceiptIndex, check_expected, check_request_id, encode_revision, find_revision,
    head_conflict, load_commit, previous_content, reachable_commit, read_revision,
    read_revision_with_inputs,
};
use crate::materialize::{DeliveryScope, ObservedTargets, protection::InputProtection};
use crate::store::{Maintenance, ObjectKind, object_id};
use crate::{
    ChangedParts, CheckpointRecord, CommitAction, CommitRecord, EditRequest,
    GltfStrictPresetRecord, HistoryRequest, ImportPolicyRecord, MaterializeSpec, RecipeRevision,
    SessionControl, SessionError, SessionErrorKind, SessionHead, SessionReceipt, SessionRequest,
    UndoTarget,
};

use super::{BaselineEditPlan, RecipeErrorFormatter, Session};

type EditResolver<'a, 'plan> =
    dyn Fn(Option<&RecipeRevision>) -> Result<BaselineEditPlan<'plan>, SessionError> + 'a;

type EditAnnotations<'a> = (
    Option<ImportPolicyRecord>,
    Option<&'a RecipeErrorFormatter<'a>>,
);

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
    ) -> Result<SessionReceipt, SessionError> {
        if !dry_run {
            self.authorize_write(control)?;
        }
        control.check()?;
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
        let (digest, format_recipe_error) = if let Some(digest) = digest {
            (digest, None)
        } else {
            let revision = read_revision(&maint, baseline.public.recipe_rev.as_deref())?;
            let (_, format_recipe_error) = resolve_edit_plan(
                &mut request,
                revision.as_ref(),
                resolver.expect("edit resolver"),
            )?;
            (self.intent_digest(&request)?, format_recipe_error)
        };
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
        let mut receipt = SessionReceipt::new(baseline.public.clone());
        receipt.baseline_head = Some(baseline.public.clone());
        let previous = baseline.commit(&maint)?;
        let candidate = match &request {
            SessionRequest::Edit(edit) => self.edit(
                &evaluation,
                edit,
                previous.as_ref(),
                &mut receipt,
                format_recipe_error,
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
                HistoryRequest::Undo { message, .. } | HistoryRequest::Rollback { message, .. },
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
            receipt.durability_warning = guard.write_head(&next)?;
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
        let (legacy_replay_policy, _) = resolve_edit_plan(&mut request, revision.as_ref(), resolve)
            .map_err(|error| match error.kind {
                SessionErrorKind::InvalidRequest
                | SessionErrorKind::InvalidRecipe
                | SessionErrorKind::TemplateDetached
                | SessionErrorKind::NotFound => intent_conflict(),
                _ => error,
            })?;
        let digest = self.intent_digest(&request);
        if digest
            .as_ref()
            .is_ok_and(|digest| digest == &entry.request_digest)
        {
            return replay;
        }
        if let Some(policy) = legacy_replay_policy {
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
        let prior = read_revision_with_inputs(eval.store, eval.head.public.recipe_rev.as_deref())?;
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
        let mut candidate = apply_ops(
            prior_revision,
            &request.ops,
            &self.budget,
            format_recipe_error,
        )?;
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
        let recipe = std::mem::take(&mut candidate.recipe);
        let diagnostics = std::mem::take(&mut candidate.diagnostics);
        let revision = candidate.finish(assets.lock.clone(), policy)?;
        let revision_bytes = encode_revision(&revision, &inputs)?;
        let revision_id = object_id(ObjectKind::RecipeRev, &revision_bytes);
        receipt.changed_parts = Some(ChangedParts::between(
            prior_revision,
            Some(&revision),
            &self.budget.model,
        )?);
        let mut scene = eval.compile(
            &recipe,
            &revision,
            assets,
            request.verify.strict,
            format_recipe_error,
        )?;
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
    Ok((plan.legacy_replay_policy, plan.format_recipe_error))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditOp, ExpectedHead, MemoryStore, SessionBudget};

    // Bytes and digest captured from M5, including a Strict policy and a default JSON checkout.
    const M5_REQUEST: &str = concat!(
        r#"{"tool":"edit","request_id":"m5-strict","expected_head":"force_latest","ops":[{"op":"replace_recipe","recipe":{"schema_version":1,"params":{"width":{"type":"float","default":1.25}},"defs":{"block":{"op":"box","size":[{"$param":"width"},1,1]}},"roots":[{"source":"block"}]},"params":{"width":1.25},"refresh_assets":false}],"#,
        r#""asset_ingest":null,"import_policy":{"strict":true,"image_load_policy":"load","required_formats":[]},"#,
        r#""verify":{"fail_on":"error","strict":true,"max_texture_size":null,"for_export":null,"contact_config":{"enabled":false,"contact_tolerance_meters":0.0001,"near_gap_threshold_meters":0.005,"warn_on_near_gap":false,"fail_on_unknown":true,"max_bodies":4096,"max_candidate_pairs":65536,"max_triangle_checks":5000000,"max_reported_pairs":256,"max_memory_bytes":67108864},"pose":{"kind":"rest"}},"#,
        r#""outputs":{"delivery":{"target":"none","output_format":null,"optimize":null,"pack_uvs":false,"uv_padding":null,"uv_resolution":null,"uv_scope":null,"uv_destination":null,"normal_handedness":"auto","compress":null,"max_texture_size":null,"embed_mating_metadata":false},"renders":[],"exports":[],"visual_diff":null,"checkout_recipe":{"filename":"model.bzi","template":false,"asset_lock_filename":null}},"materialize":null}"#,
    );
    const M5_DIGEST: &str = "a1301b6b465a2b3b10df4045188ba5eee399e1b25d1878f5ea57d49010a76b54";

    #[test]
    fn m5_request_with_an_export_and_checkout_keeps_its_intent_digest() {
        let legacy = M5_REQUEST.replace(
            r#""exports":[]"#,
            r#""exports":[{"filename":"model.glb","format":null,"bake_at":null}]"#,
        );
        let request: SessionRequest = serde_json::from_str(&legacy).unwrap();
        let session = Session::new(MemoryStore::new());
        assert_eq!(serde_json::to_string(&request).unwrap(), legacy);
        assert_eq!(
            session.intent_digest(&request).unwrap(),
            "818ed3ac97323e33a452350119ead73d2e0d1123735c43748e04de2bdfd0498c",
        );
    }

    #[test]
    fn m5_strict_request_retains_intent_bytes_replay_and_expiration() {
        let session = Session::new(MemoryStore::new()).with_budget(SessionBudget {
            max_retained_receipts: 2,
            ..SessionBudget::default()
        });
        let control = SessionControl::default();
        let request: SessionRequest = serde_json::from_str(M5_REQUEST).unwrap();
        assert_eq!(serde_json::to_string(&request).unwrap(), M5_REQUEST);
        assert_eq!(session.intent_digest(&request).unwrap(), M5_DIGEST);

        let first = session.execute(request.clone(), &control).unwrap();
        assert!(first.committed, "{:?}", first.gate_failures);
        {
            let store = session.store.maint(false, &control).unwrap();
            let head = store.commit(false, &control).unwrap().read_head().unwrap();
            let index = ReceiptIndex::load(&store, &head).unwrap();
            assert_eq!(index.entries["m5-strict"].request_digest, M5_DIGEST);
        }
        let advance = |id: &str| {
            let receipt = session
                .execute(
                    SessionRequest::Edit(EditRequest::new(
                        id,
                        ExpectedHead::ForceLatest,
                        vec![EditOp::SetName {
                            name: Some(id.into()),
                        }],
                    )),
                    &control,
                )
                .unwrap();
            assert!(receipt.committed, "{:?}", receipt.gate_failures);
            receipt.head
        };
        let SessionRequest::Edit(edit) = &request else {
            unreachable!("the M5 fixture is an edit");
        };
        let replay_resolved = |mut request: EditRequest| {
            let ops = std::mem::take(&mut request.ops);
            session.execute_edit_with_baseline(request, &control, false, |revision| {
                assert!(
                    revision.is_none(),
                    "resolve against the original genesis state"
                );
                Ok(ops.clone())
            })
        };
        let replay_legacy = || {
            session.execute_edit_with_baseline_plan(edit.clone(), &control, false, |_| {
                let legacy = edit.import_policy.clone().unwrap();
                let mut primary = legacy.clone();
                primary.gltf_strict_preset = Some(GltfStrictPresetRecord::KhronosValidator);
                Ok(BaselineEditPlan::new(edit.ops.clone(), Some(primary))
                    .with_legacy_replay_policy(legacy))
            })
        };

        let newer = advance("second");
        for replay in [
            session.execute(request.clone(), &control),
            replay_resolved(edit.clone()),
            replay_legacy(),
        ] {
            let replay = replay.unwrap();
            assert!(replay.committed && replay.replayed);
            assert_eq!(replay.head, first.head);
            assert_eq!(replay.current_head.as_ref(), Some(&newer));
            assert_eq!(replay.artifacts, first.artifacts);
        }

        advance("third");
        for replay in [
            session.execute(request.clone(), &control),
            replay_resolved(edit.clone()),
            replay_legacy(),
        ] {
            let error = replay.unwrap_err();
            assert_eq!(error.kind, SessionErrorKind::IdempotencyExpired);
            assert_eq!(error.original_commit_seq, Some(first.head.commit_seq));
            assert_eq!(error.original_commit_id, first.head.head_commit);
        }
        let mut explicit = edit.clone();
        explicit.import_policy.as_mut().unwrap().gltf_strict_preset =
            Some(GltfStrictPresetRecord::KhronosValidator);
        for replay in [
            session.execute(SessionRequest::Edit(explicit.clone()), &control),
            replay_resolved(explicit),
        ] {
            assert_eq!(
                replay.unwrap_err().kind,
                SessionErrorKind::IdempotencyConflict
            );
        }
    }
}
