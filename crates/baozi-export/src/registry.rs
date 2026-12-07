#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod file;

use std::fmt;
use std::io::{self, Write};

use baozi_core::{Scene, ValidationError};

use crate::options::check_cancelled;
use crate::util::is_output_filename;
use crate::{
    CancellationToken, ExportContext, ExportError, ExportErrorKind, ExportMode, ExportOption,
    ExportOptions, ExportReport, ExportSink, ExportedAssets, ProgressEvent, StagedExportAsset,
};

/// Identity and recognized filename extensions of a format plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExportFormatInfo {
    /// Stable ID used for explicit format selection.
    pub id: &'static str,
    /// Human-readable format name.
    pub name: &'static str,
    /// Filename extensions supported by this encoder, without leading dots.
    pub extensions: &'static [&'static str],
}

impl ExportFormatInfo {
    /// Describes an encoder with a stable ID and extensions without leading dots.
    pub const fn new(
        id: &'static str,
        name: &'static str,
        extensions: &'static [&'static str],
    ) -> Self {
        Self {
            id,
            name,
            extensions,
        }
    }
}

/// An encoder invoked on a structurally validated scene by [`Exporter`].
pub trait FormatExporter: Send + Sync + 'static {
    /// Describes the format and the filename extensions it handles.
    fn info(&self) -> ExportFormatInfo;

    /// Checks scene structure before encoding. A writer may admit channel conflicts that it
    /// resolves and diagnoses during projection, while retaining structural validation.
    ///
    /// # Errors
    ///
    /// Returns the first scene validation error.
    fn validate_scene(&self, scene: &Scene) -> Result<(), ValidationError> {
        scene.validate()
    }

    /// Encodes the primary asset into `writer` and stages any companions through `context`.
    /// The writer may report progress and return an I/O error if a callback cancels the export.
    fn export(
        &self,
        scene: &Scene,
        context: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError>;

    /// Returns the owned primary asset and stages companions through `context`.
    /// Override this when the encoder can reuse its working buffer as the output.
    /// An override can use [`ExportContext::report_progress`] to report encoding work directly.
    fn export_owned(
        &self,
        scene: &Scene,
        context: &mut ExportContext<'_>,
    ) -> Result<Vec<u8>, ExportError> {
        let mut bytes = Vec::new();
        context.with_progress_writer(&mut bytes, |context, writer| {
            self.export(scene, context, writer)
        })?;
        Ok(bytes)
    }
}

/// Registry of encoders with unique IDs and a single owner per filename extension.
#[derive(Default)]
pub struct ExportRegistry {
    formats: Vec<Box<dyn FormatExporter>>,
    routes: Vec<(&'static str, &'static str)>,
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
    ///
    /// Each extension must be nonempty and contain no dots.
    pub fn register(&mut self, exporter: impl FormatExporter) -> Result<(), ExportError> {
        let new = exporter.info();
        self.check_conflicts(new, false)?;
        self.install(Box::new(exporter));
        Ok(())
    }

    /// Registers an encoder and returns any previously registered encoder with the same ID.
    ///
    /// Extensions must satisfy the rules of [`Self::register`]. An error leaves the registry
    /// unchanged.
    pub fn replace(
        &mut self,
        exporter: impl FormatExporter,
    ) -> Result<Option<Box<dyn FormatExporter>>, ExportError> {
        let new = exporter.info();
        self.check_conflicts(new, true)?;
        Ok(self.install(Box::new(exporter)))
    }

    /// Removes the encoder with this ID and returns it if present.
    pub fn unregister(&mut self, id: &str) -> Option<Box<dyn FormatExporter>> {
        let index = self.position(id)?;
        self.routes.retain(|&(_, owner)| owner != id);
        Some(self.formats.remove(index))
    }

    /// Returns the encoder registered under this case-sensitive ID.
    pub fn get(&self, id: &str) -> Option<&dyn FormatExporter> {
        self.position(id).map(|index| self.formats[index].as_ref())
    }

