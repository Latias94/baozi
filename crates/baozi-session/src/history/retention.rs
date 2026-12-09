use std::{collections::BTreeMap, fmt::Write};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

use crate::error::{corrupt, invalid};
use crate::store::{Maintenance, ObjectKind, valid_id};
use crate::{
    EditOp, ExpectedHead, SessionBudget, SessionError, SessionErrorKind, SessionHead,
    SessionReceipt, SessionRequest,
};

use super::HeadManifest;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReceiptIndex {
    pub(crate) store_instance_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    binding: Option<ReceiptIndexBinding>,
    pub(crate) entries: BTreeMap<String, ReceiptIndexEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReceiptIndexBinding {
    commit_seq: u64,
    commit_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReceiptIndexEntry {
    pub(crate) request_digest: String,
    pub(crate) commit_seq: u64,
    pub(crate) commit_id: String,
    pub(crate) receipt_object: Option<String>,
}

impl ReceiptIndex {
    pub(super) fn empty(head: &SessionHead) -> Self {
        let mut index = Self {
            store_instance_id: head.store_instance_id.clone(),
            binding: None,
            entries: BTreeMap::new(),
        };
        index.bind(head);
        index
    }

    pub(crate) fn bind(&mut self, head: &SessionHead) {
        self.binding = Some(ReceiptIndexBinding {
            commit_seq: head.commit_seq,
            commit_id: head.head_commit.clone(),
        });
    }

    pub(crate) fn load(store: &Maintenance<'_>, head: &HeadManifest) -> Result<Self, SessionError> {
        let public = &head.public;
        let index = match &head.receipt_index_object {
            Some(object) => store.read_json::<Self>(ObjectKind::ReceiptIndex, object)?,
            None if public.commit_seq == 0 && public.head_commit.is_none() => {
                return Ok(Self::empty(public));
            }
            None => return Err(corrupt("non-genesis HEAD has no receipt index")),
        };
        if index.store_instance_id != public.store_instance_id {
            return Err(corrupt(
                "receipt index belongs to a different store generation",
            ));
        }
        if !index.matches_head(store, public)? {
            return Err(corrupt("receipt index does not identify the current HEAD"));
        }
        Ok(index)
    }

    fn matches_head(
        &self,
        store: &Maintenance<'_>,
        head: &SessionHead,
    ) -> Result<bool, SessionError> {
        if head.commit_seq == 0 && !self.entries.is_empty() {
            return Ok(false);
        }
        if let Some(binding) = &self.binding {
            return Ok(
                binding.commit_seq == head.commit_seq && binding.commit_id == head.head_commit
            );
        }
        // Legacy indexes prove freshness only through an entry for the current tip.
        // A nonempty history with no such evidence cannot be distinguished from a stale index.
        let mut newest: Option<&ReceiptIndexEntry> = None;
        for entry in self.entries.values() {
            store.check_cancelled()?;
            if newest.is_none_or(|previous| entry.commit_seq > previous.commit_seq) {
                newest = Some(entry);
            }
        }
        Ok(match newest {
            Some(entry) => {
                entry.commit_seq == head.commit_seq
                    && head.head_commit.as_ref() == Some(&entry.commit_id)
            }
            None => head.commit_seq == 0 && head.head_commit.is_none(),
        })
    }

    pub(crate) fn replay(
        &self,
        store: &Maintenance<'_>,
        head: &SessionHead,
        request_id: &str,
        digest: &str,
    ) -> Result<Option<SessionReceipt>, SessionError> {
        let Some(entry) = self.entries.get(request_id) else {
            return Ok(None);
        };
        if entry.request_digest != digest {
            return Err(SessionError::new(
                SessionErrorKind::IdempotencyConflict,
                "request_id already identifies a different intent",
            ));
        }
        let Some(object) = &entry.receipt_object else {
            let mut err = SessionError::new(
                SessionErrorKind::IdempotencyExpired,
                "the original request committed and its receipt has expired",
            );
            err.original_commit_seq = Some(entry.commit_seq);
            err.original_commit_id = Some(entry.commit_id.clone());
            return Err(err);
        };
        let mut receipt = entry.read_receipt(store, head, object)?;
        receipt.replayed = true;
        receipt.current_head = (receipt.head != *head).then(|| head.clone());
        Ok(Some(receipt))
    }

    pub(crate) fn insert(
        &mut self,
        request_id: String,
        request_digest: String,
        receipt: &SessionReceipt,
        store: &Maintenance<'_>,
        budget: &SessionBudget,
    ) -> Result<(), SessionError> {
        let commit_id = receipt
            .head
            .head_commit
            .clone()
            .expect("receipt issued after commit preparation");
        let receipt_object = if budget.max_retained_receipts > 0 {
            Some(store.put_json(ObjectKind::Receipt, receipt)?)
        } else {
            None
        };
        self.entries.insert(
            request_id,
            ReceiptIndexEntry {
                request_digest,
                commit_seq: receipt.head.commit_seq,
                commit_id,
                receipt_object,
            },
        );
        let mut by_seq: Vec<_> = self.entries.iter_mut().collect();
        by_seq.sort_unstable_by_key(|(_, entry)| entry.commit_seq);
        let retained = by_seq
            .iter()
            .filter(|(_, entry)| entry.receipt_object.is_some())
            .count();
        let mut demote = retained.saturating_sub(budget.max_retained_receipts);
        for (_, entry) in &mut by_seq {
            if demote > 0 && entry.receipt_object.take().is_some() {
                demote -= 1;
            }
        }
        let dead = by_seq
            .iter()
            .filter(|(_, entry)| entry.receipt_object.is_none())
            .count();
        let expired_ids: Vec<_> = by_seq
            .into_iter()
            .filter(|(_, entry)| entry.receipt_object.is_none())
            .take(dead.saturating_sub(budget.max_idempotency_tombstones))
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired_ids {
            self.entries.remove(&id);
        }
        Ok(())
    }
}

impl ReceiptIndexEntry {
    pub(crate) fn read_receipt(
        &self,
        store: &Maintenance<'_>,
        current: &SessionHead,
        id: &str,
    ) -> Result<SessionReceipt, SessionError> {
        let receipt: SessionReceipt = store.read_json(ObjectKind::Receipt, id)?;
        if !receipt.committed
            || receipt.replayed
            || receipt.materialization.is_some()
            || receipt.current_head.is_some()
            || receipt.head.store_instance_id != current.store_instance_id
            || receipt.head.commit_seq != self.commit_seq
            || receipt.head.head_commit.as_deref() != Some(self.commit_id.as_str())
            || receipt.head.commit_seq > current.commit_seq
        {
            return Err(corrupt("receipt disagrees with its index entry"));
        }
        Ok(receipt)
    }
}

pub(crate) fn check_expected(
    expected: &ExpectedHead,
    actual: &SessionHead,
) -> Result<(), SessionError> {
    if let ExpectedHead::Exact {
        store_instance_id,
        recipe_rev,
        ..
    } = expected
    {
        if !valid_id(store_instance_id) || recipe_rev.as_ref().is_some_and(|id| !valid_id(id)) {
            return Err(invalid("malformed exact expected head"));
        }
        if *store_instance_id != actual.store_instance_id {
            return Err(SessionError::new(
                SessionErrorKind::StoreInstanceMismatch,
                "expected head belongs to a different store generation",
            ));
        }
        if *expected != actual.expected() {
            return Err(head_conflict(actual));
        }
    }
    Ok(())
}

pub(crate) fn head_conflict(actual: &SessionHead) -> SessionError {
    SessionError::new(
        SessionErrorKind::HeadConflict,
        format!("HEAD changed to sequence {}", actual.commit_seq),
    )
}

pub(crate) fn check_request_id(request_id: &str) -> Result<(), SessionError> {
    if request_id.is_empty() || request_id.len() > 256 || request_id.contains('\0') {
        return Err(invalid(
            "request_id must contain 1–256 bytes and exclude NUL",
        ));
    }
    Ok(())
}

pub(crate) fn request_digest(
    request: &SessionRequest,
    mut bytes: Vec<u8>,
    max_recipe_bytes: usize,
) -> Result<String, SessionError> {
    if let SessionRequest::Edit(edit) = request {
        if edit.ops.iter().any(EditOp::has_bzi_payload) {
            bytes = normalize_bzi_leaves(&bytes, &edit.ops, max_recipe_bytes)?;
        }
        if let Some(role) = edit.verify.contact_config.legacy_role_name() {
            normalize_role_filter(&mut bytes, role)?;
        }
    }
    let mut hash = Sha256::new();
    hash.update(b"baozi-req-intent-v1\0");
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
    if let SessionRequest::Edit(request) = request {
        for op in &request.ops {
            op.intent(&mut hash);
        }
    }
    let mut hex = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(hex, "{byte:02x}").expect("writing to String cannot fail");
    }
    Ok(hex)
}

fn normalize_role_filter(bytes: &mut Vec<u8>, role: &str) -> Result<(), SessionError> {
    #[derive(Deserialize)]
    struct Frame<'a> {
        #[serde(borrow)]
        verify: Verify<'a>,
    }

    #[derive(Deserialize)]
    struct Verify<'a> {
        #[serde(borrow)]
        contact_config: Contact<'a>,
    }

    #[derive(Deserialize)]
    struct Contact<'a> {
        #[serde(borrow)]
        role_filter: &'a RawValue,
    }

    let frame: Frame<'_> = serde_json::from_slice(bytes).map_err(invalid)?;
    let raw = frame.verify.contact_config.role_filter.get();
    let start = raw.as_ptr().addr() - bytes.as_ptr().addr();
    let end = start + raw.len();
    // The fixed PascalCase spelling is the original v1 digest representation.
    bytes.splice(start + 1..end - 1, role.bytes());
    Ok(())
}

