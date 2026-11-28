use baozi_import::{
    AssetDependency, AssetPath, DecodeBudget, DependencyKind, ImportContext, ImportError,
    ImportErrorKind, SceneSummary,
};

use crate::{
    Files, copy_text,
    layer::{Layer, Value, field, push},
    xform::checkpoint,
};

pub(crate) fn scenes(
    layer: &Layer<'_>,
    ctx: &ImportContext<'_>,
) -> Result<Vec<SceneSummary>, ImportError> {
    let name = field(&layer.fields, "defaultPrim")
        .and_then(Value::text)
        .map(|name| name.rsplit('/').next().unwrap_or(name))
        .map(|name| copy_text(name, ctx))
        .transpose()?;
    Ok(vec![SceneSummary {
        index: 0,
        name,
        is_default: true,
    }])
}

pub(crate) fn dependencies(
    layer: &Layer<'_>,
    files: &Files<'_>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Vec<AssetDependency>, ImportError> {
    if files.in_package() {
        return Ok(Vec::new());
    }
    let fields = layer
        .fields
        .iter()
        .chain(layer.prims.iter().flat_map(|prim| {
            prim.fields
                .iter()
                .chain(prim.properties.iter().flat_map(|property| &property.fields))
        }));
    let values = fields
        .map(|field| &field.value)
        .chain(layer.prims.iter().flat_map(|prim| {
            prim.properties
                .iter()
                .filter_map(|property| property.value.as_ref())
        }));
    let mut pending = Vec::new();
    let mut found = Vec::new();
    for (index, value) in values.enumerate() {
        checkpoint(index, ctx)?;
        push(&mut pending, value, budget)?;
        let mut count = 0;
        while let Some(value) = pending.pop() {
            checkpoint(count, ctx)?;
            count += 1;
            match value {
                Value::Asset(reference) => push(&mut found, reference.as_ref(), budget)?,
                Value::Reference(reference) => {
                    if let Some(reference) = &reference.asset {
                        push(&mut found, reference.as_ref(), budget)?;
                    }
                }
                Value::Array(items) | Value::Tuple(items) => {
                    for item in items {
                        push(&mut pending, item, budget)?;
                    }
                }
                Value::Dictionary(items) => {
                    for (_, item) in items {
                        push(&mut pending, item, budget)?;
                    }
                }
                _ => {}
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    let mut result = budget.array(found.len(), "OpenUSD dependency reports")?;
    for reference in found.into_iter().filter(|text| !text.is_empty()) {
        ctx.check_cancelled()?;
        let resolved = match files.resolve(reference, ctx) {
            Ok(path) => {
                ctx.reserve_bytes("OpenUSD dependency paths", path.as_str().len() as u64)?
                    .commit();
                Some(path)
            }
            Err(error)
                if matches!(
                    error.kind(),
                    ImportErrorKind::Asset { .. }
                        | ImportErrorKind::Reference { .. }
                        | ImportErrorKind::InvalidData { .. }
                ) =>
            {
                None
            }
            Err(error) => return Err(error),
        };
        let extension = resolved
            .as_ref()
            .and_then(AssetPath::extension)
            .or_else(|| reference.rsplit_once('.').map(|(_, extension)| extension));
        let kind = match extension.map(str::to_ascii_lowercase).as_deref() {
            Some(
                "png" | "jpg" | "jpeg" | "exr" | "avif" | "webp" | "ktx2" | "tga" | "tif" | "tiff",
            ) => DependencyKind::Image,
            Some("usda" | "usdc" | "usd" | "usdz") => DependencyKind::ModelPart,
            _ => DependencyKind::Other,
        };
        result.push(AssetDependency {
            reference: copy_text(reference, ctx)?,
            resolved,
            kind,
            required: kind == DependencyKind::ModelPart,
        });
    }
    Ok(result)
}
