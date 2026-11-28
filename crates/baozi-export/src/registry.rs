use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::io::{self, Write};

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
use std::{io::BufWriter, path::Path};

use baozi_core::Scene;

use crate::formats::{GltfExporter, ObjExporter, PlyExporter, StlExporter};
use crate::{ExportError, ExportErrorKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportFormatInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExportMode {
    /// Report representation losses and export the supported data.
    #[default]
    Lenient,
    /// Reject representation losses as unsupported features.
    Strict,
}

/// Shared export policy and one format-specific option per Rust type.
#[derive(Default)]
pub struct ExportOptions {
    mode: ExportMode,
    options: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
}

impl fmt::Debug for ExportOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExportOptions")
            .field("mode", &self.mode)
            .field("option_count", &self.options.len())
            .finish()
    }
}

impl ExportOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mode(&self) -> ExportMode {
        self.mode
    }

    pub fn option<T: 'static>(&self) -> Option<&T> {
        self.options.get(&TypeId::of::<T>())?.downcast_ref()
    }

    pub fn with_mode(mut self, mode: ExportMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_option<T: Any + Send + Sync>(mut self, option: T) -> Self {
        self.options.insert(TypeId::of::<T>(), Box::new(option));
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportDiagnostic {
    pub code: &'static str,
    pub message: String,
}

impl fmt::Display for ExportDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "warning[{}]: {}", self.code, self.message)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportReport {
    pub format: ExportFormatInfo,
    pub diagnostics: Vec<ExportDiagnostic>,
    /// Names of the resources written alongside the primary asset.
    pub written_sidecars: Vec<String>,
}

/// Receives the named assets produced by a multi-file export.
///
/// The exporter passes sibling filenames, writes sidecars first, and stops on
/// the first I/O error. A sink controls replacement and cleanup of its outputs.
pub trait ExportSink {
    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()>;
}

impl<F> ExportSink for F
where
    F: FnMut(&str, &[u8]) -> io::Result<()>,
{
    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self(name, bytes)
    }
}

/// Policy and output details for a single export invocation.
pub struct ExportContext<'a> {
    name: &'a str,
    sidecar_stem: String,
    options: &'a ExportOptions,
    diagnostics: Vec<ExportDiagnostic>,
    sidecars: Option<Vec<(String, Vec<u8>)>>,
}

impl ExportContext<'_> {
    pub fn name(&self) -> &str {
        self.name
    }

    pub fn mode(&self) -> ExportMode {
        self.options.mode()
    }

    pub fn option<T: 'static>(&self) -> Option<&T> {
        self.options.option()
    }

    pub fn supports_sidecars(&self) -> bool {
        self.sidecars.is_some()
    }

    /// Suggested portable stem for companion files relative to the primary asset.
    pub fn sidecar_stem(&self) -> &str {
        &self.sidecar_stem
    }

    /// Records an unsupported representation in Lenient mode or rejects it in Strict mode.
    pub fn warn_loss(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
    ) -> Result<(), ExportError> {
        let message = message.into();
        if self.mode() == ExportMode::Strict {
            return Err(ExportErrorKind::UnsupportedFeature { code, message }.into());
        }
        let diagnostic = ExportDiagnostic { code, message };
        if !self.diagnostics.contains(&diagnostic) {
            self.diagnostics.push(diagnostic);
        }
        Ok(())
    }

    /// Stages a sidecar with a unique portable ASCII filename.
    pub fn write_sidecar(&mut self, name: &str, bytes: &[u8]) -> Result<(), ExportError> {
        self.stage_sidecar(name, || bytes.to_vec())
    }

    pub(crate) fn stage_sidecar(
        &mut self,
        name: &str,
        bytes: impl FnOnce() -> Vec<u8>,
    ) -> Result<(), ExportError> {
        if !portable_sidecar(name) || self.name.eq_ignore_ascii_case(name) {
            return Err(
                ExportErrorKind::InvalidData(format!("invalid sidecar filename {name:?}")).into(),
            );
        }
        let sidecars =
            self.sidecars
                .as_mut()
                .ok_or_else(|| ExportErrorKind::UnsupportedFeature {
                    code: "export.sidecars",
                    message: "this output requires a sidecar sink".into(),
                })?;
        if sidecars
            .iter()
            .any(|(existing, _)| existing.eq_ignore_ascii_case(name))
        {
            return Err(ExportErrorKind::InvalidData(format!(
                "duplicate sidecar filename {name:?}"
            ))
            .into());
        }
        sidecars.push((name.to_owned(), bytes()));
        Ok(())
    }
}

/// An encoder invoked on a structurally validated scene by [`Exporter`].
pub trait FormatExporter: Send + Sync + 'static {
    fn info(&self) -> ExportFormatInfo;

    fn export(
        &self,
        scene: &Scene,
        context: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError>;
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
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, exporter: impl FormatExporter) -> Result<(), ExportError> {
        let new = exporter.info();
        if self.formats().any(|existing| {
            existing.id == new.id
                || existing.extensions.iter().any(|ext| {
                    new.extensions
                        .iter()
                        .any(|candidate| candidate.eq_ignore_ascii_case(ext))
                })
        }) {
            return Err(ExportErrorKind::DuplicateFormat(new.id).into());
        }
        self.formats.push(Box::new(exporter));
        Ok(())
    }

    pub fn formats(&self) -> impl Iterator<Item = ExportFormatInfo> + '_ {
        self.formats.iter().map(|exporter| exporter.info())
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

