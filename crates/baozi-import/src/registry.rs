use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;

use baozi_core::Scene;

use crate::context::PROBE_BYTES;
use crate::limits::check_limit;
use crate::{
    AssetHandle, AssetIo, AssetPath, CancellationToken, Diagnostic, FormatImporter, FormatInfo,
    ImportContext, ImportError, ImportErrorKind, ImportLimits, ImportMode, MatchConfidence,
    ProgressCallback, ProgressEvent,
};

#[derive(Default)]
pub struct FormatRegistry {
    formats: Vec<Box<dyn FormatImporter>>,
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
        self.check_start()?;
        check_limit("file bytes", bytes.len() as u64, self.limits.max_file_bytes)?;
        check_limit(
            "total bytes",
            bytes.len() as u64,
            self.limits.max_total_bytes,
        )?;
        let path = AssetPath::new(name)?;
        self.run(None, &path, AssetHandle::Bytes(Arc::from(bytes)))
    }

    pub fn read_asset(
        &self,
        io: &dyn AssetIo,
        path: &AssetPath,
    ) -> Result<ImportReport, ImportError> {
        self.check_start()?;
        let opened = io.open(path);
        self.cancellation.check()?;
        let handle = opened.map_err(|error| ImportError::asset(path, error))?;
        self.run(Some(io), path, handle)
    }

    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    /// Opens a native asset whose filename can be represented without changing its components.
    pub fn read_file(
        &self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<ImportReport, ImportError> {
        let path = path.as_ref();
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
        let root =
            std::path::absolute(root).map_err(|error| ImportError::asset(&asset_name, error))?;
        self.read_asset(&crate::FsAssetIo::new(root), &asset_name)
    }

    pub(crate) fn option<T: 'static>(&self) -> Option<&T> {
        self.options.get(&TypeId::of::<T>())?.downcast_ref()
    }

    fn check_start(&self) -> Result<(), ImportError> {
        self.cancellation.check()?;
        ImportLimits::check_count("files", 1, self.limits.max_files)
    }

    fn run(
        &self,
        io: Option<&dyn AssetIo>,
        path: &AssetPath,
        handle: AssetHandle,
    ) -> Result<ImportReport, ImportError> {
        let mut context = ImportContext::new(self, io, path, handle)?;
        context.report_progress(Some(0.0), "probe")?;
        let mut buffer = [0; PROBE_BYTES];
        let header = context.header(&mut buffer)?;
        let importer = self.registry.select(path, header)?;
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
