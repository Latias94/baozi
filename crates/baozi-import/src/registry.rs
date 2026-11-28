use std::fmt;
use std::sync::Arc;

use baozi_core::Scene;

use crate::context::PROBE_BYTES;
use crate::{
    AssetDependency, AssetHandle, AssetIo, AssetPath, CancellationToken, Diagnostic,
    FormatImporter, FormatInfo, ImportContext, ImportError, ImportErrorKind, ImportLimits,
    ImportMode, ImportOption, ImportOptions, MatchConfidence, ProbeInput, ProgressEvent,
    SceneSummary,
};

/// The format plugins available for automatic probing or explicit selection by ID.
#[derive(Default)]
pub struct FormatRegistry {
    formats: Vec<Box<dyn FormatImporter>>,
}

impl fmt::Debug for FormatRegistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FormatRegistry")
            .field("formats", &self.formats().collect::<Vec<_>>())
            .finish()
    }
}

impl FormatRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a plugin or returns [`ImportErrorKind::DuplicateFormat`] for an existing ID.
    pub fn register(&mut self, importer: impl FormatImporter) -> Result<(), ImportError> {
        let id = importer.info().id;
        if self.get(id).is_some() {
            return Err(ImportErrorKind::DuplicateFormat(id).into());
        }
        self.formats.push(Box::new(importer));
        Ok(())
    }

    /// Adds a plugin or replaces the plugin with the same ID in its original position.
    ///
    /// Returns the previous plugin if it was registered.
    pub fn replace(&mut self, importer: impl FormatImporter) -> Option<Box<dyn FormatImporter>> {
        let id = importer.info().id;
        if let Some(existing) = self
            .formats
            .iter_mut()
            .find(|format| format.info().id == id)
        {
            return Some(std::mem::replace(existing, Box::new(importer)));
        }
        self.formats.push(Box::new(importer));
        None
    }

    /// Removes and returns the plugin with the given ID, if it exists.
    pub fn unregister(&mut self, id: &str) -> Option<Box<dyn FormatImporter>> {
        let index = self
            .formats
            .iter()
            .position(|format| format.info().id == id)?;
        Some(self.formats.remove(index))
    }

    /// Looks up a registered plugin by its case-sensitive ID.
    pub fn get(&self, id: &str) -> Option<&dyn FormatImporter> {
        self.formats
            .iter()
            .find(|format| format.info().id == id)
            .map(Box::as_ref)
    }

    /// Lists format descriptions in registration order.
    pub fn formats(&self) -> impl Iterator<Item = FormatInfo> + '_ {
        self.formats.iter().map(|format| format.info())
    }

    fn select(
        &self,
        path: &AssetPath,
        header: &[u8],
        total_len: u64,
    ) -> Result<&dyn FormatImporter, ImportError> {
        let hint = path.extension().map(str::to_ascii_lowercase);
        let probe = ProbeInput {
            header,
            extension_hint: hint.as_deref(),
            total_len: Some(total_len),
        };
        let mut best = MatchConfidence::None;
        let mut winner: Option<&dyn FormatImporter> = None;
        let mut ties = Vec::new();
        for format in &self.formats {
            let score = format.can_read_probe(&probe);
            if score > best {
                best = score;
                winner = Some(format.as_ref());
                ties.clear();
            } else if score == best
                && let Some(winner) = winner
            {
                if ties.is_empty() {
                    ties.push(winner.info().id);
                }
                ties.push(format.info().id);
            }
        }
        if !ties.is_empty() {
            return Err(ImportErrorKind::AmbiguousFormat(ties).into());
        }
        winner.ok_or_else(|| ImportErrorKind::UnknownFormat(path.clone()).into())
    }
}

/// A validated scene and the information collected during its import.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportReport {
    /// The imported scene.
    pub scene: Scene,
    /// The format plugin that imported the asset.
    pub format: FormatInfo,
    /// Diagnostics emitted during import.
    pub diagnostics: Vec<Diagnostic>,
    /// The primary asset and any sidecars successfully loaded during import.
    pub loaded_assets: Vec<AssetPath>,
}

/// A reusable import host with a format registry and default options.
#[derive(Debug, Default)]
pub struct Importer {
    registry: FormatRegistry,
    options: ImportOptions,
}

impl Importer {
    /// Creates a host for the given formats with default import options.
    pub fn new(registry: FormatRegistry) -> Self {
        Self {
            registry,
            ..Self::default()
        }
    }

    /// Returns the format registry.
    pub fn registry(&self) -> &FormatRegistry {
        &self.registry
    }

    /// Returns the format registry for in-place changes.
    pub fn registry_mut(&mut self) -> &mut FormatRegistry {
        &mut self.registry
    }

