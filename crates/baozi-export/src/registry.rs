use std::fmt;
use std::io::{self, Write};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
use std::{
    fs,
    io::{BufWriter, Read},
    path::Path,
};

use baozi_core::Scene;

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
use crate::SidecarPolicy;
use crate::options::check_cancelled;
use crate::util::is_output_filename;
use crate::{
    CancellationToken, ExportContext, ExportError, ExportErrorKind, ExportMode, ExportOption,
    ExportOptions, ExportReport, ExportSink, ExportedAssets, ProgressEvent,
};

/// Identity and recognized filename extensions of a format plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportFormatInfo {
    /// Stable ID used for explicit format selection.
    pub id: &'static str,
    /// Human-readable format name.
    pub name: &'static str,
    /// Filename extensions supported by this encoder, without leading dots.
    pub extensions: &'static [&'static str],
}

/// An encoder invoked on a structurally validated scene by [`Exporter`].
pub trait FormatExporter: Send + Sync + 'static {
    /// Describes the format and the filename extensions it handles.
    fn info(&self) -> ExportFormatInfo;

    /// Encodes the primary asset into `writer` and stages any companions through `context`.
    fn export(
        &self,
        scene: &Scene,
        context: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError>;

    /// Returns the owned primary asset and stages companions through `context`.
    /// Override this when the encoder can reuse its working buffer as the output.
    fn export_owned(
        &self,
        scene: &Scene,
        context: &mut ExportContext<'_>,
    ) -> Result<Vec<u8>, ExportError> {
        let mut bytes = Vec::new();
        self.export(scene, context, &mut bytes)?;
        Ok(bytes)
    }
}

/// Registry of encoders with unique IDs and filename extensions.
#[derive(Default)]
pub struct ExportRegistry {
    formats: Vec<Box<dyn FormatExporter>>,
}

impl fmt::Debug for ExportRegistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportRegistry")
            .field("formats", &self.formats().collect::<Vec<_>>())
            .finish()
    }
}

impl ExportRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an encoder. IDs and case-insensitive extensions must be unique.
    pub fn register(&mut self, exporter: impl FormatExporter) -> Result<(), ExportError> {
        let new = exporter.info();
        self.check_conflicts(new, None)?;
        self.formats.push(Box::new(exporter));
        Ok(())
    }

    /// Registers an encoder and returns any previously registered encoder with the same ID.
    ///
    /// Extensions remain unique across IDs. A conflict leaves the registry unchanged.
    pub fn replace(
        &mut self,
        exporter: impl FormatExporter,
    ) -> Result<Option<Box<dyn FormatExporter>>, ExportError> {
        let new = exporter.info();
        let replaced = self.position(new.id);
        self.check_conflicts(new, replaced)?;
        let exporter = Box::new(exporter);
        Ok(match replaced {
            Some(index) => Some(std::mem::replace(&mut self.formats[index], exporter)),
            None => {
                self.formats.push(exporter);
                None
            }
        })
    }

    /// Removes the encoder with this ID and returns it if present.
    pub fn unregister(&mut self, id: &str) -> Option<Box<dyn FormatExporter>> {
        let index = self.position(id)?;
        Some(self.formats.remove(index))
    }

    /// Returns the encoder registered under this case-sensitive ID.
    pub fn get(&self, id: &str) -> Option<&dyn FormatExporter> {
        self.position(id).map(|index| self.formats[index].as_ref())
    }

    /// Lists the registered encoders in registration order.
    pub fn formats(&self) -> impl Iterator<Item = ExportFormatInfo> + '_ {
        self.formats.iter().map(|exporter| exporter.info())
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.formats().position(|format| format.id == id)
    }

    fn check_conflicts(
        &self,
        new: ExportFormatInfo,
        replaced: Option<usize>,
    ) -> Result<(), ExportError> {
        if self.formats().enumerate().any(|(index, existing)| {
            replaced != Some(index)
                && (existing.id == new.id
                    || existing.extensions.iter().any(|ext| {
                        new.extensions
                            .iter()
                            .any(|candidate| candidate.eq_ignore_ascii_case(ext))
                    }))
        }) {
            return Err(ExportErrorKind::DuplicateFormat(new.id).into());
        }
        Ok(())
    }

    fn select(&self, name: &str) -> Result<&dyn FormatExporter, ExportError> {
        if let Some((_, extension)) = name.rsplit_once('.')
            && let Some(exporter) = self.formats.iter().find(|exporter| {
                exporter
                    .info()
                    .extensions
                    .iter()
                    .any(|ext| ext.eq_ignore_ascii_case(extension))
            })
        {
            return Ok(exporter.as_ref());
        }
        Err(ExportErrorKind::UnknownFormat(name.to_owned()).into())
    }
}

