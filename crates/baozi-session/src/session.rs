#[cfg(all(feature = "fs", not(target_family = "wasm")))]
use std::path::Path;
use std::sync::Arc;

use baozi_model::ModelError;

use crate::audit::Evaluation;
use crate::bounded_bytes::BoundedBytes;
use crate::error::invalid;
use crate::history;
use crate::materialize::{self, DeliveryScope, protection::InputProtection};
use crate::{
    DefaultSessionHost, DiskRecipeBinding, EditOp, EditRequest, ExpectedHead, GcReport,
    ImportPolicyRecord, MaterializationReport, MaterializeSpec, RecipeRevision, RecoveryReport,
    RevisionTarget, SessionBudget, SessionControl, SessionError, SessionErrorKind, SessionHead,
    SessionHost, SessionReceipt, SessionRequest, Store,
};

mod transaction;
#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod workspace;

pub(crate) type RecipeErrorFormatter<'a> = dyn Fn(&ModelError) -> String + 'a;

/// Operations and import policy resolved together from one transaction baseline.
pub struct BaselineEditPlan<'a> {
    ops: Vec<EditOp>,
    import_policy: Option<ImportPolicyRecord>,
    legacy_replay_policy: Option<ImportPolicyRecord>,
    format_recipe_error: Option<&'a RecipeErrorFormatter<'a>>,
    disk_recipe: Option<Option<DiskRecipeBinding>>,
}

impl<'a> BaselineEditPlan<'a> {
    /// Creates a plan, optionally overriding the baseline's import policy.
    pub fn new(ops: Vec<EditOp>, import_policy: Option<ImportPolicyRecord>) -> Self {
        Self {
            ops,
            import_policy,
            legacy_replay_policy: None,
            format_recipe_error: None,
            disk_recipe: None,
        }
    }

    /// Allows replay of an older client request if substituting this policy reproduces
    /// the full stored intent digest. A new request always uses the primary policy.
    #[must_use]
    pub fn with_legacy_replay_policy(mut self, policy: ImportPolicyRecord) -> Self {
        self.legacy_replay_policy = Some(policy);
        self
    }

    /// Adds caller context to located recipe validation and compilation errors.
    /// This callback is transient and does not affect stored intent or revisions.
    #[must_use]
    pub fn with_recipe_error_formatter(
        mut self,
        format: &'a dyn Fn(&ModelError) -> String,
    ) -> Self {
        self.format_recipe_error = Some(format);
        self
    }

    /// Publishes a disk binding atomically with the new head. Pass `None` to detach.
    #[must_use]
    pub fn with_disk_recipe(mut self, binding: Option<DiskRecipeBinding>) -> Self {
        self.disk_recipe = Some(binding);
        self
    }
}

/// Synchronous session engine. Clones share the same store and host.
#[derive(Clone)]
pub struct Session {
    store: Store,
    host: Arc<dyn SessionHost>,
    budget: SessionBudget,
}

impl Session {
    /// Creates a session using the built-in host for procedural recipes.
    pub fn new(store: impl Into<Store>) -> Self {
        Self {
            store: store.into(),
            host: Arc::new(DefaultSessionHost),
            budget: SessionBudget::default(),
        }
    }

    /// Selects the host's optional import, delivery, and codec capabilities.
    #[must_use]
    pub fn with_host(mut self, host: impl SessionHost + 'static) -> Self {
        self.host = Arc::new(host);
        self
    }

    /// Overrides admission, build, and retention budgets.
    #[must_use]
    pub fn with_budget(mut self, budget: SessionBudget) -> Self {
        self.budget = budget;
        self
    }

    /// Returns the current host-side limits.
    pub fn budget(&self) -> &SessionBudget {
        &self.budget
    }

    /// Returns the synchronized public head of the session.
    pub fn head(&self, control: &SessionControl) -> Result<SessionHead, SessionError> {
        self.store.head(control)
    }

