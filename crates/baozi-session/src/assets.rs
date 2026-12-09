//! Session-owned external asset snapshots and their persistent lock records.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use baozi_import::{
    Diagnostic, GltfStrictPreset, ImageLoadPolicy, ImportError, ImportErrorKind, ImportLimits,
    ImportMode, ImportOptions, IoError, Severity,
};
use baozi_model::external::{
    ExternalAssetRequest, ExternalAssetResolver, ResolvedExternalAsset, ResolvedImageAsset,
};
use baozi_model::recipe::NodeDef;
use baozi_model::{ModelBudget, ModelError, ModelErrorKind, ModelLedger, Recipe};
use serde::{Deserialize, Serialize};

use crate::materialize::protection::InputProtection;
use crate::revision::invalid_model;
use crate::store::{self, Maintenance};
use crate::{
    GltfStrictPresetRecord, SessionBudget, SessionControl, SessionError, SessionErrorKind as Kind,
    SessionHost,
};

mod graph;
mod images;
mod lock;
mod memory;
mod snapshot;
pub(crate) use graph::placed_definitions;
use lock::{build_lock, load_locked, unique_asset_map};
use snapshot::{AssetName, Capture, Files, Quota, ScopeIo};

/// Explicit source for a fresh asset snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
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
#[non_exhaustive]
pub enum ImportImageLoadPolicy {
    /// Load embedded and referenced images so the lock covers their inputs.
    #[default]
    Load,
}

/// Import settings persisted with a recipe revision.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct ImportPolicyRecord {
    /// Treat recoverable import problems as errors.
    pub strict: bool,
    /// Numeric preset for Strict glTF imports. Must be omitted or null in Lenient mode.
    /// A new explicit Strict policy defaults to Khronos Validator. A stored Strict revision
    /// with this field omitted replays using Exact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gltf_strict_preset: Option<GltfStrictPresetRecord>,
    /// Persisted image loading behavior.
    pub image_load_policy: ImportImageLoadPolicy,
    /// Explicit format requirements on input, or all requirements in a stored revision.
    pub required_formats: Vec<String>,
    /// Caller-specified requirements when a stored revision also has locked imports.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explicit_required_formats: Option<Vec<String>>,
}

impl ImportPolicyRecord {
    /// Returns the Strict glTF preset for a stored policy, using Exact for legacy revisions.
    pub fn effective_gltf_strict_preset(&self) -> Option<GltfStrictPreset> {
        self.strict.then(|| {
            self.gltf_strict_preset
                .unwrap_or(GltfStrictPresetRecord::Exact)
                .into()
        })
    }

    pub(crate) fn for_edit(&self, lock: &AssetLockManifest) -> Self {
        let mut policy = self.clone();
        policy.required_formats = match policy.explicit_required_formats.take() {
            Some(explicit) => explicit,
            None => {
                let locked = lock.format_ids().collect::<BTreeSet<_>>();
                policy
                    .required_formats
                    .into_iter()
                    .filter(|id| !locked.contains(id.as_str()))
                    .collect()
            }
        };
        policy
    }

    pub(crate) fn effective_policy(&self, lock: &AssetLockManifest) -> Self {
        let mut policy = self.for_edit(lock);
        policy.record_formats(lock);
        policy.gltf_strict_preset = self.effective_gltf_strict_preset().map(Into::into);
        policy
    }

    pub(crate) fn equivalent_legacy_policy(&self, lock: &AssetLockManifest) -> Option<Self> {
        let explicit = self.explicit_required_formats.as_ref()?;
        let mut legacy = self.clone();
        legacy.explicit_required_formats = None;
        (legacy.for_edit(lock).required_formats == *explicit).then_some(legacy)
    }

    fn explicit_formats(&self) -> &[String] {
        self.explicit_required_formats
            .as_deref()
            .unwrap_or(&self.required_formats)
    }