fn normalize_bzi_leaves(
    bytes: &[u8],
    ops: &[EditOp],
    max_recipe_bytes: usize,
) -> Result<Vec<u8>, SessionError> {
    #[derive(Deserialize)]
    struct Frame<'a> {
        #[serde(borrow)]
        ops: Vec<RecipeLeaf<'a>>,
    }

    #[derive(Deserialize)]
    struct RecipeLeaf<'a> {
        #[serde(borrow)]
        recipe: Option<&'a RawValue>,
    }

    // Use borrowed lexemes from the serialized frame so all bytes outside each
    // BZI leaf, including JSON recipes in the same batch, retain their identity.
    let frame: Frame<'_> = serde_json::from_slice(bytes).map_err(invalid)?;
    let mut normalized = Vec::new();
    let mut cursor = 0;
    for (leaf, op) in frame.ops.into_iter().zip(ops) {
        if op.has_bzi_payload() {
            let raw = leaf.recipe.expect("serialized replacement has a recipe");
            let start = raw.get().as_ptr().addr() - bytes.as_ptr().addr();
            let decoded = crate::edit::decode_bzi_source(raw, max_recipe_bytes)?;
            normalized.extend_from_slice(&bytes[cursor..start]);
            serde_json::to_writer(&mut normalized, &decoded).map_err(invalid)?;
            cursor = start + raw.get().len();
        }
    }
    normalized.extend_from_slice(&bytes[cursor..]);
    Ok(normalized)
}
