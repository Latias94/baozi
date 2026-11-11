use std::fmt;

use baozi_operation::{
    LedgerSnapshot, StoreDimensionKey, StoreDimensionSemanticId, StoreKeyDomain, StorePhaseKey,
};

use baozi_operation::__retained_store_integration::authority::RetainedStorage;

use super::runtime::RuntimeKeys;

/// Bounded resource facts owned independently of the invocation and its local runtime.
///
/// Frozen scalar facts remain usable after the original runtime and source are released.
/// Direct terminal observations retain the original domain to resolve runtime keys.
pub struct PostProcessResourceEvidence {
    counters: [u64; 10],
    domain: Option<StoreKeyDomain>,
}

impl PostProcessResourceEvidence {
    /// Identifies the semantic vocabulary used by the action counters and budgets.
    pub const fn work_action_contract(&self) -> &'static str {
        super::runtime::WORK_ACTION_CONTRACT
    }

    pub(crate) fn from_snapshot(
        snapshot: RetainedStorage<LedgerSnapshot<StorePhaseKey, StoreDimensionKey>>,
        domain: StoreKeyDomain,
        keys: RuntimeKeys,
        scene_outputs: u64,
        evidence_members: u64,
    ) -> Self {
        let facts = snapshot.as_ref();
        let work = facts
            .dimension(keys.work)
            .expect("the original work role exists");
        let scratch = facts
            .dimension(keys.scratch)
            .expect("the original scratch role exists");
        let counters = [
            facts.current_live_bytes(),
            facts.peak_live_bytes(),
            facts.active_reservations(),
            work.attempted(),
            work.consumed(),
            scratch.peak_live_bytes(),
            scene_outputs,
            facts.current_administrative_bytes(),
            facts.peak_administrative_bytes(),
            evidence_members,
        ];
        // These are terminal-boundary observations. Release the actual snapshot backing now;
        // its copied scalars never claim ownership of the original allocation.
        drop(snapshot);
        Self {
            counters,
            domain: Some(domain),
        }
    }

    /// Returns the full stable identity for a key from this evidence's original domain.
    /// Preparation-only evidence and foreign runtime keys resolve to `None`.
    pub fn resolve_dimension(&self, key: StoreDimensionKey) -> Option<StoreDimensionSemanticId> {
        self.domain.as_ref()?.resolve_dimension(key)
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

    fn counter_values(&self) -> [u64; 10] {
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

    /// Returns attempted real actions, including denied admission and delegated Core/share work.
    pub fn attempted_work_actions(&self) -> u64 {
        self.counters[3]
    }

    /// Returns normally returned real actions, including semantic-error returns.
    /// It does not count successful normal tuples or control credits.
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

    /// Returns ledger evidence capacity at terminal capture, before its backing was released.
    pub fn current_administrative_bytes(&self) -> u64 {
        self.counters[7]
    }

    /// Returns the ledger evidence capacity high-water mark.
    pub fn peak_administrative_bytes(&self) -> u64 {
        self.counters[8]
    }

    /// Returns retained typed evidence buffers: target rows, corner origins and face offsets.
    /// Empty buffers and inline Space facts contribute zero.
    pub fn published_outcome_evidence_members(&self) -> u64 {
        self.counters[9]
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