    /// Returns the options used by operations that do not take explicit options.
    ///
    /// Clone these options to adjust individual settings for a call to [`Self::read_bytes_with`]
    /// or [`Self::read_asset_with`].
    pub fn options(&self) -> &ImportOptions {
        &self.options
    }

    /// Returns the default limits used to admit inputs and validate scenes.
    pub fn limits(&self) -> &ImportLimits {
        self.options.limits()
    }

    /// Returns the default policy for recoverable import problems.
    pub fn mode(&self) -> ImportMode {
        self.options.mode()
    }

    /// Retrieves the configured option of type `T`, if present.
    pub fn option<T: ImportOption>(&self) -> Option<&T> {
        self.options.option()
    }

    /// Returns the default cancellation token.
    pub fn cancellation(&self) -> &CancellationToken {
        self.options.cancellation()
    }

    /// Adds a format plugin or replaces an existing plugin with the same ID.
    pub fn with_format(mut self, importer: impl FormatImporter) -> Self {
        drop(self.registry.replace(importer));
        self
    }

    /// Replaces the host's default options.
    pub fn with_options(mut self, options: ImportOptions) -> Self {
        self.options = options;
        self
    }

    /// Sets the default resource limits.
    pub fn with_limits(mut self, limits: ImportLimits) -> Self {
        self.options = self.options.with_limits(limits);
        self
    }

    /// Sets the default policy for recoverable import problems.
    pub fn with_mode(mut self, mode: ImportMode) -> Self {
        self.options = self.options.with_mode(mode);
        self
    }

    /// Stores a default format setting, replacing an existing value of the same type.
    pub fn with_option<T: ImportOption>(mut self, option: T) -> Self {
        self.options = self.options.with_option(option);
        self
    }

    /// Sets the default cancellation token.
    pub fn with_cancellation(mut self, token: CancellationToken) -> Self {
        self.options = self.options.with_cancellation(token);
        self
    }

    /// Sets the default callback for imports and discovery operations.
    pub fn with_progress(
        mut self,
        callback: impl Fn(ProgressEvent<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.options = self.options.with_progress(callback);
        self
    }

    /// Imports primary bytes using the default options and the name as a format hint.
    pub fn read_bytes(&self, name: &str, bytes: &[u8]) -> Result<ImportReport, ImportError> {
        self.read_bytes_with(name, bytes, &self.options)
    }

    /// Imports primary bytes using the supplied options for this call.
    pub fn read_bytes_with(
        &self,
        name: &str,
        bytes: &[u8],
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        self.run_bytes(name, bytes, options, None)
    }

    /// Imports primary bytes using the registered format ID and default options.
    ///
    /// Skips automatic probing. An unregistered ID returns [`ImportErrorKind::InvalidData`].
    pub fn read_bytes_as(
        &self,
        name: &str,
        bytes: &[u8],
        id: &str,
    ) -> Result<ImportReport, ImportError> {
        self.read_bytes_as_with(name, bytes, id, &self.options)
    }

    /// Imports primary bytes using the registered format ID and the supplied options.
    ///
    /// Uses the same explicit selection as [`Self::read_bytes_as`].
    pub fn read_bytes_as_with(
        &self,
        name: &str,
        bytes: &[u8],
        id: &str,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        self.run_bytes(name, bytes, options, Some(id))
    }

    /// Imports shared primary bytes without copying the payload.
    ///
    /// Use [`Self::read_asset`] when the source needs an IO backend for sidecars.
    pub fn read_shared_bytes(
        &self,
        name: &str,
        bytes: Arc<[u8]>,
    ) -> Result<ImportReport, ImportError> {
        self.read_shared_bytes_with(name, bytes, &self.options)
    }

    /// Imports shared primary bytes without copying them, using the supplied options.
    pub fn read_shared_bytes_with(
        &self,
        name: &str,
        bytes: Arc<[u8]>,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        let path = check_memory_input(options, name, bytes.len())?;
        self.run(None, &path, AssetHandle::Bytes(bytes), options, None)
    }

    /// Imports an asset and resolves its sidecars through the supplied backend.
    pub fn read_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<ImportReport, ImportError> {
        self.read_asset_with(io, path, &self.options)
    }

    /// Imports an asset through the supplied backend and uses these options for the call.
    pub fn read_asset_with(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        self.run_asset(io, path, options, None)
    }

    /// Imports an asset through the supplied backend using the registered format ID.
    ///
    /// Uses the same explicit selection and default options as [`Self::read_bytes_as`].
    pub fn read_asset_as(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        id: &str,
    ) -> Result<ImportReport, ImportError> {
        self.read_asset_as_with(io, path, id, &self.options)
    }

    /// Imports an asset through the backend using the registered format ID and supplied options.
    ///
    /// Uses the same explicit selection as [`Self::read_asset_as`].
    pub fn read_asset_as_with(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        id: &str,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        self.run_asset(io, path, options, Some(id))
    }

    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    /// Opens a native asset whose filename can be represented without changing its components.
    pub fn read_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<ImportReport, ImportError> {
        self.read_file_with(path, &self.options)
    }

    /// Imports a native file using the supplied options for this call.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn read_file_with(
        &self,
        path: impl AsRef<std::path::Path>,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        let (io, name) = file_asset(path.as_ref())?;
        self.read_asset_with(&io, &name, options)
    }

