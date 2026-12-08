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
        let (modules, refs) = recipe_input::dependency_references(
            &path,
            &recipe_input::param_pairs(&args.params)?,
            cancellation,
        )?;
        let entries = modules.into_iter().map(|path| {
            let path = path.to_string_lossy().replace('\\', "/");
            json!({"kind":"module", "reference": path, "resolved":path, "required":true})
        }).chain(refs.into_iter().map(|reference| {
            json!({"kind":"model_part", "reference":reference, "resolved":AssetPath::new(&reference).ok().map(|path| path.as_str().to_owned()), "required":true})
        })).collect::<Vec<_>>();
        if args.json {
            out.json(&entries)?;
        } else if !out.quiet() {
            for entry in entries {
                writeln!(
                    out.stdout(),
                    "{}\trequired\t{}\t{}",
                    entry["kind"].as_str().unwrap(),
                    entry["reference"].as_str().unwrap(),
                    entry["resolved"].as_str().unwrap_or("(unresolved)")
                )?;
            }
        }
        return Ok(());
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
    if args.json {
        out.json_array(deps.iter().map(|dep| {
            json!({
                "kind": kind(dep.kind),
                "reference": dep.reference,
                "resolved": dep.resolved.as_ref().map(AssetPath::as_str),
                "required": dep.required,
            })
        }))?;
    } else if !out.quiet() {
        let out = out.stdout();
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
