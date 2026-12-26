use std::collections::{BTreeMap, BTreeSet};

use baozi::ImportLimits;
use baozi::session::{
    ArtifactRole, AssetIngest, BaoziSessionHost, MemoryStore, Session, SessionBudget,
    SessionControl, SessionError, SessionErrorKind, SessionRequest, registry::parse_tool,
};
use js_sys::{Array, Uint8Array};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use wasm_bindgen::prelude::*;

use crate::decode_options;
use crate::error::{Failure, encode};
use crate::model::{MAX_SAFE_INTEGER, bounded_limit};
use crate::scene::{InputBytes, bundle_path, copy_input};

const MAX_CHUNK_BYTES: usize = 4_194_304;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct SessionOptions {
    max_request_bytes: Option<usize>,
    max_asset_files: Option<usize>,
    max_asset_bytes: Option<usize>,
    max_asset_file_bytes: Option<usize>,
}

/// Owns an in-memory modeling session, including its history and retained artifacts.
#[wasm_bindgen]
pub struct WasmSession {
    session: Session,
    max_asset_file_bytes: usize,
}

#[wasm_bindgen]
impl WasmSession {
    /// Creates a session with a host-generated 64-character lowercase hex store ID.
    #[wasm_bindgen(constructor)]
    pub fn new(instance_id: String, options: JsValue) -> Result<WasmSession, JsValue> {
        let options: SessionOptions = decode_options(options)?;
        let mut budget = SessionBudget::default();
        budget.max_request_bytes = bounded_limit(
            "maxRequestBytes",
            options.max_request_bytes,
            budget.max_request_bytes,
        )?;
        budget.max_asset_files = bounded_limit(
            "maxAssetFiles",
            options.max_asset_files,
            budget.max_asset_files,
        )?;
        budget.max_asset_bytes = bounded_limit(
            "maxAssetBytes",
            options.max_asset_bytes,
            budget.max_asset_bytes,
        )?;
        let max_asset_file_bytes = bounded_limit(
            "maxAssetFileBytes",
            options.max_asset_file_bytes,
            budget
                .max_asset_bytes
                .min(ImportLimits::default().max_file_bytes as usize),
        )?;
        let store = MemoryStore::with_instance_id(instance_id).map_err(session_failure)?;
        let session = Session::new(store)
            .with_host(BaoziSessionHost)
            .with_budget(budget);
        Ok(Self {
            session,
            max_asset_file_bytes,
        })
    }

    /// Applies edit arguments supplied as raw JSON and returns a receipt as JSON.
    pub fn edit(&mut self, request_json: &str) -> Result<String, JsValue> {
        self.execute(self.parse("edit", request_json)?)
    }

    /// Executes history arguments supplied as raw JSON and returns a receipt as JSON.
    pub fn history(&mut self, request_json: &str) -> Result<String, JsValue> {
        self.execute(self.parse("history", request_json)?)
    }

    /// Executes query arguments supplied as raw JSON and returns a receipt as JSON.
    pub fn query(&self, request_json: &str) -> Result<String, JsValue> {
        self.execute(self.parse("query", request_json)?)
    }

    /// Executes build arguments supplied as raw JSON and returns a receipt as JSON.
    pub fn build(&mut self, request_json: &str) -> Result<String, JsValue> {
        self.execute(self.parse("build", request_json)?)
    }

    /// Applies an atomic edit with assets provided as parallel paths and byte arrays.
    #[wasm_bindgen(js_name = editWithAssets)]
    pub fn edit_with_assets(
        &mut self,
        request_json: &str,
        paths: Array,
        payloads: Array,
    ) -> Result<String, JsValue> {
        let SessionRequest::Edit(mut request) = self.parse("edit", request_json)? else {
            unreachable!("the edit parser returns edit requests");
        };
        if request.ops.is_empty() {
            return Err(invalid("editWithAssets requires at least one operation").into());
        }
        let mut ingest = request
            .asset_ingest
            .take()
            .unwrap_or_else(AssetIngest::default);
        if ingest.asset_root.is_some() || !ingest.files.is_empty() {
            return Err(invalid("supply asset files through paths and payloads only").into());
        }
        ingest.files = self.copy_assets(paths, payloads)?;
        request.asset_ingest = Some(ingest);
        self.execute(SessionRequest::Edit(request))
    }