/// Validates and exports scenes using the encoder selected by the output extension.
#[derive(Debug)]
pub struct Exporter {
    registry: ExportRegistry,
    options: ExportOptions,
}

impl Default for Exporter {
    fn default() -> Self {
        let mut exporter = Self::new(ExportRegistry::new());
        exporter.registry.formats = vec![
            Box::new(GltfExporter),
            Box::new(StlExporter),
            Box::new(ObjExporter),
            Box::new(PlyExporter),
        ];
        exporter
    }
}

impl Exporter {
    pub fn new(registry: ExportRegistry) -> Self {
        Self {
            registry,
            options: ExportOptions::default(),
        }
    }

    pub fn registry(&self) -> &ExportRegistry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut ExportRegistry {
        &mut self.registry
    }

    pub fn options(&self) -> &ExportOptions {
        &self.options
    }

    pub fn with_options(mut self, options: ExportOptions) -> Self {
        self.options = options;
        self
    }

    pub fn with_mode(mut self, mode: ExportMode) -> Self {
        self.options = self.options.with_mode(mode);
        self
    }

    pub fn with_option<T: Any + Send + Sync>(mut self, option: T) -> Self {
        self.options = self.options.with_option(option);
        self
    }

    /// Writes a single asset. A late encoding or writer error may leave a partial stream.
    pub fn export_to_writer(
        &self,
        name: &str,
        scene: &Scene,
        mut writer: impl Write,
    ) -> Result<ExportReport, ExportError> {
        let (format, context) = self.run(name, scene, false, &mut writer)?;
        Ok(report(format, context))
    }

    /// Returns a self-contained asset and its diagnostics.
    pub fn export_to_bytes(
        &self,
        name: &str,
        scene: &Scene,
    ) -> Result<(Vec<u8>, ExportReport), ExportError> {
        let mut bytes = Vec::new();
        let report = self.export_to_writer(name, scene, &mut bytes)?;
        Ok((bytes, report))
    }

    /// Encodes the asset and any sidecars before delivering them to the sink.
    pub fn export_to_sink(
        &self,
        name: &str,
        scene: &Scene,
        mut sink: impl ExportSink,
    ) -> Result<ExportReport, ExportError> {
        if !filename(name) {
            return Err(
                ExportErrorKind::InvalidData("expected a sibling output filename".into()).into(),
            );
        }
        let mut primary = Vec::new();
        let (format, context) = self.run(name, scene, true, &mut primary)?;
        for (name, bytes) in context.sidecars.iter().flatten() {
            send(&mut sink, name, bytes)?;
        }
        send(&mut sink, name, &primary)?;
        Ok(report(format, context))
    }

    /// Writes the primary asset and any sibling resources to a native directory.
    /// The primary is staged on the first nonempty write or after successful empty encoding.
    /// Existing sidecars are reused when their contents are identical.
    /// File publication and rollback are serialized within the process. If publication fails,
    /// the exporter attempts to remove sidecars created by this call.
    #[cfg(all(feature = "fs", not(target_family = "wasm")))]
    pub fn export_to_file(
        &self,
        path: impl AsRef<Path>,
        scene: &Scene,
    ) -> Result<ExportReport, ExportError> {
        let path = path.as_ref();
        let raw_filename = path
            .as_os_str()
            .as_encoded_bytes()
            .rsplit(|&byte| std::path::is_separator(char::from(byte)))
            .next();
        if matches!(raw_filename, Some(b"" | b".")) {
            return Err(ExportErrorKind::InvalidData(
                "expected an output filename without a trailing separator or dot component".into(),
            )
            .into());
        }
        let name = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .ok_or_else(|| {
                ExportErrorKind::InvalidData("expected a UTF-8 output filename".into())
            })?;
        if !filename(name) {
            return Err(
                ExportErrorKind::InvalidData("expected a sibling output filename".into()).into(),
            );
        }
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let (format, mut context) = self.prepare(name, scene, true)?;
        let mut primary = StagedPrimary {
            path,
            directory,
            file: None,
        };
        let encoded = format.export(scene, &mut context, &mut primary);
        let primary = primary.finish(name, encoded)?;
        publish_files(
            directory,
            context.sidecars.as_deref().unwrap_or_default(),
            || {
                primary
                    .persist(path)
                    .map(|_| ())
                    .map_err(|error| asset_error(name, error.error))
            },
        )?;
        Ok(report(format.info(), context))
    }

