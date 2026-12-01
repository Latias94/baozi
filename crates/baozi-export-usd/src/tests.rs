use std::io::{self, Write};
use std::sync::Mutex;

use baozi_core::Scene;
use baozi_export::{
    ExportContext, ExportError, ExportFormatInfo, ExportOptions, ExportRegistry, ExportReport,
    Exporter, FormatExporter,
};

use crate::UsdExporter;

pub(crate) fn exporter() -> Exporter {
    Exporter::new(ExportRegistry::new()).with_format(UsdExporter)
}

pub(crate) fn with_context(
    options: &ExportOptions,
    run: impl FnOnce(&mut ExportContext<'_>) -> Result<(), ExportError> + Send + 'static,
) -> Result<ExportReport, ExportError> {
    probe(move |ctx, _| run(ctx)).export_to_writer_with(
        "probe.usda",
        &Scene::default(),
        io::sink(),
        options,
    )
}

/// Runs a private encoder stage with a context supplied by the export engine.
pub(crate) fn probe(
    run: impl FnOnce(&mut ExportContext<'_>, &mut dyn Write) -> Result<(), ExportError> + Send + 'static,
) -> Exporter {
    Exporter::new(ExportRegistry::new()).with_format(ContextProbe(Mutex::new(Some(run))))
}

struct ContextProbe<F>(Mutex<Option<F>>);

impl<F> FormatExporter for ContextProbe<F>
where
    F: FnOnce(&mut ExportContext<'_>, &mut dyn Write) -> Result<(), ExportError> + Send + 'static,
{
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("probe", "Test probe", &["usda", "usdc", "usdz"])
    }

    fn export(
        &self,
        _scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        let run = self.0.lock().unwrap().take().expect("one export per probe");
        run(ctx, writer)
    }
}
