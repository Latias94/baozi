use std::error::Error;
use std::io::{self, Write};

use baozi::{AssetPath, CancellationToken, DependencyKind};
use serde::ser::{SerializeSeq, Serializer as _};
use serde_json::{Serializer, Value, json};

use crate::{Listing, importer};

pub(crate) fn list_scenes(
    args: Listing,
    cancellation: &CancellationToken,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let scenes = importer(args.strict, cancellation)
        .list_scenes_file(&args.input)
        .map_err(|error| format!("list scenes {}: {error}", args.input.display()))?;
    if args.json {
        write_json(
            out,
            scenes.iter().map(|scene| {
                json!({
                    "index": scene.index,
                    "name": scene.name,
                    "is_default": scene.is_default,
                })
            }),
        )?;
    } else {
        for scene in scenes {
            let name = scene.name.as_deref().unwrap_or("(unnamed)");
            let default = if scene.is_default { " [default]" } else { "" };
            writeln!(out, "{}\t{name}{default}", scene.index)?;
        }
    }
    Ok(())
}

pub(crate) fn list_dependencies(
    args: Listing,
    cancellation: &CancellationToken,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let deps = importer(args.strict, cancellation)
        .list_dependencies_file(&args.input)
        .map_err(|error| format!("list dependencies {}: {error}", args.input.display()))?;
    if args.json {
        write_json(
            out,
            deps.iter().map(|dep| {
                json!({
                    "kind": kind(dep.kind),
                    "reference": dep.reference,
                    "resolved": dep.resolved.as_ref().map(AssetPath::as_str),
                    "required": dep.required,
                })
            }),
        )?;
    } else {
        for dep in deps {
            let required = if dep.required { "required" } else { "optional" };
            let resolved = dep
                .resolved
                .as_ref()
                .map_or("(unresolved)", AssetPath::as_str);
            writeln!(
                out,
                "{}\t{required}\t{}\t{resolved}",
                kind(dep.kind),
                dep.reference
            )?;
        }
    }
    Ok(())
}

fn kind(kind: DependencyKind) -> &'static str {
    match kind {
        DependencyKind::Buffer => "buffer",
        DependencyKind::MaterialLibrary => "material_library",
        DependencyKind::Image => "image",
        DependencyKind::ModelPart => "model_part",
        _ => "other",
    }
}

fn write_json(out: &mut impl Write, records: impl Iterator<Item = Value>) -> io::Result<()> {
    let mut writer = Serializer::pretty(&mut *out);
    let mut array = writer.serialize_seq(None)?;
    for record in records {
        array.serialize_element(&record)?;
    }
    array.end()?;
    writeln!(out)
}