    /// Reads the head and its disk binding from the same store observation.
    pub fn disk_recipe_state(
        &self,
        control: &SessionControl,
    ) -> Result<(SessionHead, Option<DiskRecipeBinding>), SessionError> {
        let maint = self.store.maint(false, control)?;
        let head = maint.commit(false, control)?.read_head()?;
        Ok((head.public, head.disk_recipe))
    }

    /// Reads one checked raw byte slice of a retained artifact in the current store generation.
    ///
    /// Shares store-generation validation, reachability lookup, and chunk-size bounds
    /// (default 256 KiB, valid `1..=4 MiB`) with `query.read_artifact`.
    pub fn read_artifact_chunk(
        &self,
        artifact_id: &str,
        store_instance_id: &str,
        offset: u64,
        max_bytes: Option<usize>,
        control: &SessionControl,
    ) -> Result<crate::ArtifactChunkBytes, SessionError> {
        control.check()?;
        let maint = self.store.maint(false, control)?;
        let head = maint.commit(false, control)?.read_head()?;
        if store_instance_id != head.public.store_instance_id {
            return Err(SessionError::new(
                SessionErrorKind::StoreInstanceMismatch,
                "artifact belongs to a different store generation",
            ));
        }
        let artifacts =
            crate::query::lookup_artifacts(&maint, &head, &[artifact_id.to_owned()], control)?;
        let limit = max_bytes.unwrap_or_else(crate::artifact::default_chunk_limit);
        crate::artifact::chunk_raw(&maint, &artifacts[0], offset, limit)
    }

    /// Verifies reachability and SHA-256 once, retaining up to the session artifact
    /// byte budget in memory for subsequent chunk reads.
    pub fn open_artifact_reader(
        &self,
        artifact_id: &str,
        store_instance_id: &str,
        control: &SessionControl,
    ) -> Result<crate::ArtifactReader, SessionError> {
        self.read_artifact_bytes(
            artifact_id,
            store_instance_id,
            self.budget.max_artifact_bytes,
            control,
        )
        .map(crate::ArtifactReader)
    }

    /// Reads an entire retained artifact in a single reachability check and SHA-256 verification pass.
    ///
    /// Rejects artifacts larger than `max_bytes.min(self.budget.max_artifact_bytes)`.
    pub fn read_artifact_bytes(
        &self,
        artifact_id: &str,
        store_instance_id: &str,
        max_bytes: usize,
        control: &SessionControl,
    ) -> Result<crate::ArtifactChunkBytes, SessionError> {
        control.check()?;
        let maint = self.store.maint(false, control)?;
        let head = maint.commit(false, control)?.read_head()?;
        if store_instance_id != head.public.store_instance_id {
            return Err(SessionError::new(
                SessionErrorKind::StoreInstanceMismatch,
                "artifact belongs to a different store generation",
            ));
        }
        let artifacts =
            crate::query::lookup_artifacts(&maint, &head, &[artifact_id.to_owned()], control)?;
        let bound = max_bytes.min(self.budget.max_artifact_bytes);
        crate::artifact::read_all_raw(&maint, &artifacts[0], bound)
    }

    /// Size-checks a JSON request, then dispatches it through the session engine.
    pub fn execute_json(
        &self,
        json: &str,
        control: &SessionControl,
    ) -> Result<SessionReceipt, SessionError> {
        if json.len() > self.budget.max_request_bytes {
            return Err(request_limit());
        }
        self.execute(serde_json::from_str(json).map_err(invalid)?, control)
    }

    /// Executes a session request, with compare-and-swap and replay for every mutation.
    pub fn execute(
        &self,
        request: SessionRequest,
        control: &SessionControl,
    ) -> Result<SessionReceipt, SessionError> {
        self.execute_inner(request, control, false)
    }

    /// Evaluates a request under shared maintenance protection without publishing changes.
    ///
    /// Works on read-only stores and checks real materialization destinations without creating
    /// files or directories. Generated artifact handles describe planned outputs and cannot be
    /// read from the store unless they were also produced by a publishing request.
    /// An idempotent replay returns the original receipt, including its committed status.
    pub fn dry_run_execute(
        &self,
        request: SessionRequest,
        control: &SessionControl,
    ) -> Result<SessionReceipt, SessionError> {
        self.execute_inner(request, control, true)
    }

