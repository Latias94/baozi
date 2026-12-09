use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::invalid;
use crate::store::valid_id;
use crate::{AssetIngest, DeliverySpec, EditOp, ImportPolicyRecord, MaterializeSpec, SessionError};

mod outputs;
mod render_query;
mod verify;

pub use outputs::*;
pub use render_query::*;
pub use verify::*;

/// One of the four synchronous session tools.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
#[non_exhaustive]
pub enum SessionRequest {
    /// Apply an ordered batch as one transaction.
    Edit(EditRequest),
    /// Inspect or change the history and named checkpoints.
    History(HistoryRequest),
    /// Read and inspect session contents.
    Query(QueryKind),
    /// Build recipe deliverables or materialize existing artifacts.
    Build(BuildRequest),
}

/// A request accepted by [`crate::Session::execute`].
pub type Request = SessionRequest;

/// Public projection of the committed state, suitable for a compare-and-swap baseline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionHead {
    /// Identity of this generation of the store.
    pub store_instance_id: String,
    /// Monotonic count of published commits, including history-only updates.
    pub commit_seq: u64,
    /// Current recipe revision object ID, or `None` for an empty session.
    pub recipe_rev: Option<String>,
    /// Current commit object ID, or `None` at genesis.
    pub head_commit: Option<String>,
}

impl SessionHead {
    /// Captures this generation, sequence and revision for a subsequent mutation.
    pub fn expected(&self) -> ExpectedHead {
        ExpectedHead::Exact {
            store_instance_id: self.store_instance_id.clone(),
            commit_seq: self.commit_seq,
            recipe_rev: self.recipe_rev.clone(),
        }
    }
}

/// Concurrency precondition for a mutation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum ExpectedHead {
    /// Require an exact generation, sequence, and content revision.
    Exact {
        /// Expected store generation.
        store_instance_id: String,
        /// Expected published sequence.
        commit_seq: u64,
        /// Expected revision, including an empty session at any sequence.
        #[serde(deserialize_with = "Deserialize::deserialize")]
        recipe_rev: Option<String>,
    },
    /// Take a fresh baseline for this request and require it to remain current until commit.
    ForceLatest,
}

impl FromStr for ExpectedHead {
    type Err = SessionError;

    fn from_str(spec: &str) -> Result<Self, Self::Err> {
        let mut parts = spec.split(':');
        let store_instance_id = parts.next().filter(|id| valid_id(id));
        let commit_seq = parts.next().and_then(|seq| seq.parse::<u64>().ok());
        let (Some(store_instance_id), Some(commit_seq)) = (store_instance_id, commit_seq) else {
            return Err(invalid(
                "expected <store-instance-id>:<commit-seq>:<recipe-rev|none>",
            ));
        };
        let recipe_rev = match parts.next() {
            Some("none") => None,
            Some(id) if valid_id(id) && commit_seq > 0 => Some(id.into()),
            None if commit_seq == 0 => None,
            _ => return Err(invalid("invalid recipe revision in expected head")),
        };
        if parts.next().is_some() {
            return Err(invalid("extra expected-head component"));
        }
        Ok(Self::Exact {
            store_instance_id: store_instance_id.into(),
            commit_seq,
            recipe_rev,
        })
    }
}

/// Atomic batch and optional verification and delivery plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditRequest {
    /// Caller-selected idempotency key.
    pub request_id: String,
    /// Concurrency precondition for this edit.
    pub expected_head: ExpectedHead,
    /// Operations applied in authoring order.
    pub ops: Vec<EditOp>,
    /// Explicit authorized asset ingest, always refreshed and verified when supplied.
    #[serde(default)]
    pub asset_ingest: Option<AssetIngest>,
    /// Import policy override, otherwise inherited from the current recipe revision.
    #[serde(default)]
    pub import_policy: Option<ImportPolicyRecord>,
    /// Audit options and acceptance thresholds for this commit.
    #[serde(default)]
    pub verify: VerifySpec,
    /// Additional outputs to prepare and verify before publishing the transaction.
    #[serde(default)]
    pub outputs: BuildOutputs,
    /// External delivery requested once the transaction is committed.
    #[serde(default)]
    pub materialize: Option<MaterializeSpec>,
    /// Optional message stored in the commit and its durable receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl EditRequest {
    /// Creates an edit with the default verification and no requested outputs.
    pub fn new(
        request_id: impl Into<String>,
        expected_head: ExpectedHead,
        ops: Vec<EditOp>,
    ) -> Self {
        Self {
            request_id: request_id.into(),
            expected_head,
            ops,
            asset_ingest: None,
            import_policy: None,
            verify: VerifySpec::default(),
            outputs: BuildOutputs::default(),
            materialize: None,
            message: None,
        }
    }
}

/// A recipe or history position within the current store generation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum RevisionTarget {
    /// Use the head captured at the start of this request.
    #[default]
    Head,
    /// Empty state before any commits.
    Genesis,
    /// Select a reachable commit by its object ID.
    Commit(String),
    /// Resolve a named checkpoint in the captured head.
    Checkpoint(String),
}

