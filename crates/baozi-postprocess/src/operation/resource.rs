use std::fmt;

use baozi_operation::{ControlCause, LedgerSnapshot};

use baozi_operation::__retained_store_integration::authority::RetainedStorage;

use super::PostProcessDimension;

/// Bounded resource facts owned independently of the invocation and its local runtime.
///
/// Frozen scalar facts remain usable after the original runtime and source are released.
#[derive(PartialEq, Eq)]
pub struct PostProcessResourceEvidence {
    peak_live_bytes: u64,
    peak_staging_bytes: u64,
    attempted_work_actions: u64,
    consumed_work_actions: u64,
    terminal_control_cause: Option<ControlCause>,
}

impl PostProcessResourceEvidence {
    /// Identifies the semantic vocabulary used by the action counters and budgets.
    pub const fn work_action_contract(&self) -> &'static str {
        super::runtime::WORK_ACTION_CONTRACT
    }

    pub(crate) fn from_snapshot(
        snapshot: RetainedStorage<LedgerSnapshot>,
        terminal_control_cause: Option<ControlCause>,
    ) -> Self {
        let facts = snapshot.as_ref();
        let work = facts
            .dimension(PostProcessDimension::Work as usize)
            .expect("the original work role exists");
        let scratch = facts
            .dimension(PostProcessDimension::ScratchBytes as usize)
            .expect("the original scratch role exists");
        let resources = Self {
            peak_live_bytes: facts.peak_live_bytes(),
            peak_staging_bytes: scratch.peak_live_bytes(),
            attempted_work_actions: work.attempted(),
            consumed_work_actions: work.consumed(),
            terminal_control_cause,
        };
        // Release the snapshot backing after copying the invocation's work and peak facts.
        drop(snapshot);
        resources
    }

    pub(crate) fn preparation(attempted: u64, consumed: u64, peak_staging: u64) -> Self {
        Self {
            peak_live_bytes: peak_staging,
            peak_staging_bytes: peak_staging,
            attempted_work_actions: attempted,
            consumed_work_actions: consumed,
            terminal_control_cause: None,
        }
    }

    /// The preparation scratch was destroyed before canonical execution began.
    pub(crate) fn prepend_preparation(&mut self, prefix: &Self) {
        self.peak_live_bytes = self.peak_live_bytes.max(prefix.peak_live_bytes);
        self.attempted_work_actions = self
            .attempted_work_actions
            .checked_add(prefix.attempted_work_actions)
            .expect("the joint attempted budget was admitted before work");
        self.consumed_work_actions = self
            .consumed_work_actions
            .checked_add(prefix.consumed_work_actions)
            .expect("completed work cannot exceed admitted attempted work");
        self.peak_staging_bytes = self.peak_staging_bytes.max(prefix.peak_staging_bytes);
    }

    /// Returns the invocation's operation-live high-water mark.
    pub fn peak_live_bytes(&self) -> u64 {
        self.peak_live_bytes
    }

    /// Returns attempted real actions, including denied admission and delegated Core work.
    pub fn attempted_work_actions(&self) -> u64 {
        self.attempted_work_actions
    }

    /// Returns normally returned real actions, including semantic-error returns.
    /// It does not count successful normal tuples or control credits.
    pub fn consumed_work_actions(&self) -> u64 {
        self.consumed_work_actions
    }

    /// Returns the temporary staging capacity high-water mark.
    pub fn peak_staging_bytes(&self) -> u64 {
        self.peak_staging_bytes
    }

    /// Returns control observed during terminal completion, including a late supplemental cause.
    /// An earlier trusted runtime failure remains the operation's primary rejection.
    pub const fn terminal_control_cause(&self) -> Option<&ControlCause> {
        self.terminal_control_cause.as_ref()
    }
}

impl fmt::Debug for PostProcessResourceEvidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PostProcessResourceEvidence")
            .field("work_action_contract", &self.work_action_contract())
            .field("peak_live_bytes", &self.peak_live_bytes)
            .field("peak_staging_bytes", &self.peak_staging_bytes)
            .field("attempted_work_actions", &self.attempted_work_actions)
            .field("consumed_work_actions", &self.consumed_work_actions)
            .field("terminal_control_cause", &self.terminal_control_cause)
            .finish_non_exhaustive()
    }
}