    /// Lists scenes in an in-memory asset without importing it. The name supplies
    /// a format hint.
    pub fn list_scenes_bytes(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let path = check_memory_input(&self.options, name, bytes.len())?;
        self.discover(
            None,
            &path,
            AssetHandle::Bytes(Arc::from(bytes)),
            FormatImporter::list_scenes,
        )
    }

    /// Lists scenes in shared primary bytes without copying the payload or importing it.
    pub fn list_scenes_shared_bytes(
        &self,
        name: &str,
        bytes: Arc<[u8]>,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let path = check_memory_input(&self.options, name, bytes.len())?;
        self.discover(
            None,
            &path,
            AssetHandle::Bytes(bytes),
            FormatImporter::list_scenes,
        )
    }

    /// Lists scenes in an asset opened through the given IO backend without
    /// importing it.
    pub fn list_scenes_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let handle = open_asset(&self.options, io, path)?;
        self.discover(Some(io), path, handle, FormatImporter::list_scenes)
    }

    /// Lists scenes in a native file without importing it.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_scenes_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let (io, name) = file_asset(path.as_ref())?;
        self.list_scenes_asset(&io, &name)
    }

    /// Lists external references from primary bytes. The name supplies a format hint.
    pub fn list_dependencies_bytes(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.list_dependencies_memory(name, bytes)
    }

    /// Lists external references without copying the shared primary payload.
    pub fn list_dependencies_shared_bytes(
        &self,
        name: &str,
        bytes: Arc<[u8]>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.list_dependencies_memory(name, bytes)
    }

    /// Lists external references without importing the asset.
    ///
    /// Formats can use the backend to inspect available sidecars for further references.
    pub fn list_dependencies_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let handle = open_asset(&self.options, io, path)?;
        self.discover(Some(io), path, handle, FormatImporter::list_dependencies)
    }

    /// Lists external references in a native asset without importing it.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_dependencies_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let (io, name) = file_asset(path.as_ref())?;
        self.list_dependencies_asset(&io, &name)
    }

    fn list_dependencies_memory(
        &self,
        name: &str,
        bytes: impl AsRef<[u8]> + Into<Arc<[u8]>>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let path = check_memory_input(&self.options, name, bytes.as_ref().len())?;
        self.discover(
            None,
            &path,
            AssetHandle::Bytes(bytes.into()),
            FormatImporter::list_dependencies,
        )
    }

    fn prepare<'a>(
        &'a self,
        io: Option<&'a dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
        options: &'a ImportOptions,
        forced_id: Option<&str>,
    ) -> Result<(&'a dyn FormatImporter, ImportContext<'a>), ImportError> {
        let mut context = ImportContext::new(options, io, path, handle)?;
        context.report_progress(Some(0.0), "probe")?;
        let importer = if let Some(id) = forced_id {
            self.registry.get(id).ok_or_else(|| {
                ImportError::invalid_data(format!("no importer registered for format ID {id:?}"))
            })
        } else {
            let len = context.primary_len();
            let mut buffer = [0; PROBE_BYTES];
            self.registry
                .select(path, context.header(&mut buffer)?, len)
        };
        context.check_cancelled()?;
        Ok((importer?, context))
    }

    fn discover<T>(
        &self,
        io: Option<&dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
        list: impl FnOnce(&dyn FormatImporter, &mut ImportContext<'_>) -> Result<T, ImportError>,
    ) -> Result<T, ImportError> {
        let (importer, mut context) = self.prepare(io, path, handle, &self.options, None)?;
        context.report_progress(None, "parse")?;
        let result = list(importer, &mut context);
        context.check_cancelled()?;
        let items = result?;
        context.report_progress(Some(1.0), "complete")?;
        Ok(items)
    }

    fn run_bytes(
        &self,
        name: &str,
        bytes: &[u8],
        options: &ImportOptions,
        forced_id: Option<&str>,
    ) -> Result<ImportReport, ImportError> {
        let path = check_memory_input(options, name, bytes.len())?;
        self.run(
            None,
            &path,
            AssetHandle::Bytes(Arc::from(bytes)),
            options,
            forced_id,
        )
    }

    fn run_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
        forced_id: Option<&str>,
    ) -> Result<ImportReport, ImportError> {
        let handle = open_asset(options, io, path)?;
        self.run(Some(io), path, handle, options, forced_id)
    }

    fn run(
        &self,
        io: Option<&dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
        options: &ImportOptions,
        forced_id: Option<&str>,
    ) -> Result<ImportReport, ImportError> {
        let (importer, mut context) = self.prepare(io, path, handle, options, forced_id)?;
        let format = importer.info();
        #[cfg(feature = "tracing")]
        let _span = tracing::debug_span!("import asset", format = format.id).entered();
        context.report_progress(None, "parse")?;
        let result = importer.import(&mut context);
        context.check_cancelled()?;
        let scene = result?;
        options.limits().validate_scene(&scene)?;
        context.report_progress(Some(1.0), "complete")?;
        let (diagnostics, loaded_assets) = context.finish();
        Ok(ImportReport {
            scene,
            format,
            diagnostics,
            loaded_assets,
        })
    }
}