    /// Lists registered encoders and their advertised capabilities in registration order.
    ///
    /// After [`Exporter::with_format`] transfers an extension, an earlier encoder
    /// may still advertise it here and can still be selected by ID.
    pub fn formats(&self) -> impl Iterator<Item = ExportFormatInfo> + '_ {
        self.formats.iter().map(|exporter| exporter.info())
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.formats().position(|format| format.id == id)
    }

    fn check_conflicts(
        &self,
        new: ExportFormatInfo,
        allow_same_id: bool,
    ) -> Result<(), ExportError> {
        if let Some(extension) = new
            .extensions
            .iter()
            .find(|extension| !valid_extension(extension))
        {
            return Err(ExportError::invalid_data(format!(
                "encoder {} has an invalid extension {extension:?}",
                new.id,
            )));
        }
        if (!allow_same_id && self.position(new.id).is_some())
            || new.extensions.iter().enumerate().any(|(index, extension)| {
                new.extensions[..index]
                    .iter()
                    .any(|earlier| earlier.eq_ignore_ascii_case(extension))
            })
            || new.extensions.iter().any(|ext| {
                self.extension_owner(ext)
                    .is_some_and(|owner| owner != new.id)
            })
        {
            return Err(ExportErrorKind::DuplicateFormat(new.id).into());
        }
        Ok(())
    }

    fn install(&mut self, exporter: Box<dyn FormatExporter>) -> Option<Box<dyn FormatExporter>> {
        let new = exporter.info();
        self.routes.retain(|&(extension, owner)| {
            owner != new.id
                && !new
                    .extensions
                    .iter()
                    .any(|ext| ext.eq_ignore_ascii_case(extension))
        });
        self.routes.extend(advertised_routes(new));
        match self.position(new.id) {
            Some(index) => Some(std::mem::replace(&mut self.formats[index], exporter)),
            None => {
                self.formats.push(exporter);
                None
            }
        }
    }

    fn extension_owner(&self, extension: &str) -> Option<&'static str> {
        self.routes
            .iter()
            .find(|(ext, _)| ext.eq_ignore_ascii_case(extension))
            .map(|&(_, id)| id)
    }

    fn select(&self, name: &str) -> Result<&dyn FormatExporter, ExportError> {
        name.rsplit_once('.')
            .and_then(|(_, extension)| self.extension_owner(extension))
            .and_then(|id| self.get(id))
            .ok_or_else(|| ExportErrorKind::UnknownFormat(name.to_owned()).into())
    }
}

fn advertised_routes(info: ExportFormatInfo) -> impl Iterator<Item = (&'static str, &'static str)> {
    info.extensions
        .iter()
        .enumerate()
        .filter(move |(index, extension)| {
            valid_extension(extension)
                && !info.extensions[..*index]
                    .iter()
                    .any(|earlier| earlier.eq_ignore_ascii_case(extension))
        })
        .map(move |(_, extension)| (*extension, info.id))
}

fn valid_extension(extension: &str) -> bool {
    !extension.is_empty() && !extension.contains('.')
}

/// Validates scenes and exports them with registered format plugins.
///
/// `Exporter::default()` registers the enabled built-in writers. Use [`Self::new`]
/// for a custom registry, or [`Self::register`] to add another encoder.
///
/// ```
/// # #[cfg(feature = "format-stl")]
/// # fn main() -> Result<(), baozi_export::ExportError> {
/// use baozi_core::Scene;
/// use baozi_export::Exporter;
///
/// let (assets, report) = Exporter::default().export_to_memory("scene.stl", &Scene::default())?;
/// assert_eq!(assets.primary_name, "scene.stl");
/// assert_eq!(report.format.id, "stl");
/// # Ok(())
/// # }
/// # #[cfg(not(feature = "format-stl"))]
/// # fn main() {}
/// ```
#[derive(Debug)]
pub struct Exporter {
    registry: ExportRegistry,
    options: ExportOptions,
}

