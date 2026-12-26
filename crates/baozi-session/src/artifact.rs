use std::collections::BTreeSet;

use baozi_core::SharedBytes;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};

use crate::error::{corrupt, invalid};
use crate::materialize::protection::InputProtection;
use crate::store::{Maintenance, ObjectKind, sha256_hex, valid_id};
use crate::{SessionBudget, SessionError, SessionErrorKind};

/// Why a file was produced by a session request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ArtifactRole {
    /// Primary output from an exporter.
    Export,
    /// Companion file required by an export.
    Sidecar,
    /// A rendered PNG preview.
    Preview,
    /// A visual comparison image.
    VisualDiff,
    /// Recipe checkout.
    Recipe,
    /// Asset lock exported with a recipe checkout.
    AssetLock,
}

impl ArtifactRole {
    fn tag(self) -> &'static str {
        match self {
            Self::Export => "export",
            Self::Sidecar => "sidecar",
            Self::Preview => "preview",
            Self::VisualDiff => "visual_diff",
            Self::Recipe => "recipe",
            Self::AssetLock => "asset_lock",
        }
    }
}

/// A durable reference to a content-addressed output in one store generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionArtifactRef {
    /// Generation in which this handle was issued.
    pub store_instance_id: String,
    /// Handle identity for this role, filename, payload, and generation.
    pub artifact_id: String,
    /// CAS object ID of the payload.
    pub object_id: String,
    /// File's role in the request.
    pub role: ArtifactRole,
    /// Logical relative filename assigned by the build.
    pub filename: String,
    /// Total payload bytes.
    pub byte_len: u64,
    /// SHA-256 of the unframed payload.
    pub sha256: String,
    /// Recipe revisions whose inputs must be protected when delivering this artifact.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_revisions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) input_protection: Option<String>,
}

impl SessionArtifactRef {
    fn identity(&self) -> String {
        let mut key = b"baozi-session-artifact-ref-v1\0".to_vec();
        for field in [
            self.store_instance_id.as_str(),
            self.object_id.as_str(),
            self.role.tag(),
            self.filename.as_str(),
        ] {
            key.extend_from_slice(&(field.len() as u64).to_le_bytes());
            key.extend_from_slice(field.as_bytes());
        }
        for revision in &self.source_revisions {
            key.extend_from_slice(&(revision.len() as u64).to_le_bytes());
            key.extend_from_slice(revision.as_bytes());
        }
        if let Some(protection) = &self.input_protection {
            key.extend_from_slice(b"inputs\0");
            key.extend_from_slice(protection.as_bytes());
        }
        sha256_hex(&key)
    }

    pub(crate) fn rotate(&mut self, instance_id: &str) {
        self.store_instance_id = instance_id.to_owned();
        self.artifact_id = self.identity();
    }

    pub(crate) fn validate_handle(&self, instance_id: &str) -> Result<(), SessionError> {
        if self.store_instance_id != instance_id
            || !valid_id(&self.object_id)
            || !valid_id(&self.sha256)
            || self.source_revisions.iter().any(|id| !valid_id(id))
            || self.source_revisions.windows(2).any(|ids| ids[0] >= ids[1])
            || self
                .input_protection
                .as_deref()
                .is_some_and(|id| !valid_id(id))
            || self.artifact_id != self.identity()
            || check_filename(&self.filename).is_err()
        {
            return Err(corrupt("invalid artifact reference"));
        }
        Ok(())
    }

    pub(crate) fn verify_input_protection(
        &self,
        store: &Maintenance<'_>,
        objects: &mut BTreeSet<String>,
    ) -> Result<(), SessionError> {
        if let Some(id) = &self.input_protection
            && objects.insert(id.clone())
        {
            store.read_json::<InputProtection>(ObjectKind::InputProtection, id)?;
        }
        Ok(())
    }
}

/// A base64-encoded slice of an artifact's bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactChunk {
    /// Byte position of this chunk.
    pub offset: u64,
    /// Full payload size.
    pub total_bytes: u64,
    /// Whether the response reached the end of the artifact.
    pub eof: bool,
    /// SHA-256 of the full unframed payload.
    pub sha256: String,
    /// RFC 4648 base64-encoded chunk bytes.
    pub data_base64: String,
}