/// Validates scenes and exports them with registered format plugins.
///
/// `Exporter::default()` registers the enabled built-in plugins. Use [`Self::new`]
/// for a custom registry.
///
/// ```
/// # #[cfg(feature = "format-gltf")]
/// # fn main() -> Result<(), baozi_export::ExportError> {
/// use baozi_core::Scene;
/// use baozi_export::Exporter;
///
/// let (assets, report) = Exporter::default().export_to_memory("scene.gltf", &Scene::default())?;
/// assert_eq!(assets.primary_name, "scene.gltf");
/// assert_eq!(report.format.id, "gltf");
/// # Ok(())
/// # }
/// # #[cfg(not(feature = "format-gltf"))]
/// # fn main() {}
/// ```
#[derive(Debug)]
pub struct Exporter {
    registry: ExportRegistry,
    options: ExportOptions,
}

impl Default for Exporter {
    fn default() -> Self {
        let registry = ExportRegistry {
            formats: vec![
                #[cfg(feature = "format-gltf")]
                Box::new(crate::formats::GltfExporter),
                #[cfg(feature = "format-stl")]
                Box::new(crate::formats::StlExporter),
                #[cfg(feature = "format-obj")]
                Box::new(crate::formats::ObjExporter),
                #[cfg(feature = "format-ply")]
                Box::new(crate::formats::PlyExporter),
                #[cfg(feature = "format-3mf")]
                Box::new(crate::formats::ThreeMfExporter),
            ],
        };
        Self::new(registry)
    }
}

impl Exporter {
    /// Creates an exporter with the given registry and default options.
    pub fn new(registry: ExportRegistry) -> Self {
        Self {
            registry,
            options: ExportOptions::default(),
        }
    }

    /// Returns the registry used to select encoders.
    pub fn registry(&self) -> &ExportRegistry {
        &self.registry
    }

    /// Returns mutable access to the registry used to select encoders.
    pub fn registry_mut(&mut self) -> &mut ExportRegistry {
        &mut self.registry
    }

    /// Registers an additional encoder.
    pub fn register(&mut self, exporter: impl FormatExporter) -> Result<(), ExportError> {
        self.registry.register(exporter)
    }

    /// Returns the default policies and options for this exporter.
    pub fn options(&self) -> &ExportOptions {
        &self.options
    }

    /// Returns the default loss policy for this exporter.
    pub fn mode(&self) -> ExportMode {
        self.options.mode()
    }

    /// Returns the default option of type `T`, if configured.
    pub fn option<T: ExportOption>(&self) -> Option<&T> {
        self.options.option()
    }

    /// Sets the default options for exports that do not supply per-call options.
    pub fn with_options(mut self, options: ExportOptions) -> Self {
        self.options = options;
        self
    }

    /// Sets the default loss policy.
    pub fn with_mode(mut self, mode: ExportMode) -> Self {
        self.options = self.options.with_mode(mode);
        self
    }

    /// Sets a default option, replacing any existing value of its type.
    pub fn with_option<T: ExportOption>(mut self, option: T) -> Self {
        self.options = self.options.with_option(option);
        self
    }

    /// Uses the supplied token for exports that use this exporter's default options.
    pub fn with_cancellation(mut self, token: CancellationToken) -> Self {
        self.options = self.options.with_cancellation(token);
        self
    }