    pub(crate) fn record_formats(&mut self, lock: &AssetLockManifest) {
        let mut explicit = self
            .explicit_required_formats
            .take()
            .unwrap_or_else(|| std::mem::take(&mut self.required_formats));
        explicit.sort_unstable();
        explicit.dedup();
        self.required_formats = explicit
            .iter()
            .map(String::as_str)
            .chain(lock.format_ids())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(str::to_owned)
            .collect();
        self.explicit_required_formats = (!lock.assets.is_empty()).then_some(explicit);
    }
}

/// External dependencies grouped by the recipe's exact logical reference.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetLockManifest {
    /// Scoped scene and image locks, including those for unplaced definitions.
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

    /// Lists primary and nested format IDs selected by the locked imports.
    pub fn format_ids(&self) -> impl Iterator<Item = &str> {
        self.assets.values().flat_map(LockedAsset::format_ids)
    }
}

/// Assets visible to a single external scene import or image reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedAsset {
    /// Scene importer ID or built-in image format ID, used to select the replay decoder.
    pub format_id: String,
    /// Sorted, distinct format IDs selected by nested imports. Legacy locks omit this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nested_format_ids: Option<Vec<String>>,
    /// SHA-256 for an image, or the scene import's framed content and dependency digest.
    pub content_digest: String,
    /// Files keyed by normalized relative `AssetPath` spelling.
    #[serde(deserialize_with = "unique_asset_map")]
    pub files: BTreeMap<String, LockedFileEntry>,
}

impl LockedAsset {
    fn format_ids(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.format_id.as_str())
            .chain(
                self.nested_format_ids
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .map(String::as_str),
            )
            .filter(|id| !images::is_format(id))
    }

    fn matches_record(&self, saved: &Self) -> bool {
        self.format_id == saved.format_id
            && self.content_digest == saved.content_digest
            && self.files == saved.files
            && saved
                .nested_format_ids
                .as_ref()
                .is_none_or(|ids| self.nested_format_ids.as_ref() == Some(ids))
    }
}

/// Result of accessing a file during an external import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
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
    pub(crate) persist: bool,
}

#[derive(Default)]
pub(crate) struct PreparedAssets {
    pub(crate) lock: AssetLockManifest,
    pub(crate) resolver: LockedAssetResolver,
    pub(crate) diagnostics: Vec<AssetDiagnostic>,
    pub(crate) diagnostics_truncated: bool,
    pub(crate) max_dropped_diagnostic_severity: Option<Severity>,
    pub(crate) input_protection: InputProtection,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AssetDiagnostic {
    pub(crate) logical_ref: String,
    pub(crate) diagnostic: Diagnostic,
}

#[derive(Default)]
pub(crate) struct LockedAssetResolver {
    assets: BTreeMap<String, (ResolvedExternalAsset, usize)>,
    images: BTreeMap<String, (ResolvedImageAsset, usize)>,
    retained_bytes: usize,
}

impl LockedAssetResolver {
    pub(crate) fn compile_budget(&self, budget: &ModelBudget) -> ModelBudget {
        let mut budget = budget.clone();
        budget.max_memory_bytes = budget.max_memory_bytes.saturating_sub(self.retained_bytes);
        budget
    }
}

impl ExternalAssetResolver for LockedAssetResolver {
    fn resolve(
        &mut self,
        request: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedExternalAsset, ModelError> {
        let (asset, clone_bytes) = self.assets.get(&request.logical_ref).ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::ExternalAssetError,
                unpinned(&request.logical_ref).to_string(),
            )
        })?;
        ledger.charge_memory(*clone_bytes)?;
        Ok(asset.clone())
    }

    fn resolve_image(
        &mut self,
        request: &ExternalAssetRequest,
        ledger: &mut ModelLedger,
    ) -> Result<ResolvedImageAsset, ModelError> {
        let (asset, clone_bytes) = self.images.get(&request.logical_ref).ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::ExternalAssetError,
                unpinned(&request.logical_ref).to_string(),
            )
        })?;
        ledger.charge_memory(*clone_bytes)?;
        Ok(asset.clone())
    }
}

