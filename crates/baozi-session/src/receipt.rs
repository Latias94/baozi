use serde::{Deserialize, Serialize};

use crate::{
    ArtifactChunk, ChangedParts, DeltaMode, Finding, GateFailure, MaterializationReport,
    SessionArtifactRef, SessionHead,
};

/// Outcome of any session tool. Durable receipts have no reference to the receipt index.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionReceipt {
    /// Whether this request committed a new head.
    pub committed: bool,
    /// Whether this response was read from a prior commit's receipt.
    pub replayed: bool,
    /// Observed or published head for the original operation.
    pub head: SessionHead,
    /// Exact baseline selected for this mutation, if any.
    pub baseline_head: Option<SessionHead>,
    /// A more recent head observed when replaying the original receipt.
    pub current_head: Option<SessionHead>,
    /// Post-visibility durability failure, if the store could not confirm directory sync.
    pub durability_warning: Option<String>,
    /// Typed changes to recipe state.
    pub changed_parts: Option<ChangedParts>,
    /// Build identity of the compiled recipe and assets, including export options for clip selection.
    pub build_key: Option<String>,
    /// Identity of the verification configuration and host capabilities.
    pub audit_profile_key: Option<String>,
    /// Recipe revision against which the findings were collected.
    pub audited_recipe_rev: Option<String>,
    /// Whether the available findings cover the full audit.
    pub finding_set_complete: bool,
    /// Whether findings are a complete delta, partial observations, or a full listing.
    pub delta_mode: DeltaMode,
    /// Added findings, or current findings when an exact delta is unavailable.
    pub new_findings: Vec<Finding>,
    /// Findings whose classification or evidence changed without changing identity.
    pub changed_findings: Vec<Finding>,
    /// Count of resolved baseline findings when an exact delta is available.
    pub resolved_count: usize,
    /// Every known blocking verification condition, including preexisting ones.
    pub gate_failures: Vec<GateFailure>,
    /// Stable code when a single BZI source diagnostic rejected the request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Output handles for a build, edit, or explicit materialization.
    pub artifacts: Vec<SessionArtifactRef>,
    /// Live delivery outcome, present only when this call attempted materialization.
    pub materialization: Option<MaterializationReport>,
    /// Chunk returned by an artifact read.
    pub artifact_chunk: Option<ArtifactChunk>,
    /// Transient PNG bytes from a render query, omitted from serialized receipts.
    #[serde(skip)]
    pub preview_png: Option<Vec<u8>>,
    /// Operation-specific structured result, when available.
    pub data: serde_json::Value,
}

impl SessionReceipt {
    pub(crate) fn new(head: SessionHead) -> Self {
        Self {
            committed: false,
            replayed: false,
            head,
            baseline_head: None,
            current_head: None,
            durability_warning: None,
            changed_parts: None,
            build_key: None,
            audit_profile_key: None,
            audited_recipe_rev: None,
            finding_set_complete: false,
            delta_mode: DeltaMode::Full,
            new_findings: Vec::new(),
            changed_findings: Vec::new(),
            resolved_count: 0,
            gate_failures: Vec::new(),
            code: None,
            artifacts: Vec::new(),
            materialization: None,
            artifact_chunk: None,
            preview_png: None,
            data: serde_json::Value::Null,
        }
    }

    /// Returns whether verification blocked the requested work.
    pub fn rejected(&self) -> bool {
        !self.gate_failures.is_empty()
    }
}