/// History operations available through [`SessionRequest::History`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum HistoryRequest {
    /// Return the current head and undo availability.
    Status {},
    /// Read a bounded page of physical commits, newest first.
    Log {
        /// Exclusive upper sequence bound for a subsequent page.
        #[serde(default)]
        before: Option<u64>,
        /// Number of rows to return, up to 1024.
        #[serde(default = "default_log_limit")]
        limit: usize,
    },
    /// Record a named checkpoint of the current content.
    CheckpointCreate {
        /// Caller-selected idempotency key.
        request_id: String,
        /// Concurrency precondition for this checkpoint.
        expected_head: ExpectedHead,
        /// Checkpoint name.
        name: String,
        /// Optional description stored with the checkpoint.
        #[serde(default)]
        note: Option<String>,
        /// Atomically replace an existing checkpoint of the same name.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        overwrite: bool,
    },
    /// List current named checkpoints.
    CheckpointList {},
    /// Remove a named checkpoint.
    CheckpointDelete {
        /// Caller-selected idempotency key.
        request_id: String,
        /// Concurrency precondition for this checkpoint removal.
        expected_head: ExpectedHead,
        /// Name to remove.
        name: String,
    },
    /// Restore the next state on the logical undo chain.
    Undo {
        /// Caller-selected idempotency key.
        request_id: String,
        /// Concurrency precondition for this undo.
        expected_head: ExpectedHead,
        /// Optional message stored with the undo commit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// Restore the state immediately before the most recent undo.
    Redo {
        /// Caller-selected idempotency key.
        request_id: String,
        /// Concurrency precondition for this redo.
        expected_head: ExpectedHead,
        /// Optional message stored with the restoration commit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// Restore a reachable state as a new commit.
    Rollback {
        /// Caller-selected idempotency key.
        request_id: String,
        /// Concurrency precondition for this rollback.
        expected_head: ExpectedHead,
        /// Reachable commit, named checkpoint, or genesis to restore.
        target: RevisionTarget,
        /// Optional message stored with the rollback commit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
}

impl HistoryRequest {
    pub(crate) fn mutation(&self) -> Option<(&str, &ExpectedHead)> {
        match self {
            Self::Status {} | Self::Log { .. } | Self::CheckpointList {} => None,
            Self::Undo {
                request_id,
                expected_head,
                ..
            }
            | Self::Redo {
                request_id,
                expected_head,
                ..
            }
            | Self::Rollback {
                request_id,
                expected_head,
                ..
            }
            | Self::CheckpointCreate {
                request_id,
                expected_head,
                ..
            }
            | Self::CheckpointDelete {
                request_id,
                expected_head,
                ..
            } => Some((request_id, expected_head)),
        }
    }
}

fn default_log_limit() -> usize {
    32
}

/// Read operations available through [`SessionRequest::Query`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum QueryKind {
    /// Read the operation registry, with an optional exact name filter.
    Describe {
        /// Exact registry name to describe, or all operations when absent.
        #[serde(default, alias = "topic")]
        op: Option<String>,
    },
    /// Summarize a committed recipe and its asset lock.
    #[serde(alias = "status")]
    Summary {
        /// Recipe revision to summarize.
        #[serde(default)]
        revision: RevisionTarget,
    },
    /// Inspect authored definitions, placements, parameters, and dependencies.
    Inspect {
        /// Recipe revision to inspect.
        #[serde(default)]
        revision: RevisionTarget,
        /// If given, return the definition with this exact name.
        #[serde(default)]
        def: Option<String>,
    },
    /// Compile and audit a committed recipe without publishing outputs.
    #[serde(alias = "validate")]
    Lint {
        /// Recipe revision to inspect.
        #[serde(default)]
        revision: RevisionTarget,
        /// Audit options and acceptance thresholds.
        #[serde(default)]
        verify: VerifySpec,
        /// Delivery conditioning to audit.
        #[serde(default)]
        delivery: DeliverySpec,
    },
    /// Compare two committed recipe revisions.
    Diff {
        /// Baseline commit or checkpoint.
        against: RevisionTarget,
        /// Candidate revision, defaulting to the current head.
        #[serde(default)]
        revision: RevisionTarget,
    },
    /// Read a bounded chunk of one retained artifact.
    ReadArtifact {
        /// Store generation attached to the artifact handle.
        store_instance_id: String,
        /// Handle returned in a commit or standalone build receipt.
        artifact_id: String,
        /// Byte position at which to start reading.
        #[serde(default)]
        offset: u64,
        /// Maximum number of payload bytes, up to 4 MiB.
        #[serde(default = "crate::artifact::default_chunk_limit")]
        max_bytes: usize,
    },
    /// Render a diagnostic preview of a revision without creating a commit.
    Render(RenderQuery),
}

/// Query request body.
pub type QueryRequest = QueryKind;

impl<'de> Deserialize<'de> for SessionRequest {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, Visitor};
        use serde_json::value::RawValue;

        struct RequestVisitor;
        impl<'de> Visitor<'de> for RequestVisitor {
            type Value = SessionRequest;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a session operation object containing a tool name")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                // Buffer only JSON fragments so edit operations retain their source lexemes.
                let mut fields = std::collections::BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, Box<RawValue>>()? {
                    if fields.insert(key.clone(), value).is_some() {
                        return Err(M::Error::custom(format!("duplicate request field {key:?}")));
                    }
                }
                let tool = fields
                    .remove("tool")
                    .ok_or_else(|| M::Error::missing_field("tool"))?;
                let name: String = serde_json::from_str(tool.get()).map_err(M::Error::custom)?;
                let args = serde_json::to_string(&fields).map_err(M::Error::custom)?;
                decode_tool(&name, &args).map_err(M::Error::custom)
            }
        }
        deserializer.deserialize_map(RequestVisitor)
    }
}

pub(crate) fn decode_tool(name: &str, args: &str) -> Result<SessionRequest, SessionError> {
    match name {
        "edit" => serde_json::from_str(args).map(SessionRequest::Edit),
        "history" => serde_json::from_str(args).map(SessionRequest::History),
        "query" => serde_json::from_str(args).map(SessionRequest::Query),
        "build" => {
            let request: BuildRequest = serde_json::from_str(args).map_err(invalid)?;
            request.validate_shape()?;
            return Ok(SessionRequest::Build(request));
        }
        _ => return Err(invalid(format!("unknown session tool {name:?}"))),
    }
    .map_err(invalid)
}
