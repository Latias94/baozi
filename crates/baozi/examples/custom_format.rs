use baozi::import::{FormatImporter, FormatInfo, ImportContext};
use baozi::postprocess::{PassContext, PostProcessError, PostProcessPass};
use baozi::{ImportError, Importer, Pipeline, Scene};

struct Label;
impl FormatImporter for Label {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: "label",
            name: "Label scene",
            extensions: &["label"],
        }
    }

    fn import(&self, context: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = context.read_primary()?;
        let name = std::str::from_utf8(&bytes)
            .map_err(|error| ImportError::invalid_data(error.to_string()))?;
        Ok(Scene {
            name: Some(name.to_owned()),
            ..Scene::default()
        })
    }
}

struct Trim;
impl PostProcessPass for Trim {
    fn name(&self) -> &'static str {
        "trim"
    }
    fn run(&self, scene: &mut Scene, _: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        scene.name = scene.name.as_deref().map(str::trim).map(str::to_owned);
        Ok(())
    }
}

fn main() -> Result<(), ImportError> {
    let mut importer = Importer::default().with_postprocess(Pipeline::new().with(Trim));
    importer.register(Label)?;
    let report = importer.read_bytes("asset.label", b" Custom asset ")?;
    println!("{}", report.scene.name.as_deref().unwrap_or_default());
    Ok(())
}