    /// Installs a progress callback in this exporter's default options.
    pub fn with_progress(
        mut self,
        callback: impl Fn(ProgressEvent<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.options = self.options.with_progress(callback);
        self
    }

    /// Writes a single asset. A late encoding, cancellation, or I/O error may leave a partial stream.
    pub fn export_to_writer(
        &self,
        name: &str,
        scene: &Scene,
        writer: impl Write,
    ) -> Result<ExportReport, ExportError> {
        self.export_to_writer_with(name, scene, writer, &self.options)
    }

    /// Writes a single asset using the supplied options in place of this exporter's defaults.
    pub fn export_to_writer_with(
        &self,
        name: &str,
        scene: &Scene,
        mut writer: impl Write,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        let (format, context) = self.run(name, scene, false, None, options, &mut writer)?;
        context.report_progress("complete", Some(1.0));
        Ok(context.into_report(format))
    }

    /// Returns a self-contained asset and its diagnostics.
    pub fn export_to_bytes(
        &self,
        name: &str,
        scene: &Scene,
    ) -> Result<(Vec<u8>, ExportReport), ExportError> {
        self.export_to_bytes_with(name, scene, &self.options)
    }

    /// Returns a self-contained asset using the encoder registered under `format_id`.
    pub fn export_to_bytes_as(
        &self,
        format_id: &str,
        name: &str,
        scene: &Scene,
    ) -> Result<(Vec<u8>, ExportReport), ExportError> {
        self.encode_bytes(name, scene, Some(format_id), &self.options)
    }

    /// Returns a self-contained asset with the supplied options in place of the defaults.
    pub fn export_to_bytes_with(
        &self,
        name: &str,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<(Vec<u8>, ExportReport), ExportError> {
        self.encode_bytes(name, scene, None, options)
    }

    fn encode_bytes(
        &self,
        name: &str,
        scene: &Scene,
        format_id: Option<&str>,
        options: &ExportOptions,
    ) -> Result<(Vec<u8>, ExportReport), ExportError> {
        let (format, context, bytes) = self.run_owned(name, scene, false, format_id, options)?;
        context.report_progress("complete", Some(1.0));
        Ok((bytes, context.into_report(format)))
    }

    /// Returns an owned primary asset, its sidecars, and the export report.
    pub fn export_to_memory(
        &self,
        name: &str,
        scene: &Scene,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        self.export_to_memory_with(name, scene, &self.options)
    }

    /// Returns an owned asset bundle using the encoder registered under `format_id`.
    pub fn export_to_memory_as(
        &self,
        format_id: &str,
        name: &str,
        scene: &Scene,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        self.export_memory(name, scene, Some(format_id), &self.options)
    }

    /// Returns an owned asset bundle using the supplied options in place of the defaults.
    pub fn export_to_memory_with(
        &self,
        name: &str,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        self.export_memory(name, scene, None, options)
    }

    fn export_memory(
        &self,
        name: &str,
        scene: &Scene,
        format_id: Option<&str>,
        options: &ExportOptions,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        let result = self.encode_assets(name, scene, format_id, options)?;
        check_cancelled(options.cancellation())?;
        options.report_progress(name, "complete", Some(1.0));
        Ok(result)
    }

    /// Encodes all assets before writing them to the sink, starting with the sidecars.
    ///
    /// Cancellation takes effect until the first sink write. After that, the export
    /// reports the sink's actual outcome.
    pub fn export_to_sink(
        &self,
        name: &str,
        scene: &Scene,
        sink: impl ExportSink,
    ) -> Result<ExportReport, ExportError> {
        self.export_to_sink_with(name, scene, sink, &self.options)
    }

    /// Encodes and writes assets to the sink with the supplied options in place of the defaults.
    pub fn export_to_sink_with(
        &self,
        name: &str,
        scene: &Scene,
        mut sink: impl ExportSink,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        let (assets, report) = self.encode_assets(name, scene, None, options)?;
        options.report_progress(name, "publish", None);
        check_cancelled(options.cancellation())?;
        for (name, bytes) in assets.sidecars {
            send(&mut sink, name, bytes)?;
        }
        send(&mut sink, assets.primary_name, assets.primary)?;
        options.report_progress(name, "complete", Some(1.0));
        Ok(report)
    }

    fn encode_assets(
        &self,
        name: &str,
        scene: &Scene,
        format_id: Option<&str>,
        options: &ExportOptions,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        if !is_output_filename(name) {
            return Err(ExportError::invalid_data(
                "expected a sibling output filename",
            ));
        }
        let (format, context, primary) = self.run_owned(name, scene, true, format_id, options)?;
        Ok(context.into_assets_and_report(format, primary))
    }

    /// Writes the primary asset and any sibling resources to a native directory.
    ///
    /// The primary is staged on the first nonempty write or after successful empty encoding.
    /// Existing sidecars are reused when their contents are identical. Set [`SidecarPolicy::Overwrite`]
    /// to replace conflicting regular sidecar files by atomic rename.
    /// File publication and rollback are serialized within the process. Coordinate separate
    /// processes writing to the same directory. On failure, the exporter attempts to restore
    /// replaced sidecars and remove newly created sidecars. A failed restore leaves the original
    /// in a `.baozi-sidecar-*` directory alongside the output.
    /// Cancellation is honored through staging and reuse checks until the first sidecar is
    /// created or replaced. If no sidecar changes, cancellation is checked immediately before
    /// publishing the primary.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn export_to_file(
        &self,
        path: impl AsRef<Path>,
        scene: &Scene,
    ) -> Result<ExportReport, ExportError> {
        self.export_to_file_with(path, scene, &self.options)
    }

    /// Exports native files using the encoder registered under `format_id`.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn export_to_file_as(
        &self,
        format_id: &str,
        path: impl AsRef<Path>,
        scene: &Scene,
    ) -> Result<ExportReport, ExportError> {
        self.export_file(path.as_ref(), scene, Some(format_id), &self.options)
    }

