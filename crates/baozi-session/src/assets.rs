//! Session-owned external asset snapshots and their persistent lock records.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::fmt;
use std::marker::PhantomData;
use std::path::PathBuf;

use baozi_core::{CancellationToken, SharedBytes};
use baozi_import::{
    AssetObservation, Diagnostic, ImageLoadPolicy, ImportError, ImportErrorKind, ImportLimits,
    ImportMode, ImportOptions, IoError, Severity,
};
use baozi_model::external::{ExternalAssetRequest, ExternalAssetResolver, ResolvedExternalAsset};
use baozi_model::recipe::{NodeDef, compute_build_key};
use baozi_model::{ModelError, ModelErrorKind, ModelLedger, Recipe};
use serde::de::{Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::store::{self, Maintenance, ObjectKind};
use crate::{
    HostImport, SessionBudget, SessionControl, SessionError, SessionErrorKind as Kind, SessionHost,
};

mod snapshot;
use snapshot::{AssetName, Capture, Files, Quota, ScopeIo};

/// Explicit source for a fresh asset snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetIngest {
    /// Native directory under the host's authorized asset root. Relative paths use the host cwd.
    /// Mutually exclusive with inline files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_root: Option<PathBuf>,
    /// Inline assets keyed by name, with contents encoded as JSON byte arrays.
    #[serde(
        default,
        deserialize_with = "unique_asset_map",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub files: BTreeMap<String, Vec<u8>>,
    /// Expected scoped import lock, checked against a fresh snapshot after import.
    /// Its native root prefix is a path-protection hint and may differ from this source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_asset_lock: Option<AssetLockManifest>,
}

/// Image handling for locked imports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportImageLoadPolicy {
    /// Load embedded and referenced images so the lock covers their inputs.
    #[default]
    Load,
}

/// Import settings persisted with a recipe revision.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ImportPolicyRecord {
    /// Treat recoverable import problems as errors.
    pub strict: bool,
    /// Persisted image loading behavior.
    pub image_load_policy: ImportImageLoadPolicy,
    /// Additional format IDs the host must support.
    pub required_formats: Vec<String>,
}

/// External dependencies grouped by the recipe's exact logical reference.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetLockManifest {
    /// Scoped import locks, including those for unplaced definitions.
    #[serde(deserialize_with = "unique_asset_map")]
    pub assets: BTreeMap<String, LockedAsset>,
    /// Selected native subdirectory, relative to the host grant, for input path protection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorized_root_prefix: Option<String>,
}

impl AssetLockManifest {
    /// Lists referenced CAS asset IDs. Shared objects may occur more than once.
    pub fn object_ids(&self) -> impl Iterator<Item = &str> {
        self.assets.values().flat_map(|asset| {
            asset
                .files
                .values()
                .filter_map(|file| file.object_id.as_deref())
        })
    }

    /// Lists normalized relative dependency paths, including missing entries.
    /// The same path may occur in multiple scopes.
    pub fn relative_paths(&self) -> impl Iterator<Item = &str> {
        self.assets
            .values()
            .flat_map(|asset| asset.files.keys().map(String::as_str))
    }

    /// Lists protected file paths relative to the host grant used for native ingest.
    /// Invalid or unnormalized names are omitted.
    pub fn authorized_root_paths(&self) -> impl Iterator<Item = PathBuf> + '_ {
        let prefix = self.authorized_root_prefix.as_deref();
        let valid_prefix = prefix.is_none_or(AssetName::is_normalized);
        let root = PathBuf::from(prefix.unwrap_or_default());
        self.relative_paths()
            .filter(move |path| valid_prefix && AssetName::is_normalized(path))
            .map(move |path| root.join(path))
    }

    /// Lists the primary format IDs selected by the locked imports.
    pub fn format_ids(&self) -> impl Iterator<Item = &str> {
        self.assets.values().map(|asset| asset.format_id.as_str())
    }
}

/// Assets visible to a single external import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedAsset {
    /// Format ID selected for the primary file, used to bypass probing on replay.
    pub format_id: String,
    /// Legacy identity of the primary path and its observed model dependencies.
    pub content_digest: String,
    /// Files keyed by normalized relative `AssetPath` spelling.
    #[serde(deserialize_with = "unique_asset_map")]
    pub files: BTreeMap<String, LockedFileEntry>,
}

