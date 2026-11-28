use std::io::Write;

use baozi::export::{ExportContext, ExportFormatInfo, FormatExporter};
use baozi::postprocess::{PassContext, PassStage, PostProcessError, PostProcessPass};
use baozi::{ExportError, Exporter, Pipeline, Scene};

struct TrimName;

impl PostProcessPass for TrimName {
    fn name(&self) -> &'static str {
        "trim_name"
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        if let Some(name) = &mut scene.name {
            *name = name.trim().to_owned();
        }
        Ok(())
    }
}

struct Summary;

impl FormatExporter for Summary {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo {
            id: "summary",
            name: "Scene summary",
            extensions: &["summary"],
        }
    }

    fn export(
        &self,
        scene: &Scene,
        context: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        let manifest = context.reserve_sidecar_name("scene", "txt");
        let name = scene.name.as_deref().unwrap_or_default();
        context.stage_sidecar(&manifest, || name.as_bytes().to_vec())?;
        writeln!(writer, "name={manifest}")?;
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut scene = Scene {
        name: Some(" Example asset ".into()),
        ..Scene::default()
    };
    Pipeline::new()
        .with_stage(PassStage::Finalize, TrimName)
        .run(&mut scene)?;
    let mut exporter = Exporter::default();
    exporter.register(Summary)?;
    let (assets, _) = exporter.export_to_memory("asset.summary", &scene)?;
    assert_eq!(assets.sidecars[0].1, b"Example asset");
    Ok(())
}