    /// Resolves an edit's operations from the revision used by its transaction.
    ///
    /// `resolve_ops` replaces `request.ops`. It receives the captured baseline revision, or
    /// `None` for an empty state. When a request ID already exists, it receives the original
    /// baseline so the resolved operations can be checked against the stored intent. The
    /// request's literal expected head and other fields are preserved.
    ///
    /// Resolve operations deterministically from the supplied revision and caller arguments.
    /// The resolver runs under a shared maintenance lock and may be called again if a
    /// concurrent request commits with the same ID. It must avoid re-entering the store.
    /// `dry_run` uses the publication rules of [`Self::dry_run_execute`].
    pub fn execute_edit_with_baseline(
        &self,
        request: EditRequest,
        control: &SessionControl,
        dry_run: bool,
        resolve_ops: impl Fn(Option<&RecipeRevision>) -> Result<Vec<EditOp>, SessionError>,
    ) -> Result<SessionReceipt, SessionError> {
        let policy = request.import_policy.clone();
        self.execute_edit_with_baseline_plan(request, control, dry_run, |revision| {
            Ok(BaselineEditPlan::new(
                resolve_ops(revision)?,
                policy.clone(),
            ))
        })
    }

    /// Resolves both operations and import policy against the revision used by the edit.
    ///
    /// The resolver replaces `request.ops` and `request.import_policy`. For an indexed
    /// request, it receives the original baseline, including when a concurrent request
    /// wins. Resolve the plan deterministically from the supplied revision and caller
    /// arguments. The resolver runs under shared maintenance protection and must avoid
    /// re-entering the store. `dry_run` follows [`Self::dry_run_execute`].
    pub fn execute_edit_with_baseline_plan<'a>(
        &self,
        request: EditRequest,
        control: &SessionControl,
        dry_run: bool,
        resolve_plan: impl Fn(Option<&RecipeRevision>) -> Result<BaselineEditPlan<'a>, SessionError>,
    ) -> Result<SessionReceipt, SessionError> {
        self.mutate(
            SessionRequest::Edit(request),
            Some(&resolve_plan),
            control,
            dry_run,
            None,
        )
    }

    /// Executes a batch of `write_module` operations through an authorized native workspace.
    /// The host must authorize the canonical entry directory before calling this method.
    /// The entry must match any existing disk binding. If the store has no binding,
    /// a verified repair binds the entry at publication.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn execute_module_edit(
        &self,
        request: EditRequest,
        authorized_entry: &Path,
        control: &SessionControl,
    ) -> Result<SessionReceipt, SessionError> {
        if request.ops.is_empty()
            || !request
                .ops
                .iter()
                .all(|op| matches!(op, EditOp::WriteModule { .. }))
        {
            return Err(invalid("batch write_module operations together"));
        }
        self.mutate(
            SessionRequest::Edit(request),
            None,
            control,
            false,
            Some(authorized_entry),
        )
    }

    /// Delivers host-generated bytes using the same input protection as retained artifacts.
    ///
    /// Supply every source revision used by the host, for example both sides of a rendered
    /// comparison, preferably pinned to their commit IDs. The shared maintenance lock protects
    /// the selected immutable revisions until publication completes.
    pub fn materialize_generated(
        &self,
        revisions: &[RevisionTarget],
        spec: &MaterializeSpec,
        files: &[(String, baozi_core::SharedBytes)],
        control: &SessionControl,
    ) -> Result<MaterializationReport, SessionError> {
        self.authorize_write(control)?;
        if files.is_empty() || revisions.is_empty() {
            return Err(invalid(
                "delivery requires outputs and their source revisions",
            ));
        }
        if files.len() > self.budget.max_artifacts
            || files
                .iter()
                .try_fold(self.budget.max_artifact_bytes, |remaining, (_, bytes)| {
                    remaining.checked_sub(bytes.len())
                })
                .is_none()
        {
            return Err(SessionError::new(
                SessionErrorKind::BudgetExceeded,
                "generated output budget exceeded",
            ));
        }
        let maint = self.store.maint(false, control)?;
        let head = maint.commit(false, control)?.read_head()?;
        let mut inputs = InputProtection::default();
        for target in revisions {
            control.check()?;
            let selected = history::find_revision(&maint, &head, target)?;
            if let Some((_, protection)) =
                history::read_commit_revision(&maint, selected.record.as_ref())?
            {
                inputs.merge(protection);
            }
        }
        let scope = DeliveryScope {
            session_dir: self.store.root(),
            inputs: &inputs,
            control,
        };
        let observed = materialize::observe_generated(&scope, spec, files)?;
        materialize::deliver_generated(
            &scope,
            spec,
            files,
            &observed,
            head.public.commit_seq,
            || Ok(()),
        )
    }

    fn execute_inner(
        &self,
        request: SessionRequest,
        control: &SessionControl,
        dry_run: bool,
    ) -> Result<SessionReceipt, SessionError> {
        if request.mutation().is_some() {
            return self.mutate(request, None, control, dry_run, None);
        }
        if !dry_run && matches!(&request, SessionRequest::Build(build) if build.persist_outputs()) {
            self.authorize_write(control)?;
        }
        control.check()?;
        let maint = self.store.maint(false, control)?;
        let head = maint.commit(false, control)?.read_head()?;
        let evaluation = Evaluation {
            store: &maint,
            head: &head,
            host: &*self.host,
            budget: &self.budget,
            control,
            dry_run,
        };
        match request {
            SessionRequest::History(history) => history::query(&maint, &head, history),
            SessionRequest::Query(query) => evaluation.query(query),
            SessionRequest::Build(build) => evaluation.build(build, self.store.root()),
            SessionRequest::Edit(_) => unreachable!("edit is a mutation"),
        }
    }

    fn intent_digest(&self, request: &SessionRequest) -> Result<String, SessionError> {
        let mut bytes = BoundedBytes::new(self.budget.max_request_bytes);
        serde_json::to_writer(&mut bytes, request).map_err(|error| {
            match error.io_error_kind() {
                Some(std::io::ErrorKind::FileTooLarge | std::io::ErrorKind::OutOfMemory) => {
                    request_limit()
                }
                _ => invalid(error),
            }
        })?;
        history::request_digest(
            request,
            bytes.into_vec(),
            self.budget.model.max_recipe_bytes,
        )
    }

    /// Sweeps temporary and unreachable objects under exclusive maintenance and commit locks.
    pub fn gc(&self, control: &SessionControl) -> Result<GcReport, SessionError> {
        self.authorize_write(control)?;
        let maint = self.store.maint(true, control)?;
        let guard = maint.commit(true, control)?;
        history::gc(&maint, &guard.read_head()?, control)
    }

    /// Validates reachable state and optionally recreates it under a new store instance ID.
    pub fn recover(
        &self,
        recreate: bool,
        control: &SessionControl,
    ) -> Result<RecoveryReport, SessionError> {
        self.authorize_write(control)?;
        history::recover(&self.store, recreate, control)
    }

    fn authorize_write(&self, control: &SessionControl) -> Result<(), SessionError> {
        if control.read_only || self.store.is_read_only() {
            return Err(SessionError::new(
                SessionErrorKind::ReadOnly,
                "session is read-only",
            ));
        }
        Ok(())
    }
}

impl SessionRequest {
    fn mutation(&self) -> Option<(&str, &ExpectedHead)> {
        match self {
            Self::Edit(edit) => Some((&edit.request_id, &edit.expected_head)),
            Self::History(history) => history.mutation(),
            _ => None,
        }
    }
}

fn request_limit() -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        "request byte budget exceeded",
    )
}
