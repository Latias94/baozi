use baozi_core::SharedBytes;
use std::fmt;

use baozi_core::Scene;

use crate::context::PROBE_BYTES;
use crate::observation::ObservationLedger;
use crate::options::FormatOptions;
use crate::{
    AssetDependency, AssetHandle, AssetIo, AssetObservation, AssetPath, CancellationToken,
    Diagnostic, FormatImporter, FormatInfo, ImageLoadPolicy, ImportContext, ImportError,
    ImportErrorKind, ImportLimits, ImportMode, ImportOption, ImportOptions, MatchConfidence,
    ObservedAsset, ProbeInput, ProgressEvent, SceneSummary,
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

    pub(crate) fn select_for_context(
        &self,
        path: &AssetPath,
        context: &mut ImportContext<'_>,
        format_id: Option<&str>,
    ) -> Result<&dyn FormatImporter, ImportError> {
        context.report_progress("probe", Some(0.0))?;
        if let Some(id) = format_id {
            return self
                .get(id)
                .ok_or_else(|| ImportErrorKind::UnknownFormatId(id.to_owned()).into());
        }
        let length = context.primary_len();
        let mut buffer = [0; PROBE_BYTES];
        self.select(path, context.header(&mut buffer)?, length)
    }

    fn select(
        &self,
        path: &AssetPath,
        header: &[u8],
        total_len: u64,
    ) -> Result<&dyn FormatImporter, ImportError> {
        let hint = path.extension().map(str::to_ascii_lowercase);
        let probe = ProbeInput::new(header, hint.as_deref(), Some(total_len));
        let mut best = MatchConfidence::None;
        let mut winner: Option<&dyn FormatImporter> = None;
        let mut ties = Vec::new();
        for format in &self.formats {
            let score = format.can_read(&probe);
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
#[non_exhaustive]
pub struct ImportReport {
    /// The imported scene.
    pub scene: Scene,
    /// The format plugin that imported the asset.
    pub format: FormatInfo,
    /// Diagnostics emitted during import.
    pub diagnostics: Vec<Diagnostic>,
    /// Distinct resolved paths attempted during import, in first-seen order.
    pub observed_assets: Vec<ObservedAsset>,
}

impl ImportReport {
    /// Moves the imported scene out of the report.
    pub fn into_scene(self) -> Scene {
        self.scene
    }

    /// Iterates over successfully loaded assets in first-seen order.
    pub fn loaded_assets(&self) -> impl Iterator<Item = &AssetPath> {
        self.observed_assets.iter().filter_map(|asset| {
            matches!(asset.status, AssetObservation::Loaded { .. }).then_some(&asset.path)
        })
    }

    /// Iterates over missing assets in first-seen order.
    pub fn missing_assets(&self) -> impl Iterator<Item = &AssetPath> {
        self.observed_assets
            .iter()
            .filter_map(|asset| (asset.status == AssetObservation::Missing).then_some(&asset.path))
    }

    /// Iterates over assets that failed for a reason other than being missing.
    pub fn failed_assets(&self) -> impl Iterator<Item = &AssetPath> {
        self.observed_assets
            .iter()
            .filter_map(|asset| (asset.status == AssetObservation::Failed).then_some(&asset.path))
    }
}

/// A reusable import host with a format registry and default options.
#[derive(Debug, Default)]
pub struct Importer {
    registry: FormatRegistry,
    options: ImportOptions,
    fallback_options: FormatOptions,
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

    /// Registers a plugin or returns [`ImportErrorKind::DuplicateFormat`] for an existing ID.
    pub fn register(&mut self, importer: impl FormatImporter) -> Result<(), ImportError> {
        self.registry.register(importer)
    }

    /// Returns the options used by operations that do not take explicit options.
    ///
    /// Methods ending in `_with` use the supplied options in full. Clone these
    /// options to adjust individual settings while preserving the other defaults.
    pub fn options(&self) -> &ImportOptions {
        &self.options
    }

    /// Returns the default explicit format ID, or `None` for automatic probing.
    pub fn format_id(&self) -> Option<&str> {
        self.options.format_id()
    }

    /// Returns the default limits used to admit inputs and validate scenes.
    pub fn limits(&self) -> &ImportLimits {
        self.options.limits()
    }

    /// Returns the default policy for recoverable import problems.
    pub fn mode(&self) -> ImportMode {
        self.options.mode()
    }

    /// Returns the default policy for loading authored images.
    pub fn image_load_policy(&self) -> ImageLoadPolicy {
        self.options.image_load_policy()
    }

    /// Borrows the native pool used for concurrent imports, if configured.
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub fn thread_pool(&self) -> Option<&crate::ThreadPool> {
        self.options.thread_pool()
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

    /// Selects a registered format by ID for imports and discovery that use the default options.
    pub fn with_format_id(mut self, id: impl Into<String>) -> Self {
        self.options = self.options.with_format_id(id);
        self
    }

    /// Clears any default explicit format ID so calls probe automatically.
    pub fn without_format_id(mut self) -> Self {
        self.options = self.options.without_format_id();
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

    /// Sets the default policy for loading authored images.
    pub fn with_image_load_policy(mut self, policy: ImageLoadPolicy) -> Self {
        self.options = self.options.with_image_load_policy(policy);
        self
    }

    /// Installs the default native pool for parallel decoding.
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    pub fn with_thread_pool(mut self, pool: std::sync::Arc<crate::ThreadPool>) -> Self {
        self.options = self.options.with_thread_pool(pool);
        self
    }

    /// Stores a default format setting, replacing an existing value of the same type.
    pub fn with_option<T: ImportOption>(mut self, option: T) -> Self {
        self.options = self.options.with_option(option);
        self
    }

    /// Stores a format setting used whenever the operation does not supply that option type.
    /// This fallback applies to calls with explicit options too.
    pub fn with_fallback_option<T: ImportOption>(mut self, option: T) -> Self {
        self.fallback_options.insert(option);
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

    /// Imports primary bytes using the default options.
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
        let (path, handle) = memory_asset(options, name, bytes)?;
        self.run(None, &path, handle, options)
    }

    /// Imports shared primary bytes without copying the payload.
    ///
    /// Use [`Self::read_asset`] when the source needs an IO backend for sidecars.
    pub fn read_shared_bytes(
        &self,
        name: &str,
        bytes: SharedBytes,
    ) -> Result<ImportReport, ImportError> {
        self.read_shared_bytes_with(name, bytes, &self.options)
    }

    /// Imports shared primary bytes without copying them, using the supplied options.
    pub fn read_shared_bytes_with(
        &self,
        name: &str,
        bytes: SharedBytes,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        let (path, handle) = memory_asset(options, name, bytes)?;
        self.run(None, &path, handle, options)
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
        let handle = open_asset(options, io, path)?;
        self.run(Some(io), path, handle, options)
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

    /// Lists scenes in an in-memory asset without importing it.
    pub fn list_scenes_bytes(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.list_scenes_bytes_with(name, bytes, &self.options)
    }

    /// Lists scenes in primary bytes using the supplied options for this call.
    pub fn list_scenes_bytes_with(
        &self,
        name: &str,
        bytes: &[u8],
        options: &ImportOptions,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let (path, handle) = memory_asset(options, name, bytes)?;
        self.discover(None, &path, handle, options, FormatImporter::list_scenes)
    }

    /// Lists scenes in shared primary bytes without copying the payload or importing it.
    pub fn list_scenes_shared_bytes(
        &self,
        name: &str,
        bytes: SharedBytes,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.list_scenes_shared_bytes_with(name, bytes, &self.options)
    }

    /// Lists scenes in shared primary bytes without copying them, using the supplied options.
    pub fn list_scenes_shared_bytes_with(
        &self,
        name: &str,
        bytes: SharedBytes,
        options: &ImportOptions,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let (path, handle) = memory_asset(options, name, bytes)?;
        self.discover(None, &path, handle, options, FormatImporter::list_scenes)
    }

    /// Lists scenes in an asset opened through the given IO backend without
    /// importing it.
    pub fn list_scenes_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.list_scenes_asset_with(io, path, &self.options)
    }

    /// Lists scenes through the supplied backend using the options for this call.
    pub fn list_scenes_asset_with(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let handle = open_asset(options, io, path)?;
        self.discover(Some(io), path, handle, options, FormatImporter::list_scenes)
    }

    /// Lists scenes in a native file without importing it.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_scenes_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        self.list_scenes_file_with(path, &self.options)
    }

    /// Lists scenes in a native file using the supplied options for this call.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_scenes_file_with(
        &self,
        path: impl AsRef<std::path::Path>,
        options: &ImportOptions,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let (io, name) = file_asset(path.as_ref())?;
        self.list_scenes_asset_with(&io, &name, options)
    }

    /// Lists external references from primary bytes.
    pub fn list_dependencies_bytes(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.list_dependencies_bytes_with(name, bytes, &self.options)
    }

    /// Lists external references from primary bytes using the supplied options for this call.
    pub fn list_dependencies_bytes_with(
        &self,
        name: &str,
        bytes: &[u8],
        options: &ImportOptions,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let (path, handle) = memory_asset(options, name, bytes)?;
        self.discover(
            None,
            &path,
            handle,
            options,
            FormatImporter::list_dependencies,
        )
    }

    /// Lists external references without copying the shared primary payload.
    pub fn list_dependencies_shared_bytes(
        &self,
        name: &str,
        bytes: SharedBytes,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.list_dependencies_shared_bytes_with(name, bytes, &self.options)
    }

    /// Lists external references without copying the shared payload, using the supplied options.
    pub fn list_dependencies_shared_bytes_with(
        &self,
        name: &str,
        bytes: SharedBytes,
        options: &ImportOptions,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let (path, handle) = memory_asset(options, name, bytes)?;
        self.discover(
            None,
            &path,
            handle,
            options,
            FormatImporter::list_dependencies,
        )
    }

    /// Lists external references without importing the asset.
    ///
    /// Formats can use the backend to inspect available sidecars for further references.
    pub fn list_dependencies_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.list_dependencies_asset_with(io, path, &self.options)
    }

    /// Lists external references through the supplied backend using the options for this call.
    pub fn list_dependencies_asset_with(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
        options: &ImportOptions,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let handle = open_asset(options, io, path)?;
        self.discover(
            Some(io),
            path,
            handle,
            options,
            FormatImporter::list_dependencies,
        )
    }

    /// Lists external references in a native asset without importing it.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_dependencies_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        self.list_dependencies_file_with(path, &self.options)
    }

    /// Lists external references in a native file using the supplied options for this call.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn list_dependencies_file_with(
        &self,
        path: impl AsRef<std::path::Path>,
        options: &ImportOptions,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        let (io, name) = file_asset(path.as_ref())?;
        self.list_dependencies_asset_with(&io, &name, options)
    }

    fn prepare<'a>(
        &'a self,
        io: Option<&'a dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
        options: &'a ImportOptions,
    ) -> Result<(&'a dyn FormatImporter, ImportContext<'a>), ImportError> {
        let mut context = ImportContext::new(options, io, path, handle)?;
        context.set_host(&self.registry, &self.fallback_options);
        let selection = self
            .registry
            .select_for_context(path, &mut context, options.format_id());
        let importer = match selection {
            Ok(importer) => importer,
            Err(error) => return Err(context.into_error(error, None)),
        };
        Ok((importer, context))
    }

    fn discover<T>(
        &self,
        io: Option<&dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
        options: &ImportOptions,
        list: impl FnOnce(&dyn FormatImporter, &mut ImportContext<'_>) -> Result<T, ImportError>,
    ) -> Result<T, ImportError> {
        self.execute(io, path, handle, options, list)
            .map(|(items, _, _)| items)
    }

    fn run(
        &self,
        io: Option<&dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
        options: &ImportOptions,
    ) -> Result<ImportReport, ImportError> {
        let (scene, format, context) = self.execute(io, path, handle, options, import_scene)?;
        let (diagnostics, observed_assets) = context.finish();
        Ok(ImportReport {
            scene,
            format,
            diagnostics,
            observed_assets,
        })
    }

    fn execute<'a, T>(
        &'a self,
        io: Option<&'a dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
        options: &'a ImportOptions,
        operation: impl FnOnce(&dyn FormatImporter, &mut ImportContext<'_>) -> Result<T, ImportError>,
    ) -> Result<(T, FormatInfo, ImportContext<'a>), ImportError> {
        let (importer, mut context) = self.prepare(io, path, handle, options)?;
        let (format, result) = execute_selected(importer, &mut context, "complete", operation);
        match result {
            Ok(output) => Ok((output, format, context)),
            Err(error) => Err(context.into_error(error, Some(format))),
        }
    }
}

