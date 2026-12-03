use std::borrow::Cow;
use std::cell::RefCell;
use std::io::{self, Write};
use std::path::Path;
use std::rc::Rc;

use baozi::export::{
    ExportContext, ExportFormatInfo, ExportRegistry, ExportSink, FormatExporter, GltfCompression,
    StagedExportAsset,
};
use baozi::scene::ValidationError;
use baozi::{ExportError, ExportErrorKind, ExportMode, ExportReport, Exporter, Scene, SharedBytes};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::{control::OperationControl, options};

pub(crate) struct ExportSettings {
    mode: ExportMode,
    compression: GltfCompression,
    max_diagnostics: usize,
    max_output_bytes: Option<u64>,
}

impl ExportSettings {
    pub fn parse(
        mode: &str,
        compression: Option<&Bound<'_, PyAny>>,
        max_diagnostics: usize,
        max_output_bytes: Option<u64>,
    ) -> PyResult<Self> {
        let mode = options::export_mode(mode)?;
        let value = compression.map(|value| value.extract::<Cow<'_, str>>());
        let compression = match value.as_ref().map(Result::as_deref) {
            None | Some(Ok("none")) => GltfCompression::None,
            Some(Ok("meshopt")) => GltfCompression::Meshopt,
            Some(_) => {
                return Err(PyValueError::new_err(
                    "compression must be 'none' or 'meshopt'",
                ));
            }
        };
        Ok(Self {
            mode,
            compression,
            max_diagnostics,
            max_output_bytes,
        })
    }

    fn exporter(&self) -> Exporter {
        Exporter::default()
            .with_mode(self.mode)
            .with_max_diagnostics(self.max_diagnostics)
            .with_option(self.compression)
    }

    pub fn bytes(
        &self,
        name: &str,
        scene: &Scene,
        control: &OperationControl,
    ) -> Result<(Vec<u8>, ExportReport), ExportError> {
        let exporter = control.exporter(self.exporter(), |_| true);
        let (bytes, report) = if let Some(limit) = self.max_output_bytes {
            let mut output = CappedOutput::new(limit);
            let result = exporter.export_to_writer(name, scene, &mut output);
            let report = output.check(result)?;
            let bytes = std::mem::take(&mut output.0.borrow_mut().primary);
            (bytes, report)
        } else {
            exporter.export_to_bytes(name, scene)?
        };
        if control.cancellation.is_cancelled() {
            return Err(ExportErrorKind::Cancelled.into());
        }
        Ok((bytes, report))
    }

    pub fn file(
        &self,
        path: &Path,
        scene: &Scene,
        control: &OperationControl,
    ) -> Result<ExportReport, ExportError> {
        let Some(limit) = self.max_output_bytes else {
            return control
                .exporter(self.exporter(), |_| true)
                .export_to_file(path, scene);
        };
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| ExportError::invalid_data("expected a UTF-8 output filename"))?;
        let output = CappedOutput::new(limit);
        let exporter = control.exporter(self.exporter(), |stage| !publication_stage(stage));
        let result = exporter.export_to_sink(name, scene, output.clone());
        let mut report = output.check(result)?;

        // Hand off already encoded assets to the native publisher so capped writes also
        // get atomic replacement, identical-sidecar reuse, and rollback on failure.
        let (primary, sidecars) = {
            let mut staged = output.0.borrow_mut();
            (
                std::mem::take(&mut staged.primary),
                std::mem::take(&mut staged.sidecars),
            )
        };
        let mut registry = ExportRegistry::new();
        registry.register(StagedAssets {
            format: report.format,
            primary,
            sidecars,
        })?;
        let published = control
            .exporter(Exporter::new(registry), publication_stage)
            .export_to_file(path, scene)?;
        report.written_sidecars = published.written_sidecars;
        Ok(report)
    }
}

fn publication_stage(stage: &str) -> bool {
    matches!(stage, "publish" | "complete")
}

struct Output {
    limit: u64,
    remaining: u64,
    exceeded: bool,
    primary: Vec<u8>,
    sidecars: Vec<(String, SharedBytes)>,
}

impl Output {
    fn charge(&mut self, bytes: usize) -> io::Result<()> {
        let Some(remaining) = self.remaining.checked_sub(bytes as u64) else {
            self.exceeded = true;
            return Err(io::Error::other("output byte budget exceeded"));
        };
        self.remaining = remaining;
        Ok(())
    }
}

#[derive(Clone)]
struct CappedOutput(Rc<RefCell<Output>>);

impl CappedOutput {
    fn new(limit: u64) -> Self {
        Self(Rc::new(RefCell::new(Output {
            limit,
            remaining: limit,
            exceeded: false,
            primary: Vec::new(),
            sidecars: Vec::new(),
        })))
    }

    fn check<T>(&self, result: Result<T, ExportError>) -> Result<T, ExportError> {
        let output = self.0.borrow();
        if output.exceeded {
            return Err(ExportError::unsupported(
                "export.limit_exceeded",
                format!("output bytes exceed the limit of {}", output.limit),
            ));
        }
        result
    }
}

impl Write for CappedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut output = self.0.borrow_mut();
        output.charge(bytes.len())?;
        let limit = usize::try_from(output.limit).unwrap_or(usize::MAX);
        let primary = &mut output.primary;
        let next = primary.len().saturating_add(bytes.len());
        if next > primary.capacity() {
            let capacity = primary.capacity().saturating_mul(2).max(next).min(limit);
            primary
                .try_reserve_exact(capacity - primary.len())
                .map_err(io::Error::other)?;
        }
        primary.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl ExportSink for CappedOutput {
    fn open_asset(&mut self, _name: &str) -> io::Result<Option<Box<dyn StagedExportAsset>>> {
        Ok(Some(Box::new(self.clone())))
    }

    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let mut output = self.0.borrow_mut();
        output.charge(bytes.len())?;
        output
            .sidecars
            .push((name.to_owned(), bytes.to_vec().into()));
        Ok(())
    }

    fn write_owned_asset(&mut self, name: String, bytes: Vec<u8>) -> io::Result<()> {
        self.write_shared_asset(name, bytes.into())
    }

    fn write_shared_asset(&mut self, name: String, bytes: SharedBytes) -> io::Result<()> {
        let mut output = self.0.borrow_mut();
        output.charge(bytes.len())?;
        output.sidecars.push((name, bytes));
        Ok(())
    }
}

impl StagedExportAsset for CappedOutput {
    fn commit(self: Box<Self>) -> io::Result<()> {
        Ok(())
    }
}

struct StagedAssets {
    format: ExportFormatInfo,
    primary: Vec<u8>,
    sidecars: Vec<(String, SharedBytes)>,
}

impl FormatExporter for StagedAssets {
    fn info(&self) -> ExportFormatInfo {
        self.format
    }

    fn validate_scene(&self, _scene: &Scene) -> Result<(), ValidationError> {
        // The actual encoder checked the scene before producing these assets.
        Ok(())
    }

    fn export(
        &self,
        _scene: &Scene,
        context: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        for (name, bytes) in &self.sidecars {
            context.stage_shared_sidecar(name, bytes.clone())?;
        }
        for block in self.primary.chunks(1024 * 1024) {
            context.check_cancelled()?;
            writer.write_all(block)?;
        }
        Ok(())
    }
}
