use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use baozi_core::Scene;

use crate::context::PROBE_BYTES;
use crate::limits::check_limit;
use crate::{
    AssetHandle, AssetIo, AssetPath, CancellationToken, Diagnostic, FormatImporter, FormatInfo,
    ImportContext, ImportError, ImportErrorKind, ImportLimits, ImportMode, MatchConfidence,
    ProgressCallback, ProgressEvent, SceneSummary,
};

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
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, importer: impl FormatImporter) -> Result<(), ImportError> {
        let id = importer.info().id;
        if self.formats.iter().any(|format| format.info().id == id) {
            return Err(ImportErrorKind::DuplicateFormat(id).into());
        }
        self.formats.push(Box::new(importer));
        Ok(())
    }

    pub fn formats(&self) -> impl Iterator<Item = FormatInfo> + '_ {
        self.formats.iter().map(|format| format.info())
    }

    fn select(&self, path: &AssetPath, header: &[u8]) -> Result<&dyn FormatImporter, ImportError> {
        let hint = path.extension().map(str::to_ascii_lowercase);
        let mut best = MatchConfidence::None;
        let mut winner: Option<&dyn FormatImporter> = None;
        let mut ties = Vec::new();
        for format in &self.formats {
            let score = format.can_read(header, hint.as_deref());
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

#[derive(Debug)]
pub struct ImportReport {
    pub scene: Scene,
    pub format: FormatInfo,
    pub diagnostics: Vec<Diagnostic>,
    pub loaded_assets: Vec<AssetPath>,
}

/// An import host. The facade supplies its enabled built-in formats.
#[derive(Default)]
pub struct Importer {
    registry: FormatRegistry,
    pub(crate) limits: ImportLimits,
    pub(crate) mode: ImportMode,
    options: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
    pub(crate) cancellation: CancellationToken,
    pub(crate) progress: Option<Box<ProgressCallback>>,
}

impl fmt::Debug for Importer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Importer")
            .field("registry", &self.registry)
            .field("limits", &self.limits)
            .field("mode", &self.mode)
            .field("option_count", &self.options.len())
            .field("cancellation", &self.cancellation)
            .field("has_progress_callback", &self.progress.is_some())
            .finish()
    }
}

impl Importer {
    pub fn new(registry: FormatRegistry) -> Self {
        Self {
            registry,
            ..Self::default()
        }
    }

    pub fn registry(&self) -> &FormatRegistry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut FormatRegistry {
        &mut self.registry
    }

    pub fn limits(&self) -> &ImportLimits {
        &self.limits
    }

    pub fn mode(&self) -> ImportMode {
        self.mode
    }

    /// Retrieves the configured option of type `T`, if present.
    pub fn option<T: 'static>(&self) -> Option<&T> {
        self.options.get(&TypeId::of::<T>())?.downcast_ref()
    }

    pub fn cancellation(&self) -> &CancellationToken {
        &self.cancellation
    }

    pub fn with_limits(mut self, limits: ImportLimits) -> Self {
        self.limits = limits;
        self
    }

    pub fn with_mode(mut self, mode: ImportMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_option<T: Any + Send + Sync>(mut self, option: T) -> Self {
        self.options.insert(TypeId::of::<T>(), Box::new(option));
        self
    }

    pub fn with_cancellation(mut self, token: CancellationToken) -> Self {
        self.cancellation = token;
        self
    }

    pub fn with_progress(
        mut self,
        callback: impl Fn(ProgressEvent<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.progress = Some(Box::new(callback));
        self
    }

    pub fn read_bytes(&self, name: &str, bytes: &[u8]) -> Result<ImportReport, ImportError> {
        let path = self.check_memory_input(name, bytes.len())?;
        self.run(None, &path, AssetHandle::Bytes(Arc::from(bytes)))
    }

    /// Imports shared primary bytes without copying the payload.
    ///
    /// Use [`Self::read_asset`] when the source needs an IO backend for sidecars.
    pub fn read_shared_bytes(
        &self,
        name: &str,
        bytes: Arc<[u8]>,
    ) -> Result<ImportReport, ImportError> {
        let path = self.check_memory_input(name, bytes.len())?;
        self.run(None, &path, AssetHandle::Bytes(bytes))
    }

    pub fn read_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<ImportReport, ImportError> {
        let handle = self.open_asset(io, path)?;
        self.run(Some(io), path, handle)
    }

    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    /// Opens a native asset whose filename can be represented without changing its components.
    pub fn read_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<ImportReport, ImportError> {
        let (io, name) = file_asset(path.as_ref())?;
        self.read_asset(&io, &name)
    }

    /// Lists scenes in an in-memory asset without importing it. The name supplies
    /// a format hint.
    pub fn list_scenes_bytes(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let path = self.check_memory_input(name, bytes.len())?;
        self.discover(None, &path, AssetHandle::Bytes(Arc::from(bytes)))
    }

    /// Lists scenes in an asset opened through the given IO backend without
    /// importing it.
    pub fn list_scenes_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let handle = self.open_asset(io, path)?;
        self.discover(Some(io), path, handle)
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

    fn check_memory_input(&self, name: &str, len: usize) -> Result<AssetPath, ImportError> {
        self.check_start()?;
        let len = len as u64;
        check_limit("file bytes", len, self.limits.max_file_bytes)?;
        check_limit("total bytes", len, self.limits.max_total_bytes)?;
        Ok(AssetPath::new(name)?)
    }

    fn check_start(&self) -> Result<(), ImportError> {
        crate::control::check_cancelled(&self.cancellation)?;
        ImportLimits::check_count("files", 1, self.limits.max_files)
    }

    fn open_asset(&self, io: &dyn AssetIo, path: &AssetPath) -> Result<AssetHandle, ImportError> {
        self.check_start()?;
        let opened = io.open(path);
        crate::control::check_cancelled(&self.cancellation)?;
        opened.map_err(|error| ImportError::asset(path, error))
    }

    fn probe<'a>(
        &'a self,
        io: Option<&'a dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
    ) -> Result<(&'a dyn FormatImporter, ImportContext<'a>), ImportError> {
        let mut context = ImportContext::new(self, io, path, handle)?;
        context.report_progress(Some(0.0), "probe")?;
        let mut buffer = [0; PROBE_BYTES];
        let importer = self.registry.select(path, context.header(&mut buffer)?)?;
        Ok((importer, context))
    }

    fn discover(
        &self,
        io: Option<&dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
    ) -> Result<Vec<SceneSummary>, ImportError> {
        let (importer, mut context) = self.probe(io, path, handle)?;
        context.report_progress(None, "parse")?;
        let result = importer.list_scenes(&mut context);
        context.check_cancelled()?;
        let scenes = result?;
        context.report_progress(Some(1.0), "complete")?;
        Ok(scenes)
    }

    fn run(
        &self,
        io: Option<&dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
    ) -> Result<ImportReport, ImportError> {
        let (importer, mut context) = self.probe(io, path, handle)?;
        let format = importer.info();
        #[cfg(feature = "tracing")]
        let _span = tracing::debug_span!("import asset", format = format.id).entered();
        context.report_progress(None, "parse")?;
        let result = importer.import(&mut context);
        context.check_cancelled()?;
        let scene = result?;
        self.limits.validate_scene(&scene)?;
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
            .with_option(42_u32);
        assert_eq!(importer.mode(), ImportMode::Strict);
        assert_eq!(importer.option::<u32>(), Some(&42));
        assert!(importer.option::<u64>().is_none());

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
