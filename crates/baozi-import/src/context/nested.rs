use std::mem;

use baozi_core::Scene;

use crate::registry::{execute_selected, import_scene};
use crate::util::alloc::try_reserve_exact;
use crate::{
    AssetObservation, AssetPath, FormatInfo, ImportError, ImportErrorKind, ImportLimits,
    ImportReport, IoError,
};

use super::{ImportContext, RelativeAccess, RelativeLoadError};

const MAX_NESTED_DEPTH: usize = 32;

impl ImportContext<'_> {
    pub(crate) fn into_report(self, scene: Scene, format: FormatInfo) -> ImportReport {
        ImportReport {
            scene,
            format,
            diagnostics: self.diagnostics,
            observed_assets: self.observations.finish(),
            nested_format_ids: self
                .nested_format_ids
                .into_iter()
                .map(str::to_owned)
                .collect(),
            max_dropped_severity: self.max_dropped_severity,
        }
    }

    /// Imports an already resolved asset through this import's I/O backend and format registry.
    /// The backend applies its [admission policy](crate::AssetIo::check_resolved_reference).
    /// The registry probes the child independently of any explicit format ID on the primary asset.
    ///
    /// The child inherits this import's options, cancellation token, and remaining file, byte,
    /// and custom property quotas. Its scene is validated before it is returned. Each admitted child counts as one
    /// file, and diagnostics and observations are retained even if the caller recovers from an
    /// error. A path can be imported again after its previous invocation has ended. Failed or
    /// cancelled retries preserve a prior loaded observation, including its byte length.
    /// Successful child progress uses `nested_complete`, leaving `complete` for the outermost import.
    ///
    /// # Errors
    ///
    /// Returns an error for an active ancestor path or when nesting exceeds the smaller of
    /// [`ImportLimits::max_depth`] and 32 child levels. Backend, format selection, decoding,
    /// validation, and cancellation errors are returned to the caller.
    pub fn import_nested(&mut self, path: &AssetPath) -> Result<Scene, ImportError> {
        self.import_nested_path(path, true)
    }

    /// Resolves a reference from this context's primary asset and imports it as a child.
    /// The backend's [`AssetIo::resolve`](crate::AssetIo::resolve) admits the path in one call.
    /// Import errors follow [`Self::import_nested`].
    pub fn import_nested_relative(&mut self, relative: &str) -> Result<Scene, ImportError> {
        let path = self.resolve_reference(self.source_path(), relative)?;
        self.import_nested_path(&path, false)
    }

    /// Resolves a reference from a declaring asset and imports it as a child.
    /// The backend's [`AssetIo::resolve`](crate::AssetIo::resolve) admits the path in one call.
    /// Import errors follow [`Self::import_nested`].
    pub fn import_nested_from(
        &mut self,
        origin: &AssetPath,
        reference: &str,
    ) -> Result<(AssetPath, Scene), ImportError> {
        let path = self.resolve_reference(origin, reference)?;
        let scene = self.import_nested_path(&path, false)?;
        Ok((path, scene))
    }

    fn import_nested_path(
        &mut self,
        path: &AssetPath,
        check_resolved_reference: bool,
    ) -> Result<Scene, ImportError> {
        self.check_cancelled()?;
        let depth = self.nest_depth.saturating_add(1);
        let max_depth = self.limits().max_depth.min(MAX_NESTED_DEPTH);
        ImportLimits::check_count("nested import depth", depth, max_depth)
            .map_err(|error| error.with_asset_path(path.clone()))?;
        if self.active_paths.contains(path) {
            return Err(ImportError::invalid_data("cyclic nested asset reference")
                .with_asset_path(self.path.clone()));
        }
        let previous = self.observations.status(path);
        self.run_nested(path, depth, check_resolved_reference)
            .map_err(|error| {
                if let Some(previous @ AssetObservation::Loaded { .. }) = previous {
                    self.observations.replace_status(path, previous);
                    if error.asset_path() == Some(path) {
                        return error.with_preserved_nested_observation(path);
                    }
                }
                error
            })
    }

    fn run_nested(
        &mut self,
        path: &AssetPath,
        depth: usize,
        check_resolved_reference: bool,
    ) -> Result<Scene, ImportError> {
        let io = self
            .io
            .ok_or_else(|| ImportError::asset(path, IoError::NoBackend))?;
        if check_resolved_reference {
            let admission = io.check_resolved_reference(&self.path, path);
            self.check_cancelled()?;
            admission.map_err(|error| ImportError::asset(path, error))?;
        }
        let registry = self.registry.ok_or_else(|| {
            ImportError::invalid_data("no format registry is configured for nested imports")
                .with_asset_path(path.clone())
        })?;
        let (observation, inserted) = self.observe(path)?;
        let files = self.next_file_count(path)?;
        try_reserve_exact(&mut self.active_paths, 1, "nested asset paths")?;
        let opened = self
            .load_asset(io, path, 0, RelativeAccess::Open, |_, _| Ok(()))
            .map_err(RelativeLoadError::into_inner);
        let (handle, length) = match opened {
            Ok(asset) => asset,
            Err(error) => {
                if matches!(error.kind(), ImportErrorKind::Cancelled) {
                    if inserted {
                        self.observations.discard_new(observation);
                    }
                } else {
                    self.observations
                        .record(observation, AssetObservation::from_error(&error));
                    if matches!(error.kind(), ImportErrorKind::Asset { .. })
                        && !error.is_not_found()
                    {
                        self.files = files;
                    }
                }
                return Err(error.with_asset_path(path.clone()));
            }
        };
        self.observations
            .record(observation, AssetObservation::loaded(length));

        // Move the live ledgers into the synchronous child so every access sees the same limits
        // and updates the same first-seen rows. Restore them before propagating any child error.
        self.active_paths.push(path.clone());
        let mut child = Self {
            options: self.options,
            fallback_options: self.fallback_options,
            io: self.io,
            registry: self.registry,
            path: path.clone(),
            nest_depth: depth,
            active_paths: mem::take(&mut self.active_paths),
            primary: Some(handle),
            primary_len: length,
            primary_charge: length,
            cache: Default::default(),
            files,
            byte_budget: self.byte_budget.clone(),
            diagnostics: mem::take(&mut self.diagnostics),
            max_dropped_severity: self.max_dropped_severity,
            observations: mem::take(&mut self.observations),
            nested_format_ids: mem::take(&mut self.nested_format_ids),
        };
        let result = (|| {
            let selected = registry.select_for_context(path, &mut child, None);
            child.check_cancelled()?;
            let (format, result) =
                execute_selected(selected?, &mut child, "nested_complete", import_scene);
            child.nested_format_ids.insert(format.id);
            result
        })();
        if let Err(error) = &result
            && !matches!(error.kind(), ImportErrorKind::Cancelled)
        {
            child.mark_asset_failed(path);
            child.record_error(error);
        }
        child.active_paths.pop();
        self.active_paths = child.active_paths;
        self.files = child.files;
        self.diagnostics = child.diagnostics;
        self.max_dropped_severity = child.max_dropped_severity;
        self.observations = child.observations;
        self.nested_format_ids = child.nested_format_ids;
        result.map_err(|error| {
            if error.asset_path().is_some() {
                error
            } else {
                error.with_asset_path(path.clone())
            }
        })
    }
}