    /// Exports native files with the supplied options in place of the defaults.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn export_to_file_with(
        &self,
        path: impl AsRef<Path>,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        self.export_file(path.as_ref(), scene, None, options)
    }

    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    fn export_file(
        &self,
        path: &Path,
        scene: &Scene,
        format_id: Option<&str>,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        let raw_filename = path
            .as_os_str()
            .as_encoded_bytes()
            .rsplit(|&byte| std::path::is_separator(char::from(byte)))
            .next();
        if matches!(raw_filename, Some(b"" | b".")) {
            return Err(ExportError::invalid_data(
                "expected an output filename without a trailing separator or dot component",
            ));
        }
        let name = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .ok_or_else(|| ExportError::invalid_data("expected a UTF-8 output filename"))?;
        if !is_output_filename(name) {
            return Err(ExportError::invalid_data(
                "expected a sibling output filename",
            ));
        }
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let (format, mut context) = self.prepare(name, scene, true, format_id, options)?;
        let mut primary = StagedPrimary {
            path,
            directory,
            file: None,
        };
        let encoded = format
            .export(scene, &mut context, &mut primary)
            .and_then(|()| context.check_cancelled());
        let primary = primary.finish(name, encoded)?;
        context.report_progress("publish", None);
        let policy = options
            .option::<SidecarPolicy>()
            .copied()
            .unwrap_or_default();
        publish_files(
            directory,
            context.sidecars.as_deref().unwrap_or_default(),
            context.cancellation(),
            |name, bytes, checkpoint| persist_sibling(directory, name, bytes, policy, checkpoint),
            || {
                primary
                    .persist(path)
                    .map(|_| ())
                    .map_err(|error| asset_error(name, error.error))
            },
        )?;
        context.report_progress("complete", Some(1.0));
        Ok(context.into_report(format.info()))
    }

    fn run<'a>(
        &self,
        name: &'a str,
        scene: &Scene,
        sidecars: bool,
        format_id: Option<&str>,
        options: &'a ExportOptions,
        writer: &mut dyn Write,
    ) -> Result<(ExportFormatInfo, ExportContext<'a>), ExportError> {
        let (exporter, mut context) = self.prepare(name, scene, sidecars, format_id, options)?;
        exporter.export(scene, &mut context, writer)?;
        context.check_cancelled()?;
        Ok((exporter.info(), context))
    }

    fn run_owned<'a>(
        &self,
        name: &'a str,
        scene: &Scene,
        sidecars: bool,
        format_id: Option<&str>,
        options: &'a ExportOptions,
    ) -> Result<(ExportFormatInfo, ExportContext<'a>, Vec<u8>), ExportError> {
        let (exporter, mut context) = self.prepare(name, scene, sidecars, format_id, options)?;
        let bytes = exporter.export_owned(scene, &mut context)?;
        context.check_cancelled()?;
        Ok((exporter.info(), context, bytes))
    }

    fn prepare<'a>(
        &self,
        name: &'a str,
        scene: &Scene,
        sidecars: bool,
        format_id: Option<&str>,
        options: &'a ExportOptions,
    ) -> Result<(&dyn FormatExporter, ExportContext<'a>), ExportError> {
        check_cancelled(options.cancellation())?;
        options.report_progress(name, "validate", Some(0.0));
        check_cancelled(options.cancellation())?;
        scene.validate().map_err(ExportErrorKind::Validation)?;
        check_cancelled(options.cancellation())?;
        let exporter = match format_id {
            Some(id) => self
                .registry
                .get(id)
                .ok_or_else(|| ExportErrorKind::UnknownFormat(id.to_owned()))?,
            None => self.registry.select(name)?,
        };
        let context = ExportContext::new(name, options, sidecars);
        context.report_progress("encode", None);
        context.check_cancelled()?;
        Ok((exporter, context))
    }
}

fn send(sink: &mut impl ExportSink, name: String, bytes: Vec<u8>) -> Result<(), ExportError> {
    let label = name.clone();
    sink.write_owned_asset(name, bytes)
        .map_err(|source| asset_error(label, source))
}