    fn run<'a>(
        &'a self,
        name: &'a str,
        scene: &Scene,
        sidecars: bool,
        writer: &mut dyn Write,
    ) -> Result<(ExportFormatInfo, ExportContext<'a>), ExportError> {
        let (exporter, mut context) = self.prepare(name, scene, sidecars)?;
        exporter.export(scene, &mut context, writer)?;
        Ok((exporter.info(), context))
    }

    fn prepare<'a>(
        &'a self,
        name: &'a str,
        scene: &Scene,
        sidecars: bool,
    ) -> Result<(&'a dyn FormatExporter, ExportContext<'a>), ExportError> {
        scene.validate().map_err(ExportErrorKind::Validation)?;
        let exporter = self.registry.select(name)?;
        let context = ExportContext {
            name,
            sidecar_stem: sidecar_stem(name),
            options: &self.options,
            diagnostics: Vec::new(),
            sidecars: sidecars.then(Vec::new),
        };
        Ok((exporter, context))
    }
}

fn report(format: ExportFormatInfo, context: ExportContext<'_>) -> ExportReport {
    ExportReport {
        format,
        diagnostics: context.diagnostics,
        written_sidecars: context
            .sidecars
            .into_iter()
            .flatten()
            .map(|(name, _)| name)
            .collect(),
    }
}

fn send(sink: &mut impl ExportSink, name: &str, bytes: &[u8]) -> Result<(), ExportError> {
    sink.write_asset(name, bytes)
        .map_err(|source| asset_error(name, source))
}

fn asset_error(name: &str, source: io::Error) -> ExportError {
    ExportErrorKind::Asset {
        name: name.into(),
        source,
    }
    .into()
}

fn filename(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', '\0', ':'])
}

fn portable_sidecar(name: &str) -> bool {
    if !filename(name)
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem
                .as_bytes()
                .get(3..)
                .is_some_and(|suffix| matches!(suffix, [b'1'..=b'9'])))
}

fn sidecar_stem(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let stem = stem.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut stem: String = stem
        .chars()
        .take(120)
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if stem.is_empty() || !portable_sidecar(&stem) {
        stem.insert_str(0, "asset_");
    }
    stem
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
fn publish_files(
    directory: &std::path::Path,
    sidecars: &[(String, Vec<u8>)],
    publish_primary: impl FnOnce() -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    use std::sync::{Mutex, PoisonError};

    static PUBLICATION: Mutex<()> = Mutex::new(());
    let mut created = Vec::with_capacity(sidecars.len());
    // A competing export must wait until these sidecars are safe to reuse.
    let _publication = PUBLICATION.lock().unwrap_or_else(PoisonError::into_inner);
    let commit = (|| {
        for (name, bytes) in sidecars {
            if write_sibling(directory, name, bytes).map_err(|source| asset_error(name, source))? {
                created.push(name);
            }
        }
        publish_primary()
    })();
    if commit.is_err() {
        for name in created.into_iter().rev() {
            let _ = std::fs::remove_file(directory.join(name));
        }
    }
    commit
}

#[cfg(all(feature = "fs", not(target_family = "wasm")))]
fn write_sibling(directory: &std::path::Path, name: &str, bytes: &[u8]) -> io::Result<bool> {
    use std::io::Read as _;

    let path = directory.join(name);
    let mut staged = tempfile::NamedTempFile::new_in(directory)?;
    staged.write_all(bytes)?;
    match staged.persist_noclobber(&path).map_err(|error| error.error) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let metadata = path.symlink_metadata()?;
            if !metadata.is_file() || metadata.len() != bytes.len() as u64 {
                return Err(error);
            }
            let mut file = std::fs::File::open(path)?;
            let metadata = file.metadata()?;
            if !metadata.is_file() || metadata.len() != bytes.len() as u64 {
                return Err(error);
            }
            let mut buffer = [0; 8192];
            for chunk in bytes.chunks(buffer.len()) {
                file.read_exact(&mut buffer[..chunk.len()])?;
                if chunk != &buffer[..chunk.len()] {
                    return Err(error);
                }
            }
            match file.read_exact(&mut buffer[..1]) {
                Err(eof) if eof.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
                Err(source) => Err(source),
                Ok(()) => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

#[cfg(all(test, feature = "fs", not(target_family = "wasm")))]
mod tests {
    use std::{fs, io, sync::mpsc, thread, time::Duration};

    use super::publish_files;

    #[test]
    fn rollback_preserves_sidecar_for_a_competing_export() {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path();
        let sidecars = &[("shared.bin".into(), b"geometry".to_vec())];
        thread::scope(|scope| {
            let (published, primary_waiting) = mpsc::channel();
            let (release, allowed_to_fail) = mpsc::channel();
            let failing = scope.spawn(move || {
                publish_files(directory, sidecars, || {
                    published.send(()).unwrap();
                    allowed_to_fail.recv().unwrap();
                    Err(io::Error::other("injected primary commit failure").into())
                })
            });
            primary_waiting.recv().unwrap();

            let (starting, contender_ready) = mpsc::channel();
            let (completed, contender_done) = mpsc::channel();
            let successful = scope.spawn(move || {
                starting.send(()).unwrap();
                let result = publish_files(directory, sidecars, || {
                    fs::write(directory.join("second.gltf"), b"shared.bin")?;
                    Ok(())
                });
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
