use std::mem;

use baozi_core::Scene;

use crate::registry::{execute_selected, import_scene};
use crate::util::alloc::try_reserve_exact;
use crate::{AssetObservation, AssetPath, ImportError, ImportErrorKind, ImportLimits, IoError};

use super::{ImportContext, RelativeAccess, RelativeLoadError};

const MAX_NESTED_DEPTH: usize = 32;

impl ImportContext<'_> {
    /// Imports an already resolved asset through this import's I/O backend and format registry.
    /// The registry probes the child independently of any explicit format ID on the primary asset.
    ///
    /// The child inherits this import's options, cancellation token, and remaining file and byte
    /// quotas. Its scene is validated before it is returned. Each admitted child counts as one
    /// file, and diagnostics and observations are retained even if the caller recovers from an
    /// error. A path can be imported again after its previous invocation has ended. Successful
    /// child progress uses `nested_complete`, leaving `complete` for the outermost import.
    ///
    /// # Errors
    ///
    /// Returns an error for an active ancestor path or when nesting exceeds the smaller of
    /// [`ImportLimits::max_depth`] and 32 child levels. Backend, format selection, decoding,
    /// validation, and cancellation errors are returned to the caller.
    pub fn import_nested(&mut self, path: &AssetPath) -> Result<Scene, ImportError> {
        self.check_cancelled()?;
        let depth = self.nest_depth.saturating_add(1);
        let max_depth = self.limits().max_depth.min(MAX_NESTED_DEPTH);
        ImportLimits::check_count("nested import depth", depth, max_depth)
            .map_err(|error| error.with_asset_path(path.clone()))?;
        if self.active_paths.contains(path) {
            return Err(ImportError::invalid_data("cyclic nested asset reference")
                .with_asset_path(self.path.clone()));
        }
        let io = self
            .io
            .ok_or_else(|| ImportError::asset(path, IoError::NoBackend))?;
        let admission = io.check_resolved_reference(&self.path, path);
        self.check_cancelled()?;
        admission.map_err(|error| ImportError::asset(path, error))?;
        let registry = self.registry.ok_or_else(|| {
            ImportError::invalid_data("no format registry is configured for nested imports")
                .with_asset_path(path.clone())
        })?;
        let observation = self.observe(path)?;
        let previous_status = self.observations.status(observation);
        let files = self.next_file_count(path)?;
        try_reserve_exact(&mut self.active_paths, 1, "nested asset paths")?;
        let opened = self
            .load_asset(io, path, 0, RelativeAccess::Open, |_, _| Ok(()))
            .map_err(RelativeLoadError::into_inner);
        let (handle, length) = match opened {
            Ok(asset) => asset,
            Err(error) => {
                self.observations
                    .record(observation, AssetObservation::from_error(&error));
                if matches!(error.kind(), ImportErrorKind::Asset { .. }) && !error.is_not_found() {
                    self.files = files;
                }
                return Err(error.with_asset_path(path.clone()));
            }
        };
        self.observations
            .record(observation, AssetObservation::Loaded { byte_len: length });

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
            observations: mem::take(&mut self.observations),
        };
        let result = (|| {
            let selected = registry.select_for_context(path, &mut child, None);
            child.check_cancelled()?;
            let (_, result) =
                execute_selected(selected?, &mut child, "nested_complete", import_scene);
            result
        })();
        if let Err(error) = &result
            && !matches!(error.kind(), ImportErrorKind::Cancelled)
        {
            child.mark_asset_failed(path);
            child.record_error(error);
            if matches!(previous_status, AssetObservation::Loaded { .. }) {
                child.observations.record(observation, previous_status);
            }
        }
        child.active_paths.pop();
        self.active_paths = child.active_paths;
        self.files = child.files;
        self.diagnostics = child.diagnostics;
        self.observations = child.observations;
        result.map_err(|error| {
            if error.asset_path().is_some() {
                error
            } else {
                error.with_asset_path(path.clone())
            }
        })
    }

    /// Resolves a reference from this context's primary asset and imports it as a child.
    /// Resolution follows the configured backend's [`AssetIo::resolve`](crate::AssetIo::resolve)
    /// policy. Import errors follow [`Self::import_nested`].
    pub fn import_nested_relative(&mut self, relative: &str) -> Result<Scene, ImportError> {
        let path = self.resolve_reference(self.source_path(), relative)?;
        self.import_nested(&path)
    }
}