pub(crate) fn execute_selected<T>(
    importer: &dyn FormatImporter,
    context: &mut ImportContext<'_>,
    completion_stage: &str,
    operation: impl FnOnce(&dyn FormatImporter, &mut ImportContext<'_>) -> Result<T, ImportError>,
) -> (FormatInfo, Result<T, ImportError>) {
    let format = importer.info();
    #[cfg(feature = "tracing")]
    let _span = tracing::debug_span!("import asset", format = format.id).entered();
    let result = (|| {
        context.report_progress("parse", None)?;
        let attempted = operation(importer, context);
        context.check_cancelled()?;
        let output = attempted?;
        context.report_progress(completion_stage, Some(1.0))?;
        Ok(output)
    })();
    (format, result)
}

pub(crate) fn import_scene(
    importer: &dyn FormatImporter,
    context: &mut ImportContext<'_>,
) -> Result<Scene, ImportError> {
    let scene = importer.import(context)?;
    context.check_cancelled()?;
    context.limits().validate_scene(&scene)?;
    Ok(scene)
}

fn memory_asset(
    options: &ImportOptions,
    name: &str,
    bytes: impl AsRef<[u8]> + Into<SharedBytes>,
) -> Result<(AssetPath, AssetHandle), ImportError> {
    check_start(options)?;
    let path = AssetPath::new(name)?;
    let len = bytes.as_ref().len() as u64;
    let limits = options.limits();
    ImportLimits::check_bytes("file bytes", len, limits.max_file_bytes)
        .and_then(|()| ImportLimits::check_bytes("total bytes", len, limits.max_total_bytes))
        .map_err(|error| failed_primary(&path, error, limits.max_asset_observation_bytes))?;
    Ok((path, AssetHandle::Bytes(bytes.into())))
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
    check_start(options).map_err(|error| error.with_asset_path(path.clone()))?;
    let opened = io.open(path);
    crate::control::check_cancelled(options.cancellation())
        .and_then(|()| opened.map_err(|error| ImportError::asset(path, error)))
        .map_err(|error| failed_primary(path, error, options.limits().max_asset_observation_bytes))
}

fn failed_primary(path: &AssetPath, error: ImportError, observation_limit: u64) -> ImportError {
    let mut observations = ObservationLedger::default();
    if let Ok((index, _)) = observations.begin(path, observation_limit) {
        observations.record(index, AssetObservation::from_error(&error));
    }
    error.with_import_context(None, Some(path.clone()), observations.finish(), Vec::new())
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

    struct SharedBytesFormat(SharedBytes);

    impl FormatImporter for SharedBytesFormat {
        fn info(&self) -> FormatInfo {
            FormatInfo::new("shared-bytes", "Shared bytes", &["toy"])
        }

        fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
            assert!(SharedBytes::ptr_eq(&context.read_primary()?, &self.0));
            Ok(Scene::default())
        }

        fn list_scenes(
            &self,
            context: &mut ImportContext<'_>,
        ) -> Result<Vec<SceneSummary>, ImportError> {
            assert!(SharedBytes::ptr_eq(&context.read_primary()?, &self.0));
            Ok(vec![SceneSummary::new(0, None, true)])
        }

        fn list_dependencies(
            &self,
            context: &mut ImportContext<'_>,
        ) -> Result<Vec<AssetDependency>, ImportError> {
            assert!(SharedBytes::ptr_eq(&context.read_primary()?, &self.0));
            Ok(Vec::new())
        }
    }

    #[test]
    fn shared_byte_operations_preserve_the_primary_allocation() {
        let bytes: SharedBytes = SharedBytes::from(&b"asset"[..]);
        let mut registry = FormatRegistry::new();
        registry.register(SharedBytesFormat(bytes.clone())).unwrap();
        let importer = Importer::new(registry)
            .with_mode(ImportMode::Strict)
            .with_option(TestOption(42));
        assert_eq!(importer.mode(), ImportMode::Strict);
        assert_eq!(
            importer.option::<TestOption>().map(|option| option.0),
            Some(42)
        );
        assert!(ImportOptions::default().option::<TestOption>().is_none());

        let report = importer
            .read_shared_bytes("model.toy", bytes.clone())
            .unwrap();
        assert_eq!(report.format.id, "shared-bytes");
        let options = ImportOptions::new().with_format_id("shared-bytes");
        assert_eq!(
            importer
                .list_scenes_shared_bytes_with("model", bytes.clone(), &options)
                .unwrap(),
            [SceneSummary::new(0, None, true)]
        );
        assert!(
            importer
                .list_dependencies_shared_bytes_with("model", bytes, &options)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn shared_byte_import_checks_limits_and_cancellation_before_probing() {
        let bytes: SharedBytes = SharedBytes::from(&b"asset"[..]);
        let importer =
            Importer::default().with_limits(ImportLimits::default().with_max_file_bytes(4));
        let error = importer
            .read_shared_bytes("model.toy", bytes.clone())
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
