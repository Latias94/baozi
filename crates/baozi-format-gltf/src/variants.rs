use baozi_core::{MaterialVariant, Scene};
use baozi_import::{ImportContext, ImportError};
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::budget::DecodeBudget;
use crate::schema::{Document, Extensions, extension, metadata};

pub(crate) const NAME: &str = "KHR_materials_variants";

#[derive(Deserialize)]
struct Variants {
    variants: Vec<Variant>,
}

#[derive(Deserialize)]
struct Variant {
    name: String,
    extras: Option<Box<RawValue>>,
    extensions: Option<Extensions>,
}

pub(crate) fn read(
    doc: &Document,
    scene: &mut Scene,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let Some(root) = extension::<Variants>(doc.extensions.as_ref(), NAME)? else {
        return Ok(());
    };
    if root.variants.is_empty() {
        return Err(ImportError::invalid_data(format!("{NAME}: no variants")));
    }
    let mut variants = budget.array(root.variants.len(), "glTF material variants")?;
    for variant in root.variants {
        ctx.check_cancelled()?;
        let mut material_variant = MaterialVariant::default();
        material_variant.name = Some(variant.name);
        material_variant.metadata =
            metadata(variant.extras.as_deref(), variant.extensions.as_ref())?;
        variants.push(material_variant);
    }
    scene.material_variants = variants;
    Ok(())
}