/// Raw unencoded slice of a retained artifact's bytes, sharing validation with [`ArtifactChunk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactChunkBytes {
    /// Relative artifact filename recorded on the handle.
    pub filename: String,
    /// Artifact role (`export`, `preview`, `recipe`, and so on).
    pub role: ArtifactRole,
    /// Byte position of this chunk.
    pub offset: u64,
    /// Full payload size.
    pub total_bytes: u64,
    /// Whether the response reached the end of the artifact.
    pub eof: bool,
    /// SHA-256 of the full unframed payload.
    pub sha256: String,
    /// Raw chunk bytes.
    pub bytes: Vec<u8>,
}

pub(crate) const MAX_CHUNK_BYTES: usize = 4 * 1024 * 1024;

pub(crate) const fn default_chunk_limit() -> usize {
    256 * 1024
}

pub(crate) fn chunk_raw(
    store: &Maintenance<'_>,
    artifact: &SessionArtifactRef,
    offset: u64,
    limit: usize,
) -> Result<ArtifactChunkBytes, SessionError> {
    validate_chunk(offset, limit, artifact.byte_len)?;
    let bytes = store.artifact_chunk(
        &artifact.object_id,
        artifact.byte_len,
        &artifact.sha256,
        offset,
        limit,
    )?;
    Ok(ArtifactChunkBytes {
        filename: artifact.filename.clone(),
        role: artifact.role,
        offset,
        total_bytes: artifact.byte_len,
        eof: offset + bytes.len() as u64 == artifact.byte_len,
        sha256: artifact.sha256.clone(),
        bytes,
    })
}

pub(crate) fn read_all_raw(
    store: &Maintenance<'_>,
    artifact: &SessionArtifactRef,
    max_bytes: usize,
) -> Result<ArtifactChunkBytes, SessionError> {
    if artifact.byte_len > max_bytes as u64 {
        return Err(SessionError::new(
            crate::SessionErrorKind::BudgetExceeded,
            "artifact exceeds the requested read byte limit",
        ));
    }
    let limit = usize::try_from(artifact.byte_len).map_err(|_| {
        SessionError::new(
            crate::SessionErrorKind::BudgetExceeded,
            "artifact exceeds addressable memory",
        )
    })?;
    let bytes = store.artifact_chunk(
        &artifact.object_id,
        artifact.byte_len,
        &artifact.sha256,
        0,
        limit,
    )?;
    Ok(ArtifactChunkBytes {
        filename: artifact.filename.clone(),
        role: artifact.role,
        offset: 0,
        total_bytes: artifact.byte_len,
        eof: true,
        sha256: artifact.sha256.clone(),
        bytes,
    })
}

pub(crate) fn chunk(
    store: &Maintenance<'_>,
    artifact: &SessionArtifactRef,
    offset: u64,
    limit: usize,
) -> Result<ArtifactChunk, SessionError> {
    let raw = chunk_raw(store, artifact, offset, limit)?;
    Ok(ArtifactChunk {
        offset: raw.offset,
        total_bytes: raw.total_bytes,
        eof: raw.eof,
        sha256: raw.sha256,
        data_base64: STANDARD.encode(&raw.bytes),
    })
}

fn validate_chunk(offset: u64, limit: usize, total: u64) -> Result<(), SessionError> {
    if limit == 0 || limit > MAX_CHUNK_BYTES || offset > total {
        return Err(invalid(
            "artifact offset or chunk limit is outside its valid range",
        ));
    }
    Ok(())
}

/// An immutable artifact snapshot verified at open time. It holds no store locks and
/// remains readable after pin eviction, garbage collection or generation rotation.
pub struct ArtifactReader(pub(crate) ArtifactChunkBytes);