fn check_memory_input(
    options: &ImportOptions,
    name: &str,
    len: usize,
) -> Result<AssetPath, ImportError> {
    check_start(options)?;
    let len = len as u64;
    let limits = options.limits();
    ImportLimits::check_bytes("file bytes", len, limits.max_file_bytes)?;
    ImportLimits::check_bytes("total bytes", len, limits.max_total_bytes)?;
    Ok(AssetPath::new(name)?)
}

fn check_start(options: &ImportOptions) -> Result<(), ImportError> {
    crate::control::check_cancelled(options.cancellation())?;
    ImportLimits::check_count("files", 1, options.limits().max_files)
}

fn open_asset(
    options: &ImportOptions,
    io: &dyn AssetIo,
    path: &AssetPath,
) -> Result<AssetHandle, ImportError> {
    check_start(options)?;
    let opened = io.open(path);
    crate::control::check_cancelled(options.cancellation())?;
    opened.map_err(|error| ImportError::asset(path, error))
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
fn file_asset(path: &std::path::Path) -> Result<(crate::FsAssetIo, AssetPath), ImportError> {
    let name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| {
            ImportError::invalid_data("expected an asset filename represented as UTF-8")
        })?;
    let asset_name = AssetPath::new(name)?;
    if asset_name.as_str() != name {
        return Err(ImportError::invalid_data(
            "the asset filename is not a single portable path component",
        ));
    }
    let root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let root = std::path::absolute(root).map_err(|error| ImportError::asset(&asset_name, error))?;
    Ok((crate::FsAssetIo::new(root), asset_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestOption(u32);

    impl ImportOption for TestOption {}

    struct SharedBytesFormat(Arc<[u8]>);

    impl FormatImporter for SharedBytesFormat {
        fn info(&self) -> FormatInfo {
            FormatInfo {
                id: "shared-bytes",
                name: "Shared bytes",
                extensions: &["toy"],
            }
        }

        fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
            assert!(Arc::ptr_eq(&context.read_primary()?, &self.0));
            Ok(Scene::default())
        }
    }

    #[test]
    fn shared_byte_import_preserves_the_primary_allocation() {
        let bytes: Arc<[u8]> = Arc::from(&b"asset"[..]);
        let mut registry = FormatRegistry::new();
        registry
            .register(SharedBytesFormat(Arc::clone(&bytes)))
            .unwrap();
        let importer = Importer::new(registry)
            .with_mode(ImportMode::Strict)
            .with_option(TestOption(42));
        assert_eq!(importer.mode(), ImportMode::Strict);
        assert_eq!(
            importer.option::<TestOption>().map(|option| option.0),
            Some(42)
        );
        assert!(ImportOptions::default().option::<TestOption>().is_none());

        let report = importer.read_shared_bytes("model.toy", bytes).unwrap();
        assert_eq!(report.format.id, "shared-bytes");
    }

    #[test]
    fn shared_byte_import_checks_limits_and_cancellation_before_probing() {
        let bytes: Arc<[u8]> = Arc::from(&b"asset"[..]);
        let importer = Importer::default().with_limits(ImportLimits {
            max_file_bytes: 4,
            ..Default::default()
        });
        let error = importer
            .read_shared_bytes("model.toy", Arc::clone(&bytes))
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "file bytes",
                ..
            }
        ));

        importer.cancellation().cancel();
        let error = importer.read_shared_bytes("model.toy", bytes).unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    }
}