pub(crate) fn prepare(
    recipe: &Recipe,
    prior: Option<(&AssetLockManifest, &str)>,
    ingest: Option<&AssetIngest>,
    refresh: bool,
    ctx: &AssetContext<'_>,
) -> Result<PreparedAssets, SessionError> {
    ctx.control.check()?;
    for id in ctx.policy.explicit_formats() {
        check_format(ctx.host, id)?;
    }
    let mut ledger = ModelLedger::new(&ctx.budget.model);
    let placed = graph::placed_external_definitions(recipe, &mut ledger, || ctx.control.check())?
        .into_iter()
        .filter_map(logical_ref)
        .collect::<BTreeSet<_>>();
    let images = recipe.external_images().collect::<BTreeSet<_>>();
    if let Some(reference) = recipe
        .defs
        .values()
        .filter_map(logical_ref)
        .find(|path| images.contains(path))
    {
        return Err(SessionError::new(
            Kind::InvalidRecipe,
            format!("asset {reference:?} is used as both a scene and an image"),
        ));
    }
    let refs = recipe.external_assets().collect::<BTreeSet<_>>();
    let replay = prior.filter(|_| ingest.is_none() && !refresh);
    let mut assets = PreparedAssets::default();
    let mut quota = Quota::new(ctx.budget);
    if let Some((lock, kernel_version)) = replay {
        if refs.is_empty() {
            return Ok(assets);
        }
        preflight_locked(lock, kernel_version, &refs, &images, ctx)?;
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
            let files = load_locked(locked, &mut quota, ctx)?;
            let io = ScopeIo::locked(&files, ctx.control);
            if images.contains(reference) {
                images::prepare(&mut assets, reference, &io, Some(locked), ctx)?;
            } else {
                import_scope(
                    &mut assets,
                    reference,
                    &io,
                    Some(locked),
                    placed.contains(reference),
                    ctx,
                )?;
            }
        }
        return Ok(assets);
    }

    if !refs.is_empty() && ingest.is_none() && ctx.control.asset_root.is_none() {
        return Err(unpinned(refs.first().expect("external reference")));
    }
    let expected = ingest.and_then(|source| source.expected_asset_lock.as_ref());
    if !refs.is_empty() || ingest.is_some() {
        if ctx.persist && ctx.control.read_only {
            return Err(SessionError::new(
                Kind::ReadOnly,
                "asset ingest requires a writable session",
            ));
        }
        let capture = Capture::new(ingest, ctx.budget, ctx.control)?;
        for reference in refs {
            ctx.control.check()?;
            let io = ScopeIo::capture(&capture, &mut quota, ctx.control);
            let result = if images.contains(reference) {
                images::prepare(&mut assets, reference, &io, None, ctx)
            } else {
                import_scope(
                    &mut assets,
                    reference,
                    &io,
                    None,
                    placed.contains(reference),
                    ctx,
                )
            };
            if let Err(error) = result {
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
        assets.input_protection = capture.input_protection();
        if ctx.persist {
            capture.persist(ctx)?;
        }
    } else {
        verify_expected(&assets.lock, expected)?;
    }
    Ok(assets)
}

fn logical_ref(def: &NodeDef) -> Option<&str> {
    match def {
        NodeDef::ExternalPart { logical_ref } | NodeDef::ExternalSolid { logical_ref, .. } => {
            Some(logical_ref)
        }
        _ => None,
    }
}

fn preflight_locked(
    lock: &AssetLockManifest,
    kernel_version: &str,
    refs: &BTreeSet<&str>,
    images: &BTreeSet<&str>,
    ctx: &AssetContext<'_>,
) -> Result<(), SessionError> {
    if kernel_version != baozi_model::CRATE_VERSION {
        return Err(SessionError::new(
            Kind::UnsupportedFeature,
            format!(
                "locked assets use model kernel version {kernel_version:?}; this host uses {:?}",
                baozi_model::CRATE_VERSION
            ),
        ));
    }
    if let Some(prefix) = &lock.authorized_root_prefix
        && !AssetName::is_normalized(prefix)
    {
        return Err(corrupt_lock(prefix));
    }
    for reference in refs {
        ctx.control.check()?;
        AssetName::parse(reference)?;
        let scope = lock
            .assets
            .get(*reference)
            .ok_or_else(|| unpinned(reference))?;
        if images.contains(reference) != images::is_format(&scope.format_id) {
            return Err(mismatch());
        }
        for id in scope.format_ids() {
            check_format(ctx.host, id)?;
        }
    }
    Ok(())
}

fn verify_expected(
    lock: &AssetLockManifest,
    expected: Option<&AssetLockManifest>,
) -> Result<(), SessionError> {
    if expected.is_some_and(|expected| {
        expected.assets.len() != lock.assets.len()
            || expected.assets.iter().any(|(reference, saved)| {
                lock.assets
                    .get(reference)
                    .is_none_or(|scope| !scope.matches_record(saved))
            })
    }) {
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
    if id.is_empty() || images::is_format(id) || !host.supports_import_format(id) {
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
    io: &ScopeIo<'_>,
    locked: Option<&LockedAsset>,
    placed: bool,
    ctx: &AssetContext<'_>,
) -> Result<(), SessionError> {
    let primary = AssetName::parse(reference)?;
    io.primary_bytes(&primary, usize::MAX)?;
    let defaults = ImportLimits::default();
    let model = &ctx.budget.model;
    let available = model.max_memory_bytes - prepared.resolver.retained_bytes;
    let limits = defaults
        .with_max_file_bytes(
            defaults
                .max_file_bytes
                .min(ctx.budget.max_asset_bytes as u64),
        )
        .with_max_total_bytes(defaults.max_total_bytes.min(available as u64))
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
    if let Some(preset) = ctx.policy.effective_gltf_strict_preset() {
        options = options.with_option(preset);
    }
    if let Some(locked) = locked {
        options = options.with_format_id(&locked.format_id);
    }
    let imported = ctx.host.import_asset(io, primary.path(), &options);
    // Lenient plugins can handle an I/O error and return a scene anyway.
    io.check_refusal()?;
    ctx.control.check()?;
    let mut report = imported.map_err(|error| import_error(reference, &error))?;
    check_format(ctx.host, &report.format_id)?;
    report.nested_format_ids.sort_unstable();
    report.nested_format_ids.dedup();
    for id in &report.nested_format_ids {
        check_format(ctx.host, id)?;
    }

    let mut ledger = ModelLedger::new(model);
    ledger
        .charge_memory(prepared.resolver.retained_bytes)
        .map_err(invalid_model)?;
    let clone_bytes = memory::bill_scene(&report.scene, &mut ledger, ctx.control)?;
    let files = io.files();
    let mut scope = build_lock(&report, &primary, &files, ctx.control)?;
    if let Some(saved) = locked {
        if !scope.matches_record(saved) {
            return Err(SessionError::new(
                Kind::AssetLockMismatch,
                format!("locked import changed for {reference:?}"),
            ));
        }
        if saved.nested_format_ids.is_none() && report.nested_format_ids.is_empty() {
            scope.nested_format_ids = None;
        }
    }
    if placed {
        let logical_ref = primary.path().as_str();
        let id_bytes = scope.content_digest.len() + logical_ref.len();
        ledger
            .charge_memory(id_bytes + reference.len())
            .map_err(invalid_model)?;
        prepared.resolver.retained_bytes = ledger.usage().memory_bytes;
        prepared.resolver.assets.insert(
            reference.to_owned(),
            (
                ResolvedExternalAsset {
                    scene: report.scene,
                    content_digest: scope.content_digest.clone(),
                    logical_ref: logical_ref.to_owned(),
                },
                clone_bytes + id_bytes,
            ),
        );
    } else {
        drop(report.scene);
    }
    prepared.lock.assets.insert(reference.into(), scope);
    prepared.collect_diagnostics(
        reference,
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
        logical_ref: &str,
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
            .extend(
                diagnostics
                    .into_iter()
                    .take(retained)
                    .map(|diagnostic| AssetDiagnostic {
                        logical_ref: logical_ref.to_owned(),
                        diagnostic,
                    }),
            );
    }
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
