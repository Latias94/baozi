use baozi_import::{
    AssetDependency, AssetPath, DecodeBudget, DependencyKind, ImportContext, ImportError,
    ImportErrorKind, SceneSummary,
};

use crate::{
    Files, copy_text,
    layer::{Layer, Value, field, push},
    material::connected_image_filename,
    stage::Index,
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
    Ok(vec![SceneSummary::new(0, name, true)])
}

pub(crate) fn dependencies(
    layer: &Layer<'_>,
    files: &Files<'_>,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<Vec<AssetDependency>, ImportError> {
    if files.in_package() {
        return Ok(Vec::new());
    }
    let mut layers = Vec::new();
    let mut pending = Vec::new();
    let mut found = Vec::new();
    push(&mut layers, layer, budget)?;
    while let Some(layer) = layers.pop() {
        for field in &layer.fields {
            ctx.check_cancelled()?;
            push_dependency_value(&mut pending, &field.value, budget)?;
        }
        for prim in &layer.prims {
            ctx.check_cancelled()?;
            for field in &prim.fields {
                ctx.check_cancelled()?;
                push_dependency_value(&mut pending, &field.value, budget)?;
            }
            for property in &prim.properties {
                ctx.check_cancelled()?;
                if let Some(value) = &property.value {
                    push_dependency_value(&mut pending, value, budget)?;
                }
                for field in &property.fields {
                    ctx.check_cancelled()?;
                    push_dependency_value(&mut pending, &field.value, budget)?;
                }
            }
            for set in &prim.variant_sets {
                for variant in &set.variants {
                    ctx.check_cancelled()?;
                    push(&mut layers, &variant.layer, budget)?;
                }
            }
        }
        while let Some(value) = pending.pop() {
            ctx.check_cancelled()?;
            match value {
                Value::Asset(reference) => push(&mut found, reference.as_ref(), budget)?,
                Value::Reference(reference) => {
                    if let Some(reference) = &reference.asset {
                        push(&mut found, reference.as_ref(), budget)?;
                    }
                }
                Value::Array(items) | Value::Tuple(items) => {
                    for (row, item) in items.iter().enumerate() {
                        checkpoint(row, ctx)?;
                        push_dependency_value(&mut pending, item, budget)?;
                    }
                }
                Value::Dictionary(items) => {
                    for (row, (_, item)) in items.iter().enumerate() {
                        checkpoint(row, ctx)?;
                        push_dependency_value(&mut pending, item, budget)?;
                    }
                }
                _ => {}
            }
        }
        let mut prim_index = None;
        for (row, prim) in layer.prims.iter().enumerate() {
            checkpoint(row, ctx)?;
            if prim.type_name != "Shader"
                || !matches!(
                    prim.value("info:id").and_then(Value::text),
                    Some(
                        "ND_image_float"
                            | "ND_image_color3"
                            | "ND_image_color4"
                            | "ND_image_vector2"
                            | "ND_image_vector3"
                            | "ND_image_vector4"
                    )
                )
                || prim
                    .value("info:implementationSource")
                    .and_then(Value::text)
                    .is_some_and(|source| source != "id")
            {
                continue;
            }
            if let Some(file) = prim.property("inputs:file")
                && file.type_name == "string"
                && let Some(Value::Text(reference)) = &file.value
            {
                push(&mut found, reference.as_ref(), budget)?;
            }
            if prim.property("inputs:file.connect").is_some() {
                let index = match &mut prim_index {
                    Some(index) => index,
                    slot @ None => slot.insert(Index::new(layer, budget, ctx)?),
                };
                if let Some(reference) = connected_image_filename(row, index, files, ctx)? {
                    push(&mut found, reference, budget)?;
                }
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
        result.push(AssetDependency::new(
            copy_text(reference, ctx)?,
            resolved,
            kind,
            kind == DependencyKind::ModelPart,
        ));
    }
    Ok(result)
}

fn push_dependency_value<'a, 'data>(
    pending: &mut Vec<&'a Value<'data>>,
    value: &'a Value<'data>,
    budget: &DecodeBudget,
) -> Result<(), ImportError> {
    if matches!(
        value,
        Value::Asset(_)
            | Value::Reference(_)
            | Value::Array(_)
            | Value::Tuple(_)
            | Value::Dictionary(_)
    ) {
        push(pending, value, budget)?;
    }
    Ok(())
}