    /// Reads raw bytes from an artifact handle retained in the specified store generation.
    #[wasm_bindgen(js_name = readArtifactChunk)]
    pub fn read_artifact_chunk(
        &self,
        artifact_id: &str,
        store_instance_id: &str,
        offset: Option<f64>,
        max_bytes: Option<f64>,
    ) -> Result<JsValue, JsValue> {
        let offset = safe_integer("offset", offset.unwrap_or(0.0), 0, MAX_SAFE_INTEGER)?;
        let max_bytes = max_bytes
            .map(|value| safe_integer("maxBytes", value, 1, MAX_CHUNK_BYTES as u64))
            .transpose()?
            .map(|value| value as usize);
        let chunk = self
            .session
            .read_artifact_chunk(
                artifact_id,
                store_instance_id,
                offset,
                max_bytes,
                &SessionControl::default(),
            )
            .map_err(session_failure)?;
        encode(&ArtifactChunk {
            bytes: Uint8Array::from(chunk.bytes.as_slice()),
            filename: chunk.filename,
            role: chunk.role,
            offset: chunk.offset,
            total_bytes: chunk.total_bytes,
            eof: chunk.eof,
            sha256: chunk.sha256,
        })
    }
}

impl WasmSession {
    fn parse(&self, tool: &str, json: &str) -> Result<SessionRequest, Failure> {
        let limit = self.session.budget().max_request_bytes;
        if json.len() > limit {
            return Err(over_budget(format!("request exceeds {limit} UTF-8 bytes")));
        }
        let arguments: &RawValue =
            serde_json::from_str(json).map_err(|error| invalid(error.to_string()))?;
        parse_tool(tool, arguments).map_err(session_failure)
    }

    fn execute(&self, request: SessionRequest) -> Result<String, JsValue> {
        let receipt = self
            .session
            .execute(request, &SessionControl::default())
            .map_err(session_failure)?;
        Ok(serde_json::to_string(&receipt).map_err(|error| {
            Failure::new("internal", "binding.serialization", error.to_string())
        })?)
    }

    fn copy_assets(
        &self,
        paths: Array,
        payloads: Array,
    ) -> Result<BTreeMap<String, Vec<u8>>, Failure> {
        let budget = self.session.budget();
        let count = paths.length();
        if count != payloads.length() || count == 0 {
            return Err(invalid(
                "asset paths and payloads must have the same nonzero count",
            ));
        }
        if count as usize > budget.max_asset_files {
            return Err(over_budget(format!(
                "asset count exceeds {}",
                budget.max_asset_files
            )));
        }
        let paths = crate::checked_paths(&paths, count, budget.max_request_bytes as u64, || {
            over_budget("asset paths exceed the UTF-8 byte limit")
        })?;
        let mut seen = BTreeSet::new();
        for path in &paths {
            let normalized = bundle_path(path).map_err(|error| invalid(error.message()))?;
            if normalized.as_str() != path
                || normalized.is_uri()
                || path.contains(['\\', ':', '\0'])
                || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            {
                return Err(invalid(format!(
                    "expected a normalized relative asset file path, got {path:?}"
                )));
            }
            if !seen.insert(path) {
                return Err(invalid(format!("duplicate asset path {path:?}")));
            }
        }

        let mut validated = Vec::with_capacity(paths.len());
        let mut remaining = budget.max_asset_bytes;
        for (index, path) in paths.iter().enumerate() {
            let payload = payloads
                .get(index as u32)
                .dyn_into::<Uint8Array>()
                .map_err(|_| invalid(format!("expected Uint8Array for asset {path:?}")))?;
            let length = payload.byte_len();
            if length > self.max_asset_file_bytes {
                return Err(over_budget(format!(
                    "asset {path:?} exceeds {} bytes",
                    self.max_asset_file_bytes
                )));
            }
            remaining = remaining.checked_sub(length).ok_or_else(|| {
                over_budget(format!(
                    "total asset bytes exceed {}",
                    budget.max_asset_bytes
                ))
            })?;
            validated.push((payload, length));
        }
        paths
            .into_iter()
            .zip(validated)
            .map(|(path, (payload, length))| Ok((path, copy_input(&payload, length)?)))
            .collect()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArtifactChunk {
    #[serde(with = "serde_wasm_bindgen::preserve")]
    bytes: Uint8Array,
    filename: String,
    role: ArtifactRole,
    offset: u64,
    total_bytes: u64,
    eof: bool,
    sha256: String,
}

fn safe_integer(name: &str, value: f64, min: u64, max: u64) -> Result<u64, Failure> {
    if !(min as f64..=max as f64).contains(&value) || value.fract() != 0.0 {
        return Err(invalid(format!(
            "{name} must be a safe integer in {min}..={max}"
        )));
    }
    Ok(value as u64)
}

fn invalid(message: impl Into<String>) -> Failure {
    Failure::new("session", SessionErrorKind::InvalidRequest.code(), message)
}

fn over_budget(message: impl Into<String>) -> Failure {
    Failure::new("session", SessionErrorKind::BudgetExceeded.code(), message)
}

fn session_failure(error: SessionError) -> Failure {
    Failure::new("session", error.code(), error.message)
}
