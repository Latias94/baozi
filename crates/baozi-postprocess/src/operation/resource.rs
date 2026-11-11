use std::fmt;

use baozi_operation::{
    FiniteStoreFacts, StoreDimensionKey, StoreDimensionSemanticId, StoreDimensionSnapshot,
    StoreKeyDomain,
};

use super::runtime::{RuntimeDimension, dimension_semantic};

/// Bounded resource facts owned independently of the invocation and its local runtime.
///
/// Frozen scalar facts remain usable after the original runtime and source are released.
/// Finite terminal evidence also retains its original domain to resolve runtime keys.
pub struct PostProcessResourceEvidence {
    counters: [u64; 11],
    domain: Option<StoreKeyDomain>,
}

impl PostProcessResourceEvidence {
    /// Identifies the semantic vocabulary used by the action counters and budgets.
    pub const fn work_action_contract(&self) -> &'static str {
        super::runtime::WORK_ACTION_CONTRACT
    }

    pub(crate) fn from_facts(facts: FiniteStoreFacts) -> Self {
        let counters = Self::project(&facts);
        Self {
            counters,
            domain: Some(facts.into_domain()),
        }
    }

    /// Returns the full stable identity for a key from this evidence's original domain.
    /// Preparation-only evidence and foreign runtime keys resolve to `None`.
    pub fn resolve_dimension(&self, key: StoreDimensionKey) -> Option<StoreDimensionSemanticId> {
        self.domain.as_ref()?.resolve_dimension(key)
    }

    fn project(facts: &FiniteStoreFacts) -> [u64; 11] {
        let dimension = |kind| -> StoreDimensionSnapshot {
            facts
                .dimension_by_semantic(dimension_semantic(kind))
                .expect("the frozen direct-operation dimension catalog is complete")
        };
        let header = facts.header();
        let work = dimension(RuntimeDimension::Work);
        let terminal = dimension(RuntimeDimension::FailureTerminalWork);
        [
            header.current_live_bytes(),
            header.peak_live_bytes(),
            header.active_reservations(),
            work.attempted() + terminal.attempted(),
            work.consumed() + terminal.consumed(),
            dimension(RuntimeDimension::ScratchBytes).peak_live_bytes(),
            dimension(RuntimeDimension::SceneOutput).committed_canonical_output(),
            header.current_administrative_bytes(),
            header.peak_administrative_bytes(),
            dimension(RuntimeDimension::OutcomeEvidence).published_outcome_evidence(),
            dimension(RuntimeDimension::TerminalEvidenceRecords).published_outcome_evidence(),
        ]
    }

    pub(crate) fn preparation(attempted: u64, consumed: u64, peak_staging: u64) -> Self {
        Self {
            counters: [
                0,
                peak_staging,
                0,
                attempted,
                consumed,
                peak_staging,
                0,
                0,
                0,
                0,
                0,
            ],
            domain: None,
        }
    }

    /// The preparation scratch was destroyed before canonical execution began.
    pub(crate) fn prepend_preparation(&mut self, prefix: &Self) {
        self.counters[1] = self.counters[1].max(prefix.counters[1]);
        self.counters[3] = self.counters[3]
            .checked_add(prefix.counters[3])
            .expect("the joint attempted budget was admitted before work");
        self.counters[4] = self.counters[4]
            .checked_add(prefix.counters[4])
            .expect("completed work cannot exceed admitted attempted work");
        self.counters[5] = self.counters[5].max(prefix.counters[5]);
    }

    fn counter_values(&self) -> [u64; 11] {
        self.counters
    }

    /// Returns operation-live bytes at the terminal boundary.
    pub fn current_live_bytes(&self) -> u64 {
        self.counters[0]
    }

    /// Returns the invocation's operation-live high-water mark.
    pub fn peak_live_bytes(&self) -> u64 {
        self.counters[1]
    }

    /// Returns live linear reservations at the terminal boundary.
    pub fn active_reservations(&self) -> u64 {
        self.counters[2]
    }

    /// Returns representable attempted semantic actions, including denied admission and
    /// protected terminal work. Delegated core/share actions retain their defined units.
    pub fn attempted_work_actions(&self) -> u64 {
        self.counters[3]
    }

    /// Returns normally returned semantic actions, including semantic-error returns and
    /// protected terminal work. It does not count successful normal tuples or control credits.
    pub fn consumed_work_actions(&self) -> u64 {
        self.counters[4]
    }

    /// Returns the temporary staging capacity high-water mark.
    pub fn peak_staging_bytes(&self) -> u64 {
        self.counters[5]
    }

    /// Returns the number of committed Scene outputs: one for a changed success, otherwise zero.
    pub fn committed_scene_outputs(&self) -> u64 {
        self.counters[6]
    }

    /// Returns retained ledger evidence capacity at the terminal boundary.
    pub fn current_administrative_bytes(&self) -> u64 {
        self.counters[7]
    }

    /// Returns the ledger evidence capacity high-water mark.
    pub fn peak_administrative_bytes(&self) -> u64 {
        self.counters[8]
    }

    /// Returns the number of published domain evidence members, including retained remaps.
    ///
    /// This terminal total counts the actual retained evidence graph, independently of its byte
    /// capacity. Terminal ledger records and fallback envelopes are counted separately.
    pub fn published_outcome_evidence_members(&self) -> u64 {
        self.counters[9]
    }

    /// Returns the number of published terminal ledger records and fallback envelopes.
    pub fn published_terminal_evidence_records(&self) -> u64 {
        self.counters[10]
    }
}

impl fmt::Debug for PostProcessResourceEvidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PostProcessResourceEvidence")
            .field("work_action_contract", &self.work_action_contract())
            .field("counters", &self.counter_values())
            .finish_non_exhaustive()
    }
}

impl PartialEq for PostProcessResourceEvidence {
    fn eq(&self, other: &Self) -> bool {
        self.counter_values() == other.counter_values()
    }
}

impl Eq for PostProcessResourceEvidence {}
