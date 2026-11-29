#[cfg(all(feature = "fs", not(target_family = "wasm")))]
mod file;

use std::fmt;
use std::io::{self, Write};

use baozi_core::Scene;

use crate::options::check_cancelled;
use crate::util::is_output_filename;
use crate::{
    CancellationToken, ExportContext, ExportError, ExportErrorKind, ExportMode, ExportOption,
    ExportOptions, ExportReport, ExportSink, ExportedAssets, ProgressEvent,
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

    /// Adds an encoder or replaces the encoder registered under the same ID.
    ///
    /// An extension conflict with a different ID leaves the registry unchanged.
    /// Use [`ExportRegistry::replace`] through [`Self::registry_mut`] to handle that error.
    pub fn with_format(mut self, exporter: impl FormatExporter) -> Self {
        drop(self.registry.replace(exporter));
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

    /// Returns a self-contained asset with the supplied options in place of the defaults.
    pub fn export_to_bytes_with(
        &self,
        name: &str,
        scene: &Scene,
        options: &ExportOptions,
    ) -> Result<(Vec<u8>, ExportReport), ExportError> {
        let (format, context, bytes) = self.run_owned(name, scene, false, options)?;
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
        let (assets, report) = self.encode_assets(name, scene, options)?;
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
        options: &ExportOptions,
    ) -> Result<(ExportedAssets, ExportReport), ExportError> {
        if !is_output_filename(name) {
            return Err(ExportError::invalid_data(
                "expected a sibling output filename",
            ));
        }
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
        exporter.export(scene, &mut context, writer)?;
        context.check_cancelled()?;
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
        let bytes = exporter.export_owned(scene, &mut context)?;
        context.check_cancelled()?;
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
        scene.validate().map_err(ExportErrorKind::Validation)?;
        check_cancelled(options.cancellation())?;
        let exporter = match options.format_id() {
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
