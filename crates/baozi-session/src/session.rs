use std::sync::Arc;

use crate::audit::Evaluation;
use crate::error::invalid;
use crate::history;
use crate::{
    DefaultSessionHost, GcReport, RecoveryReport, SessionBudget, SessionControl, SessionError,
    SessionErrorKind, SessionHead, SessionHost, SessionReceipt, SessionRequest, Store,
};

mod transaction;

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
        let mutation = match &request {
            SessionRequest::Edit(edit) => Some((edit.request_id.as_str(), &edit.expected_head)),
            SessionRequest::History(request) => request.mutation(),
            _ => None,
        };
        if mutation.is_some()
            || matches!(&request, SessionRequest::Build(build) if build.persist_outputs())
        {
            self.authorize_write(control)?;
        }
        control.check()?;
        if let Some((request_id, expected)) = mutation {
            history::check_request_id(request_id)?;
            let mut bytes = IntentBuffer {
                bytes: Vec::new(),
                limit: self.budget.max_request_bytes,
            };
            serde_json::to_writer(&mut bytes, &request).map_err(|error| {
                if error.io_error_kind() == Some(std::io::ErrorKind::FileTooLarge) {
                    request_limit()
                } else {
                    invalid(error)
                }
            })?;
            let digest = history::request_digest(&request, &bytes.bytes);
            return self.mutate(&request, request_id, expected, digest, control);
        }
        let maint = self.store.maint(false, control)?;
        let head = maint.commit(false, control)?.read_head()?;
        let evaluation = Evaluation {
            store: &maint,
            head: &head,
            host: &*self.host,
            budget: &self.budget,
            control,
        };
        match request {
            SessionRequest::History(history) => history::query(&maint, &head, history),
            SessionRequest::Query(query) => evaluation.query(query),
            SessionRequest::Build(build) => evaluation.build(build, self.store.root()),
            SessionRequest::Edit(_) => unreachable!("edit is a mutation"),
        }
    }

    /// Sweeps temporary and unreachable objects under exclusive maintenance and commit locks.
    pub fn gc(&self, control: &SessionControl) -> Result<GcReport, SessionError> {
        self.authorize_write(control)?;
        let maint = self.store.maint(true, control)?;
        let guard = maint.commit(true, control)?;
        history::gc(&maint, &guard.read_head()?)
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

fn request_limit() -> SessionError {
    SessionError::new(
        SessionErrorKind::BudgetExceeded,
        "request byte budget exceeded",
    )
}

struct IntentBuffer {
    bytes: Vec<u8>,
    limit: usize,
}

impl std::io::Write for IntentBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