fn unique_asset_map<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct UniqueMap<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for UniqueMap<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an asset map with distinct keys")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut assets = BTreeMap::new();
            while let Some(name) = map.next_key::<String>()? {
                match assets.entry(name) {
                    Entry::Vacant(entry) => {
                        entry.insert(map.next_value()?);
                    }
                    Entry::Occupied(entry) => {
                        return Err(M::Error::custom(format!(
                            "duplicate asset key {:?}",
                            entry.key()
                        )));
                    }
                }
            }
            Ok(assets)
        }
    }

    deserializer.deserialize_map(UniqueMap(PhantomData))
}

/// Result of accessing a file during an external import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockedFileStatus {
    /// Snapshot bytes were accessible.
    Present,
    /// Snapshot bytes were accessible but decoding failed.
    DecodeFailed,
    /// The snapshot records that the file did not exist.
    Missing,
}

/// File outcome and identities of the same snapshot bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedFileEntry {
    /// Whether the file was accessible and usable.
    pub status: LockedFileStatus,
    /// Snapshot length, absent for a missing file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub byte_len: Option<u64>,
    /// Raw SHA-256, absent for a missing file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Domain-separated CAS object ID, absent for a missing file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_id: Option<String>,
    /// Legacy `kitbash file v1` digest, absent for a missing file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_dep_digest: Option<String>,
}

pub(crate) struct AssetContext<'a> {
    pub(crate) host: &'a dyn SessionHost,
    pub(crate) store: &'a Maintenance<'a>,
    pub(crate) policy: &'a ImportPolicyRecord,
    pub(crate) budget: &'a SessionBudget,
    pub(crate) control: &'a SessionControl,
}

#[derive(Default)]
pub(crate) struct PreparedAssets {
    pub(crate) lock: AssetLockManifest,
    pub(crate) resolver: LockedAssetResolver,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) diagnostics_truncated: bool,
    pub(crate) max_dropped_diagnostic_severity: Option<Severity>,
    pub(crate) input_paths: Vec<PathBuf>,
}

#[derive(Default)]
pub(crate) struct LockedAssetResolver(BTreeMap<String, (ResolvedExternalAsset, usize)>);

impl ExternalAssetResolver for LockedAssetResolver {
    fn resolve(
        &mut self,
        request: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError> {
        let (asset, snapshot_bytes) = self.0.get(&request.logical_ref).ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::ExternalAssetError,
                unpinned(&request.logical_ref).to_string(),
            )
        })?;
        ledger.charge_memory(*snapshot_bytes)?;
        Ok(asset.clone())
    }
}

pub(crate) fn prepare(
    recipe: &Recipe,
    prior: Option<&AssetLockManifest>,
    ingest: Option<&AssetIngest>,
    refresh: bool,
    ctx: &AssetContext<'_>,
) -> Result<PreparedAssets, SessionError> {
    ctx.control.check()?;
    for id in &ctx.policy.required_formats {
        check_format(ctx.host, id)?;
    }
    let refs: BTreeSet<&str> = recipe
        .defs
        .values()
        .filter_map(|def| match def {
            NodeDef::ExternalPart { logical_ref } | NodeDef::ExternalSolid { logical_ref, .. } => {
                Some(logical_ref.as_str())
            }
            _ => None,
        })
        .collect();
    let replay = prior.filter(|_| ingest.is_none() && !refresh);
    let mut assets = PreparedAssets::default();
    let mut quota = Quota::new(ctx.budget);
    if let Some(lock) = replay {
        if let Some(prefix) = &lock.authorized_root_prefix
            && !AssetName::is_normalized(prefix)
        {
            return Err(corrupt_lock(prefix));
        }
        assets
            .lock
            .authorized_root_prefix
            .clone_from(&lock.authorized_root_prefix);
        for reference in refs {
            ctx.control.check()?;
            let locked = lock
                .assets
                .get(reference)
                .ok_or_else(|| unpinned(reference))?;
            check_format(ctx.host, &locked.format_id)?;
            let primary = AssetName::parse(reference)?;
            let files = load_locked(locked, &mut quota, ctx)?;
            let io = ScopeIo::locked(&files, ctx.control);
            import_scope(&mut assets, reference, &primary, &io, Some(locked), ctx)?;
        }
        return Ok(assets);
    }

    if !refs.is_empty() && ingest.is_none() && ctx.control.asset_root.is_none() {
        return Err(unpinned(refs.first().expect("external reference")));
    }
    let expected = ingest.and_then(|source| source.expected_asset_lock.as_ref());
    if !refs.is_empty() || ingest.is_some() {
        if ctx.control.read_only {
            return Err(SessionError::new(
                Kind::ReadOnly,
                "asset ingest requires a writable session",
            ));
        }
        let capture = Capture::new(ingest, ctx.budget, ctx.control)?;
        for reference in refs {
            ctx.control.check()?;
            let primary = AssetName::parse(reference)?;
            let io = ScopeIo::capture(&capture, &mut quota, ctx.control);
            if let Err(error) = import_scope(&mut assets, reference, &primary, &io, None, ctx) {
                if matches!(error.kind, Kind::CompileFailed | Kind::UnsupportedFeature)
                    && let Some(expected) = expected
                    && differs_from(reference, &io.files(), expected, ctx.control)?
                {
                    return Err(mismatch());
                }
                return Err(error);
            }
        }
        verify_expected(&assets.lock, expected)?;
        if !assets.lock.assets.is_empty() {
            assets.lock.authorized_root_prefix =
                capture.authorized_root_prefix().map(str::to_owned);
        }
        assets.input_paths = capture.input_paths();
        capture.persist(ctx)?;
    } else {
        verify_expected(&assets.lock, expected)?;
    }
    Ok(assets)
}