fn asset_error(name: impl Into<String>, source: io::Error) -> ExportError {
    ExportErrorKind::Asset {
        name: name.into(),
        source,
    }
    .into()
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
struct StagedPrimary<'a> {
    path: &'a Path,
    directory: &'a Path,
    file: Option<io::Result<BufWriter<tempfile::NamedTempFile>>>,
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
impl StagedPrimary<'_> {
    fn open(path: &Path, directory: &Path) -> io::Result<BufWriter<tempfile::NamedTempFile>> {
        if path
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_dir())
        {
            return Err(io::ErrorKind::IsADirectory.into());
        }
        tempfile::NamedTempFile::new_in(directory).map(BufWriter::new)
    }

    fn finish(
        self,
        name: &str,
        encoded: Result<(), ExportError>,
    ) -> Result<tempfile::NamedTempFile, ExportError> {
        let writer = match (encoded, self.file) {
            (Err(error), Some(Err(source))) if matches!(error.kind(), ExportErrorKind::Io(_)) => {
                return Err(asset_error(name, source));
            }
            (Err(error), _) => return Err(error),
            (Ok(()), Some(file)) => file,
            (Ok(()), None) => Self::open(self.path, self.directory),
        }
        .map_err(|source| asset_error(name, source))?;
        writer
            .into_inner()
            .map_err(|error| asset_error(name, error.into_error()))
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
impl Write for StagedPrimary<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let file = match &mut self.file {
            Some(file @ Ok(_)) => file,
            slot => slot.insert(Self::open(self.path, self.directory)),
        };
        match file {
            Ok(writer) => writer.write(bytes),
            Err(error) => Err(error.kind().into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.file {
            Some(Ok(writer)) => writer.flush(),
            _ => Ok(()),
        }
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
enum SidecarChange {
    Created,
    Replaced(SidecarBackup),
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
struct SidecarBackup {
    directory: tempfile::TempDir,
    path: std::path::PathBuf,
    #[cfg(windows)]
    clear_readonly: bool,
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
impl SidecarBackup {
    fn keep(&mut self) {
        self.directory.disable_cleanup(true);
        #[cfg(windows)]
        {
            self.clear_readonly = false;
        }
    }
}

#[cfg(all(feature = "fs", windows))]
impl Drop for SidecarBackup {
    #[allow(clippy::permissions_set_readonly_false)] // This implementation is Windows-only.
    fn drop(&mut self) {
        if self.clear_readonly
            && let Ok(metadata) = fs::symlink_metadata(&self.path)
            && check_regular_sidecar(&metadata).is_ok()
        {
            let mut permissions = metadata.permissions();
            if permissions.readonly() {
                permissions.set_readonly(false);
                let _ = fs::set_permissions(&self.path, permissions);
            }
        }
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
fn publish_files(
    directory: &Path,
    sidecars: &[(String, Vec<u8>)],
    cancellation: &CancellationToken,
    persist_sidecar: impl Fn(
        &str,
        &[u8],
        &dyn Fn() -> Result<(), ExportError>,
    ) -> Result<Option<SidecarChange>, ExportError>,
    publish_primary: impl FnOnce() -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    use std::sync::{Mutex, PoisonError};

    static PUBLICATION: Mutex<()> = Mutex::new(());
    // A competing export must wait until these sidecars are safe to reuse.
    let _publication = PUBLICATION.lock().unwrap_or_else(PoisonError::into_inner);
    let mut changes = Vec::with_capacity(sidecars.len());
    let commit = (|| {
        for (name, bytes) in sidecars {
            let checkpoint = || {
                if changes.is_empty() {
                    check_cancelled(cancellation)
                } else {
                    Ok(())
                }
            };
            if let Some(change) = persist_sidecar(name, bytes, &checkpoint)? {
                changes.push((name, change));
            }
        }
        if changes.is_empty() {
            check_cancelled(cancellation)?;
        }
        publish_primary()
    })();
    if commit.is_err() {
        for (name, change) in changes.into_iter().rev() {
            let path = directory.join(name);
            match change {
                SidecarChange::Created => {
                    let _ = fs::remove_file(path);
                }
                SidecarChange::Replaced(mut backup) => {
                    if fs::rename(&backup.path, path).is_err() {
                        // Retain the original for recovery if the restore fails.
                        backup.keep();
                    }
                }
            }
        }
    }
    commit
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
const FILE_CHUNK_BYTES: usize = 1024 * 1024;

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
fn persist_sibling(
    directory: &Path,
    name: &str,
    bytes: &[u8],
    policy: SidecarPolicy,
    checkpoint: &dyn Fn() -> Result<(), ExportError>,
) -> Result<Option<SidecarChange>, ExportError> {
    let write_error = |source| asset_error(name, source);
    checkpoint()?;
    let mut staged = tempfile::NamedTempFile::new_in(directory).map_err(write_error)?;
    for chunk in bytes.chunks(FILE_CHUNK_BYTES) {
        checkpoint()?;
        staged.write_all(chunk).map_err(write_error)?;
    }
    checkpoint()?;

    let path = directory.join(name);
    let tempfile::PersistError {
        file: staged,
        error,
    } = match staged.persist_noclobber(&path) {
        Ok(_) => return Ok(Some(SidecarChange::Created)),
        Err(error) => error,
    };
    checkpoint()?;
    if error.kind() != io::ErrorKind::AlreadyExists {
        return Err(write_error(error));
    }
    let metadata = path.symlink_metadata().map_err(write_error)?;
    if !metadata.is_file() {
        return Err(write_error(error));
    }
    if metadata.len() == bytes.len() as u64 && sidecar_matches(&path, name, bytes, checkpoint)? {
        return Ok(None);
    }
    if policy == SidecarPolicy::ReuseIdentical {
        return Err(write_error(error));
    }

    checkpoint()?;
    let backup = backup_sidecar(directory, &path, name, checkpoint)?;
    checkpoint()?;
    staged
        .persist(path)
        .map_err(|error| write_error(error.error))?;
    Ok(Some(SidecarChange::Replaced(backup)))
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
fn sidecar_matches(
    path: &Path,
    name: &str,
    bytes: &[u8],
    checkpoint: &dyn Fn() -> Result<(), ExportError>,
) -> Result<bool, ExportError> {
    let read_error = |source| asset_error(name, source);
    let (mut file, metadata) = open_regular_sidecar(path, true).map_err(read_error)?;
    if metadata.len() != bytes.len() as u64 {
        return Ok(false);
    }
    let mut buffer = [0; 8192];
    for chunk in bytes.chunks(buffer.len()) {
        checkpoint()?;
        file.read_exact(&mut buffer[..chunk.len()])
            .map_err(read_error)?;
        if chunk != &buffer[..chunk.len()] {
            return Ok(false);
        }
    }
    checkpoint()?;
    match file.read_exact(&mut buffer[..1]) {
        Err(eof) if eof.kind() == io::ErrorKind::UnexpectedEof => Ok(true),
        Err(source) => Err(read_error(source)),
        Ok(()) => Ok(false),
    }
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
fn open_regular_sidecar(path: &Path, read_contents: bool) -> io::Result<(fs::File, fs::Metadata)> {
    let mut options = fs::OpenOptions::new();
    options.read(read_contents);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        if !read_contents {
            options.access_mode(0);
        }
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    check_regular_sidecar(&metadata)?;
    Ok((file, metadata))
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
fn check_regular_sidecar(metadata: &fs::Metadata) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
    }
    if !metadata.is_file() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    Ok(())
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
fn backup_sidecar(
    directory: &Path,
    path: &Path,
    name: &str,
    checkpoint: &dyn Fn() -> Result<(), ExportError>,
) -> Result<SidecarBackup, ExportError> {
    let backup_error = |source| asset_error(name, source);
    let metadata = path.symlink_metadata().map_err(backup_error)?;
    check_regular_sidecar(&metadata).map_err(backup_error)?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".baozi-sidecar-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let directory = builder.tempdir_in(directory).map_err(backup_error)?;
    let backup = SidecarBackup {
        path: directory.path().join(name),
        directory,
        #[cfg(windows)]
        clear_readonly: false,
    };
    #[cfg(unix)]
    if fs::hard_link(path, &backup.path).is_ok() {
        use std::os::unix::fs::MetadataExt;

        let saved = fs::symlink_metadata(&backup.path).map_err(backup_error)?;
        check_regular_sidecar(&saved).map_err(backup_error)?;
        if saved.dev() != metadata.dev() || saved.ino() != metadata.ino() {
            return Err(backup_error(io::ErrorKind::AlreadyExists.into()));
        }
        return Ok(backup);
    }
    #[cfg(windows)]
    if !metadata.permissions().readonly() {
        let (original, actual) = open_regular_sidecar(path, false).map_err(backup_error)?;
        if !actual.permissions().readonly() && fs::hard_link(path, &backup.path).is_ok() {
            let (saved, _) = open_regular_sidecar(&backup.path, false).map_err(backup_error)?;
            let original = same_file::Handle::from_file(original).map_err(backup_error)?;
            let saved = same_file::Handle::from_file(saved).map_err(backup_error)?;
            if original != saved {
                return Err(backup_error(io::ErrorKind::AlreadyExists.into()));
            }
            return Ok(backup);
        }
    }

    let (mut original, metadata) = open_regular_sidecar(path, true).map_err(backup_error)?;
    #[cfg(windows)]
    let mut backup = backup;
    let mut saved = fs::File::create_new(&backup.path).map_err(backup_error)?;
    let chunk_bytes = FILE_CHUNK_BYTES as u64;
    loop {
        checkpoint()?;
        let copied =
            io::copy(&mut (&mut original).take(chunk_bytes), &mut saved).map_err(backup_error)?;
        if copied < chunk_bytes {
            break;
        }
    }
    let permissions = metadata.permissions();
    #[cfg(windows)]
    {
        // Only an independent backup may have its readonly bit cleared during cleanup.
        backup.clear_readonly = permissions.readonly();
    }
    saved.set_permissions(permissions).map_err(backup_error)?;
    Ok(backup)
}

#[cfg(all(test, feature = "fs", not(target_family = "wasm")))]
mod tests {
    use std::{fs, io, sync::mpsc, thread, time::Duration};

    use super::{
        CancellationToken, ExportErrorKind, SidecarChange, SidecarPolicy, persist_sibling,
        publish_files,
    };

    #[cfg(unix)]
    #[test]
    fn the_sidecar_readers_reject_symlinks_at_open_time() {
        use std::os::unix::fs::symlink;

        use super::{backup_sidecar, sidecar_matches};

        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("target.bin");
        let sidecar = folder.path().join("sidecar.bin");
        fs::write(&target, b"original").unwrap();
        symlink(&target, &sidecar).unwrap();

        let checkpoint = || Ok(());
        assert!(sidecar_matches(&sidecar, "sidecar.bin", b"original", &checkpoint).is_err());
        assert!(backup_sidecar(folder.path(), &sidecar, "sidecar.bin", &checkpoint).is_err());
        assert_eq!(folder.path().read_dir().unwrap().count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn overwrites_an_unreadable_sidecar_when_its_size_differs() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sidecar.bin");
        fs::write(&path, b"original").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o0)).unwrap();

        assert!(matches!(
            persist_sibling(
                folder.path(),
                "sidecar.bin",
                b"new",
                SidecarPolicy::Overwrite,
                &|| Ok(()),
            )
            .unwrap(),
            Some(SidecarChange::Replaced(_))
        ));
        assert_eq!(fs::read(path).unwrap(), b"new");
        assert_eq!(folder.path().read_dir().unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn readonly_backup_cleanup_keeps_the_original_readonly() {
        use super::backup_sidecar;

        let folder = tempfile::tempdir().unwrap();
        let original = folder.path().join("sidecar.bin");
        fs::write(&original, b"original").unwrap();
        let original_permissions = fs::metadata(&original).unwrap().permissions();
        let mut permissions = original_permissions.clone();
        permissions.set_readonly(true);
        fs::set_permissions(&original, permissions).unwrap();

        let backup = backup_sidecar(folder.path(), &original, "sidecar.bin", &|| Ok(())).unwrap();
        drop(backup);
        let readonly = fs::metadata(&original).unwrap().permissions().readonly();
        fs::set_permissions(&original, original_permissions).unwrap();
        assert!(readonly);
        assert_eq!(folder.path().read_dir().unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn rollback_restores_the_original_file_and_its_alternate_stream() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sidecar.bin");
        let stream = folder.path().join("sidecar.bin:retained");
        fs::write(&path, b"original").unwrap();
        if let Err(error) = fs::write(&stream, b"alternate stream") {
            // The test directory can be on a filesystem without named streams.
            if matches!(error.raw_os_error(), Some(1 | 50 | 87 | 123)) {
                return;
            }
            panic!("could not create alternate stream: {error}");
        }

        let error = publish_files(
            folder.path(),
            &[("sidecar.bin".into(), b"new".to_vec())],
            &CancellationToken::new(),
            |name, bytes, checkpoint| {
                persist_sibling(
                    folder.path(),
                    name,
                    bytes,
                    SidecarPolicy::Overwrite,
                    checkpoint,
                )
            },
            || {
                assert_eq!(fs::read(&path).unwrap(), b"new");
                Err(io::Error::other("primary commit failed").into())
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("primary commit failed"));
        assert_eq!(fs::read(path).unwrap(), b"original");
        assert_eq!(fs::read(stream).unwrap(), b"alternate stream");
        assert_eq!(folder.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn cancellation_after_reusing_sidecar_preserves_existing_files() {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path();
        let primary = directory.join("model.gltf");
        let sidecar = directory.join("shared.bin");
        fs::write(&primary, b"old primary").unwrap();
        fs::write(&sidecar, b"geometry").unwrap();
        let cancellation = CancellationToken::new();

        let error = publish_files(
            directory,
            &[("shared.bin".into(), b"geometry".to_vec())],
            &cancellation,
            |name, bytes, checkpoint| {
                let change =
                    persist_sibling(directory, name, bytes, SidecarPolicy::Overwrite, checkpoint)?;
                assert!(change.is_none());
                cancellation.cancel();
                Ok(change)
            },
            || {
                fs::write(&primary, b"new primary")?;
                Ok(())
            },
        )
        .unwrap_err();

        assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
        assert_eq!(fs::read(primary).unwrap(), b"old primary");
        assert_eq!(fs::read(sidecar).unwrap(), b"geometry");
        assert_eq!(directory.read_dir().unwrap().count(), 2);
    }

    #[test]
    fn cancellation_after_replacing_sidecar_reports_the_commit_outcome() {
        for fail_primary in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let directory = folder.path();
            let existing = directory.join("existing.bin");
            let new = directory.join("new.bin");
            let primary = directory.join("model.gltf");
            fs::write(&existing, b"old sidecar").unwrap();
            fs::write(&primary, b"old primary").unwrap();
            let cancellation = CancellationToken::new();

            let result = publish_files(
                directory,
                &[
                    ("existing.bin".into(), b"replacement".to_vec()),
                    ("new.bin".into(), b"new sidecar".to_vec()),
                ],
                &cancellation,
                |name, bytes, checkpoint| {
                    let change = persist_sibling(
                        directory,
                        name,
                        bytes,
                        SidecarPolicy::Overwrite,
                        checkpoint,
                    )?;
                    if matches!(change, Some(SidecarChange::Replaced(_))) {
                        cancellation.cancel();
                    }
                    Ok(change)
                },
                || {
                    assert_eq!(fs::read(&existing).unwrap(), b"replacement");
                    assert_eq!(fs::read(&new).unwrap(), b"new sidecar");
                    if fail_primary {
                        return Err(io::Error::other("injected primary commit failure").into());
                    }
                    fs::write(&primary, b"new primary")?;
                    Ok(())
                },
            );

            if fail_primary {
                assert!(matches!(result.unwrap_err().kind(), ExportErrorKind::Io(_)));
                assert_eq!(fs::read(&existing).unwrap(), b"old sidecar");
                assert_eq!(fs::read(&primary).unwrap(), b"old primary");
                assert!(!new.exists());
                assert_eq!(directory.read_dir().unwrap().count(), 2);
            } else {
                result.unwrap();
                assert_eq!(fs::read(&existing).unwrap(), b"replacement");
                assert_eq!(fs::read(&primary).unwrap(), b"new primary");
                assert_eq!(fs::read(&new).unwrap(), b"new sidecar");
                assert_eq!(directory.read_dir().unwrap().count(), 3);
            }
        }
    }

    #[test]
    fn failed_sidecar_restore_retains_the_original() {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path();
        let sidecar = directory.join("sidecar.bin");
        fs::write(&sidecar, b"original").unwrap();

        let error = publish_files(
            directory,
            &[("sidecar.bin".into(), b"replacement".to_vec())],
            &CancellationToken::new(),
            |name, bytes, checkpoint| {
                persist_sibling(directory, name, bytes, SidecarPolicy::Overwrite, checkpoint)
            },
            || {
                fs::remove_file(&sidecar)?;
                fs::create_dir(&sidecar)?;
                Err(io::Error::other("injected primary commit failure").into())
            },
        )
        .unwrap_err();

        assert!(matches!(error.kind(), ExportErrorKind::Io(_)));
        assert!(sidecar.is_dir());
        let backup = directory
            .read_dir()
            .unwrap()
            .map(|entry| entry.unwrap())
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".baozi-sidecar-")
            })
            .unwrap();
        assert_eq!(
            fs::read(backup.path().join("sidecar.bin")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn rollback_preserves_sidecar_for_a_competing_export() {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path();
        let sidecars = &[("shared.bin".into(), b"geometry".to_vec())];
        let persist_sidecar = |name: &str, bytes: &[u8], checkpoint: &dyn Fn() -> _| {
            persist_sibling(
                directory,
                name,
                bytes,
                SidecarPolicy::ReuseIdentical,
                checkpoint,
            )
        };
        thread::scope(|scope| {
            let (published, primary_waiting) = mpsc::channel();
            let (release, allowed_to_fail) = mpsc::channel();
            let failing = scope.spawn(move || {
                publish_files(
                    directory,
                    sidecars,
                    &CancellationToken::new(),
                    persist_sidecar,
                    || {
                        published.send(()).unwrap();
                        allowed_to_fail.recv().unwrap();
                        Err(io::Error::other("injected primary commit failure").into())
                    },
                )
            });
            primary_waiting.recv().unwrap();

            let (starting, contender_ready) = mpsc::channel();
            let (completed, contender_done) = mpsc::channel();
            let successful = scope.spawn(move || {
                starting.send(()).unwrap();
                let result = publish_files(
                    directory,
                    sidecars,
                    &CancellationToken::new(),
                    persist_sidecar,
                    || {
                        fs::write(directory.join("second.gltf"), b"shared.bin")?;
                        Ok(())
                    },
                );
                completed.send(()).unwrap();
                result
            });
            contender_ready.recv().unwrap();
            let completed_during_first_commit = contender_done
                .recv_timeout(Duration::from_millis(200))
                .is_ok();
            release.send(()).unwrap();
            assert!(failing.join().unwrap().is_err());
            successful.join().unwrap().unwrap();
            assert!(!completed_during_first_commit);
            assert_eq!(
                fs::read(directory.join("second.gltf")).unwrap(),
                b"shared.bin"
            );
            assert_eq!(fs::read(directory.join("shared.bin")).unwrap(), b"geometry");
        });
    }
}