impl Default for Exporter {
    fn default() -> Self {
        let formats: Vec<Box<dyn FormatExporter>> = vec![
            #[cfg(feature = "format-stl")]
            Box::new(crate::formats::StlExporter),
            #[cfg(feature = "format-obj")]
            Box::new(crate::formats::ObjExporter),
            #[cfg(feature = "format-ply")]
            Box::new(crate::formats::PlyExporter),
            #[cfg(feature = "format-urdf")]
            Box::new(crate::formats::UrdfExporter),
            #[cfg(feature = "format-mjcf")]
            Box::new(crate::formats::MjcfExporter),
        ];
        let routes = formats
            .iter()
            .flat_map(|format| advertised_routes(format.info()))
            .collect();
        Self::new(ExportRegistry { formats, routes })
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

    /// Adds an encoder or replaces the encoder registered under the same ID.
    ///
    /// The incoming encoder takes ownership of its valid filename extensions, ignoring
    /// ASCII case. Earlier encoders remain selectable by ID and by any extensions
    /// they still own. Removing the new encoder does not restore the old routes.
    /// Use [`Self::register`] to reject invalid extensions or conflicts instead.
    pub fn with_format(mut self, exporter: impl FormatExporter) -> Self {
        self.registry.install(Box::new(exporter));
        self
    }

    /// Returns the default policies and options for this exporter.
    pub fn options(&self) -> &ExportOptions {
        &self.options
    }

    /// Returns the default loss policy for this exporter.
    pub fn mode(&self) -> ExportMode {
        self.options.mode()
    }

    /// Returns the default maximum number of retained diagnostics per export.
    pub fn max_diagnostics(&self) -> usize {
        self.options.max_diagnostics()
    }

    /// Returns the default explicit encoder ID, or `None` to select by the output extension.
    pub fn format_id(&self) -> Option<&str> {
        self.options.format_id()
    }

    /// Returns the default option of type `T`, if configured.
    pub fn option<T: ExportOption>(&self) -> Option<&T> {
        self.options.option()
    }

    /// Returns the default cancellation token.
    pub fn cancellation(&self) -> &CancellationToken {
        self.options.cancellation()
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

    /// Limits the number of diagnostics retained by each export with default options.
    pub fn with_max_diagnostics(mut self, max_diagnostics: usize) -> Self {
        self.options = self.options.with_max_diagnostics(max_diagnostics);
        self
    }

    /// Selects a default encoder by ID instead of by the output extension.
    ///
    /// See [`ExportOptions::with_format_id`] for how the encoder uses the output name.
    pub fn with_format_id(mut self, format_id: impl Into<String>) -> Self {
        self.options = self.options.with_format_id(format_id);
        self
    }

    /// Clears any default explicit format ID so exports select by output extension.
    pub fn without_format_id(mut self) -> Self {
        self.options = self.options.without_format_id();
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
        let (format, context) = self.run(name, scene, false, options, &mut writer)?;
        options.report_progress(name, "complete", Some(1.0));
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

    /// Returns a self-contained asset with the supplied options in place of the defaults.
    pub fn export_to_bytes_with(
        &self,
        name: &str,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<(Vec<u8>, ExportReport), ExportError> {
        let (format, context, bytes) = self.run_owned(name, scene, false, options)?;
        options.report_progress(name, "complete", Some(1.0));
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

    /// Returns an owned asset bundle using the supplied options in place of the defaults.
    pub fn export_to_memory_with(
        &self,
        name: &str,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        let result = self.encode_assets(name, scene, options)?;
        check_cancelled(options.cancellation())?;
        options.report_progress(name, "complete", Some(1.0));
        Ok(result)
    }

    /// Exports named assets to a sink, publishing the sidecars before the primary.
    ///
    /// If [`ExportSink::open_asset`] supplies a staged writer, the exporter streams and
    /// flushes the primary into it before writing any sidecars. The exporter checks
    /// for cancellation through the last sidecar write. Once commit starts, its
    /// outcome is reported. Already written sidecars may remain on error or cancellation.
    ///
    /// Otherwise, the exporter encodes all assets before publication. Cancellation
    /// takes effect until the first sink write, after which the export reports the
    /// sink's actual outcome.
    pub fn export_to_sink(
        &self,
        name: &str,
        scene: &Scene,
        sink: impl ExportSink,
    ) -> Result<ExportReport, ExportError> {
        self.export_to_sink_with(name, scene, sink, &self.options)
    }

    /// Like [`Self::export_to_sink`], using the supplied options in place of the defaults.
    pub fn export_to_sink_with(
        &self,
        name: &str,
        scene: &Scene,
        mut sink: impl ExportSink,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        validate_asset_name(name)?;
        let (exporter, mut context) = self.prepare(name, scene, true, options)?;
        let primary_error = |source| asset_error(name, source);
        let primary = match sink.open_asset(name).map_err(primary_error)? {
            Some(mut writer) => {
                context.check_cancelled()?;
                encode_to_writer(
                    exporter,
                    scene,
                    &mut context,
                    &mut StagedWriter(writer.as_mut()),
                )
                .map_err(|error| {
                    error.map_io(|source| match source.downcast::<StagedWriteError>() {
                        Ok(source) => primary_error(source.0),
                        Err(source) => source.into(),
                    })
                })?;
                context.check_cancelled()?;
                writer.flush().map_err(primary_error)?;
                SinkPrimary::Staged(writer)
            }
            None => SinkPrimary::Owned(encode_owned(exporter, scene, &mut context)?),
        };
        context.check_cancelled()?;
        let sidecars = context.sidecars.take().unwrap_or_default();
        let mut report = context.into_report(exporter.info());
        options.report_progress(name, "publish", None);
        check_cancelled(options.cancellation())?;
        for (sidecar, bytes) in sidecars {
            match bytes {
                crate::context::SidecarBytes::Owned(bytes) => send(&mut sink, &sidecar, bytes)?,
                crate::context::SidecarBytes::Shared(bytes) => sink
                    .write_shared_asset(sidecar.clone(), bytes)
                    .map_err(|error| asset_error(&sidecar, error))?,
            }
            if matches!(primary, SinkPrimary::Staged(_)) {
                check_cancelled(options.cancellation())?;
            }
            report.written_sidecars.push(sidecar);
        }
        match primary {
            SinkPrimary::Owned(bytes) => send(&mut sink, name, bytes)?,
            SinkPrimary::Staged(writer) => writer.commit().map_err(primary_error)?,
        }
        options.report_progress(name, "complete", Some(1.0));
        Ok(report)
    }

    fn encode_assets(
        &self,
        name: &str,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        validate_asset_name(name)?;
        let (format, context, primary) = self.run_owned(name, scene, true, options)?;
        Ok(context.into_assets_and_report(format, primary))
    }

    fn run<'a>(
        &self,
        name: &'a str,
        scene: &Scene,
        sidecars: bool,
        options: &'a ExportOptions,
        writer: &mut dyn Write,
    ) -> Result<(ExportFormatInfo, ExportContext<'a>), ExportError> {
        let (exporter, mut context) = self.prepare(name, scene, sidecars, options)?;
        encode_to_writer(exporter, scene, &mut context, writer)?;
        Ok((exporter.info(), context))
    }

    fn run_owned<'a>(
        &self,
        name: &'a str,
        scene: &Scene,
        sidecars: bool,
        options: &'a ExportOptions,
    ) -> Result<(ExportFormatInfo, ExportContext<'a>, Vec<u8>), ExportError> {
        let (exporter, mut context) = self.prepare(name, scene, sidecars, options)?;
        let bytes = encode_owned(exporter, scene, &mut context)?;
        Ok((exporter.info(), context, bytes))
    }

    fn prepare<'a>(
        &self,
        name: &'a str,
        scene: &Scene,
        sidecars: bool,
        options: &'a ExportOptions,
    ) -> Result<(&dyn FormatExporter, ExportContext<'a>), ExportError> {
        check_cancelled(options.cancellation())?;
        options.report_progress(name, "validate", Some(0.0));
        check_cancelled(options.cancellation())?;
        let exporter = match options.format_id() {
            Some(id) => self
                .registry
                .get(id)
                .ok_or_else(|| ExportErrorKind::UnknownFormat(id.to_owned()).into()),
            None => self.registry.select(name),
        };
        if let Ok(exporter) = &exporter {
            scene.validate_with_policy(options.cancellation(), |scene| {
                exporter.validate_scene(scene)
            })?;
        } else {
            scene.validate_with_cancellation(options.cancellation())?;
        }
        let exporter = exporter?;
        let context = ExportContext::new(name, options, sidecars);
        context.report_progress("encode", None)?;
        context.check_cancelled()?;
        Ok((exporter, context))
    }
}

fn encode_to_writer(
    exporter: &dyn FormatExporter,
    scene: &Scene,
    context: &mut ExportContext<'_>,
    writer: &mut dyn Write,
) -> Result<(), ExportError> {
    let encoded = context.with_progress_writer(writer, |context, writer| {
        exporter.export(scene, context, writer)
    });
    context.check_cancelled()?;
    encoded?;
    context.report_progress("encode", Some(1.0))
}

fn encode_owned(
    exporter: &dyn FormatExporter,
    scene: &Scene,
    context: &mut ExportContext<'_>,
) -> Result<Vec<u8>, ExportError> {
    let encoded = exporter.export_owned(scene, context);
    context.check_cancelled()?;
    let bytes = encoded?;
    context.report_progress("encode", Some(1.0))?;
    Ok(bytes)
}

enum SinkPrimary {
    Owned(Vec<u8>),
    Staged(Box<dyn StagedExportAsset>),
}

struct StagedWriter<'a>(&'a mut dyn StagedExportAsset);

#[derive(Debug, thiserror::Error)]
#[error(transparent)]
struct StagedWriteError(io::Error);

impl StagedWriteError {
    fn mark(source: io::Error) -> io::Error {
        io::Error::new(source.kind(), Self(source))
    }
}

impl Write for StagedWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes).map_err(StagedWriteError::mark)
    }

    fn write_vectored(&mut self, bytes: &[io::IoSlice<'_>]) -> io::Result<usize> {
        self.0.write_vectored(bytes).map_err(StagedWriteError::mark)
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.write_all(bytes).map_err(StagedWriteError::mark)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush().map_err(StagedWriteError::mark)
    }
}

fn validate_asset_name(name: &str) -> Result<(), ExportError> {
    if !is_output_filename(name) {
        return Err(ExportError::invalid_data(
            "expected a sibling output filename",
        ));
    }
    Ok(())
}

fn send(sink: &mut impl ExportSink, name: &str, bytes: Vec<u8>) -> Result<(), ExportError> {
    sink.write_owned_asset(name.to_owned(), bytes)
        .map_err(|source| asset_error(name, source))
}

fn asset_error(name: impl Into<String>, source: io::Error) -> ExportError {
    ExportErrorKind::Asset {
        name: name.into(),
        source,
    }
    .into()
}