fn verify_expected(
    lock: &AssetLockManifest,
    expected: Option<&AssetLockManifest>,
) -> Result<(), SessionError> {
    if expected.is_some_and(|expected| expected.assets != lock.assets) {
        return Err(mismatch());
    }
    Ok(())
}

fn mismatch() -> SessionError {
    SessionError::new(
        Kind::AssetLockMismatch,
        "fresh asset snapshot differs from expected lock",
    )
}

fn differs_from(
    reference: &str,
    files: &Files,
    expected: &AssetLockManifest,
    control: &SessionControl,
) -> Result<bool, SessionError> {
    let Some(scope) = expected.assets.get(reference) else {
        return Ok(true);
    };
    for (path, bytes) in files {
        let Some(entry) = scope.files.get(path.as_str()) else {
            return Ok(true);
        };
        control.check()?;
        if entry.sha256 != bytes.as_ref().map(|bytes| store::sha256_hex(bytes)) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn check_format(host: &dyn SessionHost, id: &str) -> Result<(), SessionError> {
    if id.is_empty() || !host.supports_import_format(id) {
        return Err(SessionError::new(
            Kind::UnsupportedFeature,
            format!("import format {id:?} is unavailable"),
        ));
    }
    Ok(())
}

fn import_scope(
    prepared: &mut PreparedAssets,
    reference: &str,
    primary: &AssetName,
    io: &ScopeIo<'_>,
    locked: Option<&LockedAsset>,
    ctx: &AssetContext<'_>,
) -> Result<(), SessionError> {
    io.require_primary(primary)?;
    let defaults = ImportLimits::default();
    let model = &ctx.budget.model;
    let limits = defaults
        .with_max_file_bytes(
            defaults
                .max_file_bytes
                .min(ctx.budget.max_asset_bytes as u64),
        )
        .with_max_total_bytes(defaults.max_total_bytes.min(model.max_memory_bytes as u64))
        .with_max_files(defaults.max_files.min(ctx.budget.max_asset_files))
        .with_max_vertices(defaults.max_vertices.min(model.max_vertices))
        .with_max_indices(
            defaults
                .max_indices
                .min(model.max_triangles.saturating_mul(3)),
        )
        .with_max_nodes(defaults.max_nodes.min(model.max_nodes))
        .with_max_depth(defaults.max_depth.min(model.max_depth));
    let mut options = ImportOptions::new()
        .with_mode(if ctx.policy.strict {
            ImportMode::Strict
        } else {
            ImportMode::Lenient
        })
        .with_image_load_policy(match ctx.policy.image_load_policy {
            ImportImageLoadPolicy::Load => ImageLoadPolicy::Load,
        })
        .with_limits(limits)
        .with_cancellation(ctx.control.cancellation.clone());
    if let Some(locked) = locked {
        options = options.with_format_id(&locked.format_id);
    }
    let imported = ctx.host.import_asset(io, primary.path(), &options);
    // Lenient plugins can handle an I/O error and return a scene anyway.
    io.check_refusal()?;
    ctx.control.check()?;
    let report = imported.map_err(|error| import_error(reference, &error))?;
    check_format(ctx.host, &report.format_id)?;
    let files = io.files();
    let scope = build_lock(&report, primary, &files, ctx.control)?;
    if locked.is_some_and(|locked| *locked != scope) {
        return Err(SessionError::new(
            Kind::AssetLockMismatch,
            format!("locked import changed for {reference:?}"),
        ));
    }
    let footprint = files.values().flatten().map(SharedBytes::len).sum();
    prepared.resolver.0.insert(
        reference.into(),
        (
            ResolvedExternalAsset {
                scene: report.scene,
                content_digest: scope.content_digest.clone(),
                logical_ref: primary.path().as_str().to_owned(),
            },
            footprint,
        ),
    );
    prepared.lock.assets.insert(reference.into(), scope);
    prepared.collect_diagnostics(
        report.diagnostics,
        report.diagnostics_truncated,
        report.max_dropped_diagnostic_severity,
        defaults.max_diagnostics,
    );
    Ok(())
}

impl PreparedAssets {
    fn collect_diagnostics(
        &mut self,
        diagnostics: Vec<Diagnostic>,
        truncated: bool,
        max_dropped: Option<Severity>,
        limit: usize,
    ) {
        let retained = (limit - self.diagnostics.len()).min(diagnostics.len());
        let dropped = diagnostics[retained..]
            .iter()
            .map(|row| row.severity)
            .max()
            .max(max_dropped);
        self.diagnostics_truncated |= truncated || dropped.is_some();
        self.max_dropped_diagnostic_severity = self.max_dropped_diagnostic_severity.max(dropped);
        self.diagnostics
            .extend(diagnostics.into_iter().take(retained));
    }
}

fn build_lock(
    report: &HostImport,
    primary: &AssetName,
    files: &Files,
    control: &SessionControl,
) -> Result<LockedAsset, SessionError> {
    let mut entries = BTreeMap::new();
    for (path, bytes) in files {
        control.check()?;
        entries.insert(
            path.as_str().to_owned(),
            file_entry(bytes.as_ref(), control)?,
        );
    }
    let mut dependencies = BTreeMap::new();
    for observed in &report.observed_assets {
        let path = observed.path.as_str();
        let Some(entry) = entries.get_mut(path) else {
            return Err(unpinned(path));
        };
        entry.status = match observed.status {
            AssetObservation::Loaded { byte_len, .. } if entry.byte_len == Some(byte_len) => {
                LockedFileStatus::Present
            }
            AssetObservation::Failed if entry.byte_len.is_some() => LockedFileStatus::DecodeFailed,
            AssetObservation::Missing if entry.byte_len.is_none() => LockedFileStatus::Missing,
            _ => {
                return Err(SessionError::new(
                    Kind::CompileFailed,
                    format!("import observation differs from snapshot for {path:?}"),
                ));
            }
        };
        // Only observations participate in the old CLI's model dependency identity.
        dependencies.insert(
            path.to_owned(),
            entry
                .model_dep_digest
                .clone()
                .unwrap_or_else(|| "missing".into()),
        );
    }
    Ok(LockedAsset {
        format_id: report.format_id.clone(),
        content_digest: compute_build_key(
            primary.path().as_str(),
            &dependencies,
            "kitbash dependencies v1",
        ),
        files: entries,
    })
}

fn load_locked(
    lock: &LockedAsset,
    quota: &mut Quota,
    ctx: &AssetContext<'_>,
) -> Result<Files, SessionError> {
    let mut files = BTreeMap::new();
    for (name, entry) in &lock.files {
        ctx.control.check()?;
        let path = AssetName::parse(name)
            .ok()
            .filter(|path| path.path().as_str() == name)
            .ok_or_else(|| corrupt_lock(name))?;
        quota
            .admit_file()
            .map_err(|error| backend_error(name, &error))?;
        let bytes = match entry.status {
            LockedFileStatus::Missing => None,
            LockedFileStatus::Present | LockedFileStatus::DecodeFailed => {
                let id = entry
                    .object_id
                    .as_deref()
                    .filter(|id| store::valid_id(id))
                    .ok_or_else(|| corrupt_lock(name))?;
                let len = entry
                    .byte_len
                    .and_then(|len| usize::try_from(len).ok())
                    .ok_or_else(|| corrupt_lock(name))?;
                quota
                    .admit_bytes(len)
                    .map_err(|error| backend_error(name, &error))?;
                let bytes = ctx.store.get_object(ObjectKind::Asset, id)?;
                if bytes.len() != len {
                    return Err(corrupt_lock(name));
                }
                Some(bytes)
            }
        };
        let mut actual = file_entry(bytes.as_ref(), ctx.control)?;
        actual.status = entry.status;
        if actual != *entry {
            return Err(corrupt_lock(name));
        }
        files.insert(path.into_path(), bytes);
    }
    Ok(files)
}

fn file_entry(
    bytes: Option<&SharedBytes>,
    control: &SessionControl,
) -> Result<LockedFileEntry, SessionError> {
    match bytes {
        Some(bytes) => Ok(LockedFileEntry {
            status: LockedFileStatus::Present,
            byte_len: Some(bytes.len() as u64),
            sha256: Some(store::sha256_hex(bytes)),
            object_id: Some(store::object_id(ObjectKind::Asset, bytes)),
            model_dep_digest: Some(model_dep_digest(bytes, &control.cancellation)?),
        }),
        None => Ok(LockedFileEntry {
            status: LockedFileStatus::Missing,
            byte_len: None,
            sha256: None,
            object_id: None,
            model_dep_digest: None,
        }),
    }
}

fn model_dep_digest(
    bytes: &[u8],
    cancellation: &CancellationToken,
) -> Result<String, SessionError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let empty = BTreeMap::new();
    let mut hex = [0; 16_384];
    let mut digest = compute_build_key("", &empty, "kitbash file v1");
    for chunk in bytes.chunks(hex.len() / 2) {
        if cancellation.is_cancelled() {
            return Err(SessionError::new(
                Kind::Cancelled,
                "asset hashing cancelled",
            ));
        }
        let (pairs, _) = hex.as_chunks_mut::<2>();
        for (byte, pair) in chunk.iter().zip(pairs) {
            pair[0] = HEX[usize::from(byte >> 4)];
            pair[1] = HEX[usize::from(byte & 0x0f)];
        }
        let block = std::str::from_utf8(&hex[..chunk.len() * 2]).expect("hex is ASCII");
        digest = compute_build_key(&digest, &empty, block);
    }
    Ok(digest)
}

fn import_error(reference: &str, error: &ImportError) -> SessionError {
    let kind = match error.kind() {
        ImportErrorKind::Cancelled => Kind::Cancelled,
        ImportErrorKind::LimitExceeded { .. } | ImportErrorKind::Allocation { .. } => {
            Kind::BudgetExceeded
        }
        ImportErrorKind::UnknownFormat(_) | ImportErrorKind::UnknownFormatId(_) => {
            Kind::UnsupportedFeature
        }
        _ => Kind::CompileFailed,
    };
    SessionError::new(kind, format!("{reference:?}: {error}"))
}

fn backend_error(path: &str, error: &IoError) -> SessionError {
    let kind = match error {
        IoError::Cancelled => Kind::Cancelled,
        IoError::LimitExceeded { .. } => Kind::BudgetExceeded,
        IoError::ExternalDenied
        | IoError::OutsideRoot
        | IoError::Path(_)
        | IoError::UnsupportedPath => Kind::PathExcluded,
        _ => Kind::Io,
    };
    SessionError::new(kind, format!("{path:?}: {error}"))
}

fn corrupt_lock(path: &str) -> SessionError {
    SessionError::new(
        Kind::StoreCorrupted,
        format!("invalid asset lock entry for {path:?}"),
    )
}

fn unpinned(path: &str) -> SessionError {
    SessionError::new(
        Kind::UnpinnedAssetAccess,
        format!("asset path {path:?} is unpinned"),
    )
}

#[cfg(test)]
mod tests;