impl ArtifactReader {
    /// Reads a bounded slice with the same offset and size rules as [`crate::Session::read_artifact_chunk`].
    pub fn read_chunk(
        &self,
        offset: u64,
        max_bytes: Option<usize>,
    ) -> Result<ArtifactChunkBytes, SessionError> {
        let limit = max_bytes.unwrap_or_else(default_chunk_limit);
        let snapshot = &self.0;
        validate_chunk(offset, limit, snapshot.total_bytes)?;
        let start = offset as usize;
        let end = start.saturating_add(limit).min(snapshot.bytes.len());
        Ok(ArtifactChunkBytes {
            filename: snapshot.filename.clone(),
            role: snapshot.role,
            offset,
            total_bytes: snapshot.total_bytes,
            eof: end == snapshot.bytes.len(),
            sha256: snapshot.sha256.clone(),
            bytes: snapshot.bytes[start..end].to_vec(),
        })
    }
}

pub(crate) fn check_filename(name: &str) -> Result<(), SessionError> {
    if name.len() > 1024
        || name.contains(['\\', ':', '\0'])
        || name.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(invalid(format!(
            "invalid relative artifact filename {name:?}"
        )));
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct StagedArtifacts {
    outputs: Vec<(ArtifactRole, String, SharedBytes)>,
    bytes: usize,
    paths: BTreeSet<String>,
    sources: BTreeSet<String>,
}

impl StagedArtifacts {
    pub(crate) fn remaining_bytes(&self, budget: &SessionBudget) -> usize {
        budget.max_artifact_bytes - self.bytes
    }

    pub(crate) fn add_source_revision(&mut self, revision: &str) {
        self.sources.insert(revision.to_owned());
    }

    pub(crate) fn push(
        &mut self,
        budget: &SessionBudget,
        role: ArtifactRole,
        filename: String,
        bytes: Vec<u8>,
    ) -> Result<(), SessionError> {
        check_filename(&filename)?;
        if self.paths.contains(&filename) {
            // Multiple encoders can reference the same companion asset. Publish it once.
            if role == ArtifactRole::Sidecar
                && self.outputs.iter().any(|(existing_role, path, data)| {
                    *existing_role == role && path == &filename && data.as_ref() == bytes.as_slice()
                })
            {
                return Ok(());
            }
            return Err(invalid(format!("multiple outputs target {filename:?}")));
        }
        let total = self.bytes.checked_add(bytes.len());
        if self.outputs.len() >= budget.max_artifacts
            || total.is_none_or(|size| size > budget.max_artifact_bytes)
        {
            return Err(SessionError::new(
                SessionErrorKind::BudgetExceeded,
                "generated output budget exceeded",
            ));
        }
        self.paths.insert(filename.clone());
        self.bytes = total.expect("output budget checked");
        self.outputs.push((role, filename, bytes.into()));
        Ok(())
    }

    pub(crate) fn stage(
        &self,
        store: &Maintenance<'_>,
        instance_id: &str,
        inputs: &InputProtection,
        dry_run: bool,
    ) -> Result<Vec<SessionArtifactRef>, SessionError> {
        if self.outputs.is_empty() {
            return Ok(Vec::new());
        }
        let input_protection = if dry_run {
            let bytes = serde_json::to_vec(inputs).map_err(invalid)?;
            crate::store::object_id(ObjectKind::InputProtection, &bytes)
        } else {
            store.put_json(ObjectKind::InputProtection, inputs)?
        };
        self.outputs
            .iter()
            .map(|(role, filename, bytes)| {
                let object_id = if dry_run {
                    crate::store::object_id(ObjectKind::Artifact, bytes)
                } else {
                    store.put_object(ObjectKind::Artifact, bytes)?
                };
                let mut artifact = SessionArtifactRef {
                    store_instance_id: instance_id.into(),
                    artifact_id: String::new(),
                    object_id,
                    role: *role,
                    filename: filename.clone(),
                    byte_len: bytes.len() as u64,
                    sha256: sha256_hex(bytes),
                    source_revisions: self.sources.iter().cloned().collect(),
                    input_protection: Some(input_protection.clone()),
                };
                artifact.artifact_id = artifact.identity();
                Ok(artifact)
            })
            .collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.outputs.len()
    }

    pub(crate) fn materialize_files(&self) -> Vec<(String, SharedBytes)> {
        self.outputs
            .iter()
            .map(|(_, name, bytes)| (name.clone(), bytes.clone()))
            .collect()
    }
}
