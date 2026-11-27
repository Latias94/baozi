#![forbid(unsafe_code)]
//! glTF 2.0 and GLB import for Baozi.

mod accessor;
mod appearance;
mod budget;
mod glb;
mod integer;
mod materials;
mod mesh;
mod options;
mod resources;
mod scene;
mod schema;

pub use options::{GltfOptions, GltfSceneSelection};

use std::collections::HashSet;

use baozi_core::{MetadataValue, Scene, SceneSpace};
use baozi_import::{
    Diagnostic, FormatImporter, FormatInfo, ImportContext, ImportError, ImportLimits, ImportMode,
    MatchConfidence, SourceLocation, util::text::UTF8_BOM,
};

use crate::schema::{Document, ExtensionInspection, supports_extension};

#[derive(Debug, Default, Clone, Copy)]
pub struct GltfImporter;

impl FormatImporter for GltfImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: "gltf",
            name: "glTF 2.0",
            extensions: &["gltf", "glb"],
        }
    }

    fn can_read(&self, header: &[u8], extension_hint: Option<&str>) -> MatchConfidence {
        if header.starts_with(b"glTF") {
            return MatchConfidence::High;
        }
        let json = header
            .strip_prefix(UTF8_BOM)
            .unwrap_or(header)
            .trim_ascii_start();
        if json.first() == Some(&b'{') && schema::has_gltf_asset(json) {
            MatchConfidence::High
        } else if extension_hint.is_some_and(|hint| {
            hint.eq_ignore_ascii_case("gltf") || hint.eq_ignore_ascii_case("glb")
        }) {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let (json, bin) = glb::split(&bytes, ctx)?;
        let json = if let Some(json) = json.strip_prefix(UTF8_BOM) {
            if ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data("unexpected UTF-8 BOM in glTF"));
            }
            ctx.warn(Diagnostic::warning("gltf-bom", "ignored UTF-8 BOM"));
            json
        } else {
            json
        };
        let json_error = |error: serde_json::Error| {
            ImportError::invalid_at(
                error.to_string(),
                SourceLocation {
                    path: Some(ctx.source_path().clone()),
                    line: Some(error.line()),
                    column: Some(error.column()),
                    ..Default::default()
                },
            )
        };
        let extension_inspection =
            schema::inspect_json(json, ctx.mode(), ctx.limits().max_diagnostics)
                .map_err(json_error)?;
        let doc: Document = serde_json::from_slice(json).map_err(json_error)?;
        ctx.check_cancelled()?;
        if doc.asset.version != "2.0"
            || doc
                .asset
                .min_version
                .as_deref()
                .is_some_and(|version| version != "2.0")
        {
            return Err(ImportError::invalid_data(
                "the document requires an unsupported glTF version",
            ));
        }
        ImportLimits::check_count("nodes", doc.nodes.len(), ctx.limits().max_nodes)?;
        ImportLimits::check_count("meshes", doc.meshes.len(), ctx.limits().max_meshes)?;
        let mut scene = Scene {
            space: SceneSpace::GLTF,
            metadata: schema::metadata(doc.extras.as_deref(), doc.extensions.as_ref())?,
            ..Default::default()
        };
        check_extensions(&doc, extension_inspection, &mut scene, ctx)?;
        if let Some(generator) = &doc.asset.generator {
            scene.metadata.insert(
                "asset.generator".into(),
                MetadataValue::String(generator.clone()),
            );
        }
        if let Some(copyright) = &doc.asset.copyright {
            scene.metadata.insert(
                "asset.copyright".into(),
                MetadataValue::String(copyright.clone()),
            );
        }
        for (key, value) in
            schema::metadata(doc.asset.extras.as_deref(), doc.asset.extensions.as_ref())?
        {
            scene.metadata.insert(format!("asset.{key}"), value);
        }
        let resources = resources::Resources::new(&doc, bin, ctx)?;
        let selection = ctx
            .option::<GltfOptions>()
            .copied()
            .unwrap_or_default()
            .scene_selection;
        scene::read_scene(&doc, &resources, selection, &mut scene, ctx)?;
        materials::read_appearance(&doc, &mut scene, ctx)?;
        resources.read_images(&mut scene, ctx)?;
        Ok(scene)
    }
}

fn check_extensions(
    doc: &Document,
    inspection: ExtensionInspection,
    scene: &mut Scene,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let ExtensionInspection {
        mut unknown,
        present_supported,
        invalid_hosts,
    } = inspection;
    let strict = ctx.mode() == ImportMode::Strict;
    let used = doc.extensions_used.iter().flatten();
    let required = doc.extensions_required.iter().flatten();
    let has_declarations_to_check =
        doc.extensions_required.is_some() || !present_supported.is_empty();
    let used_names: HashSet<&str> = if strict && has_declarations_to_check {
        used.clone().map(String::as_str).collect()
    } else {
        HashSet::new()
    };
    for name in required {
        if !supports_extension(name) {
            return Err(ImportError::invalid_data(format!(
                "unsupported required glTF extension {name}"
            )));
        }
        if strict && !used_names.contains(name.as_str()) {
            return Err(ImportError::invalid_data(format!(
                "required glTF extension {name} is missing from extensionsUsed"
            )));
        }
    }
    for name in present_supported {
        if !used_names.contains(name.as_str()) {
            return Err(ImportError::invalid_data(format!(
                "glTF extension {name} is present but missing from extensionsUsed"
            )));
        }
    }
    for name in used {
        if !supports_extension(name) && !unknown.contains(name) {
            unknown.insert(name.clone());
            scene
                .metadata
                .entry(name.clone())
                .or_insert(MetadataValue::Null);
        }
    }
    let mut unknown: Vec<_> = unknown.into_iter().collect();
    unknown.sort_unstable();
    if strict {
        if let Some(name) = unknown.first() {
            return Err(ImportError::invalid_data(format!(
                "unrecognized glTF extension {name}"
            )));
        }
    } else {
        for name in unknown {
            ctx.warn(Diagnostic::warning(
                "gltf-extension",
                format!("ignored unrecognized optional glTF extension {name}"),
            ));
        }
        for message in invalid_hosts {
            ctx.warn(Diagnostic::warning("gltf-extension-host", message));
        }
    }
    Ok(())
}
