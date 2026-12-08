//! Discover source scene names and external dependencies without importing geometry.

use std::error::Error;
use std::io::Write;

use baozi::{AssetPath, CancellationToken, DependencyKind};
use serde_json::json;

use super::{importer, recipe_input};
use crate::cli::{InspectArgs, is_recipe};
use crate::output::OutputContext;

pub(super) fn list_scenes(
    args: &InspectArgs,
    cancellation: &CancellationToken,
    out: &mut OutputContext,
) -> Result<(), Box<dyn Error>> {
    if is_recipe(&args.input) {
        let path = args.input.canonicalize()?;
        recipe_input::dependency_references(
            &path,
            &recipe_input::param_pairs(&args.params)?,
            cancellation,
        )?;
        if args.json {
            out.json(&json!([{"index":0, "name": "Default", "is_default":true}]))?;
        } else if !out.quiet() {
            writeln!(out.stdout(), "0\tDefault [default]")?;
        }
        return Ok(());
    }
    let scenes = importer(
        args.import.strict,
        None,
        Default::default(),
        None,
        cancellation,
    )
    .list_scenes_file(&args.input)
    .map_err(|error| format!("list scenes {}: {error}", args.input.display()))?;
    if args.json {
        out.json_array(scenes.iter().map(|scene| {
            json!({
                "index": scene.index,
                "name": scene.name,
                "is_default": scene.is_default,
            })
        }))?;
    } else if !out.quiet() {
        let out = out.stdout();
        for scene in scenes {
            let name = scene.name.as_deref().unwrap_or("(unnamed)");
            let default = if scene.is_default { " [default]" } else { "" };
            writeln!(out, "{}\t{name}{default}", scene.index)?;
        }
    }
    Ok(())
}

pub(super) fn list_dependencies(
    args: &InspectArgs,
    cancellation: &CancellationToken,
    out: &mut OutputContext,
) -> Result<(), Box<dyn Error>> {
    if is_recipe(&args.input) {
        let path = args.input.canonicalize()?;
        let refs = recipe_input::dependency_references(
            &path,
            &recipe_input::param_pairs(&args.params)?,
            cancellation,
        )?;
        let modules = refs.modules.into_iter().map(|path| {
            let reference = path.to_string_lossy().replace('\\', "/");
            ("module", reference.clone(), Some(reference), true)
        });
        let assets = [
            (DependencyKind::ModelPart, refs.model_parts),
            (DependencyKind::Image, refs.images),
        ]
        .into_iter()
        .flat_map(|(dependency_kind, refs)| {
            refs.into_iter().map(move |reference| {
                let resolved = AssetPath::new(&reference)
                    .ok()
                    .map(|path| path.as_str().to_owned());
                (kind(dependency_kind), reference, resolved, true)
            })
        });
        return write_dependencies(modules.chain(assets), args.json, out);
    }
    let deps = importer(
        args.import.strict,
        None,
        Default::default(),
        None,
        cancellation,
    )
    .list_dependencies_file(&args.input)
    .map_err(|error| format!("list dependencies {}: {error}", args.input.display()))?;
    write_dependencies(
        deps.iter().map(|dep| {
            (
                kind(dep.kind),
                dep.reference.as_str(),
                dep.resolved.as_ref().map(AssetPath::as_str),
                dep.required,
            )
        }),
        args.json,
        out,
    )
}

fn write_dependencies<S: AsRef<str>>(
    entries: impl Iterator<Item = (&'static str, S, Option<S>, bool)>,
    json_output: bool,
    out: &mut OutputContext,
) -> Result<(), Box<dyn Error>> {
    if json_output {
        out.json_array(entries.map(|(kind, reference, resolved, required)| {
            json!({
                "kind": kind,
                "reference": reference.as_ref(),
                "resolved": resolved.as_ref().map(AsRef::as_ref),
                "required": required,
            })
        }))?;
    } else if !out.quiet() {
        let out = out.stdout();
        for (kind, reference, resolved, required) in entries {
            let required = if required { "required" } else { "optional" };
            let resolved = resolved.as_ref().map_or("(unresolved)", AsRef::as_ref);
            writeln!(
                out,
                "{kind}\t{required}\t{}\t{resolved}",
                reference.as_ref()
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
