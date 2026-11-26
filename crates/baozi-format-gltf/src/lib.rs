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

use baozi_core::{MetadataValue, Scene, SceneSpace};
use baozi_import::{
    Diagnostic, FormatImporter, FormatInfo, ImportContext, ImportError, ImportLimits, ImportMode,
    MatchConfidence, SourceLocation, util::text::UTF8_BOM,
};

use crate::schema::{Document, SUPPORTED_EXTENSIONS};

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
        } else if matches!(extension_hint, Some("gltf" | "glb")) {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let (json, bin) = glb::split(&bytes)?;
        let json = if let Some(json) = json.strip_prefix(UTF8_BOM) {
            if ctx.mode() == ImportMode::Strict {
                return Err(ImportError::invalid_data("unexpected UTF-8 BOM in glTF"));
            }
            ctx.warn(Diagnostic::warning("gltf-bom", "ignored UTF-8 BOM"));
            json
        } else {
            json
        };
        if ctx.mode() == ImportMode::Strict && json.windows(4).any(|window| window == b"null") {
            let value = serde_json::from_slice(json).map_err(schema::json_error)?;
            if schema::has_null_field(&value) {
                return Err(ImportError::invalid_data(
                    "glTF fields must be omitted instead of null",
                ));
            }
        }
        let doc: Document = serde_json::from_slice(json).map_err(|error| {
            ImportError::invalid_at(
                error.to_string(),
                SourceLocation {
                    path: Some(ctx.source_path().clone()),
                    line: Some(error.line()),
                    column: Some(error.column()),
                    ..Default::default()
                },
            )
        })?;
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
        for extension in doc.extensions_required.iter().flatten() {
            if !SUPPORTED_EXTENSIONS.contains(&extension.as_str()) {
                return Err(ImportError::invalid_data(format!(
                    "unsupported required glTF extension {extension}"
                )));
            }
        }
        for extension in doc
            .extensions_used
            .iter()
            .flatten()
            .chain(doc.extensions.iter().flat_map(|map| map.keys()))
            .chain(doc.asset.extensions.iter().flat_map(|map| map.keys()))
        {
            if !SUPPORTED_EXTENSIONS.contains(&extension.as_str()) {
                if ctx.mode() == ImportMode::Strict {
                    return Err(ImportError::invalid_data(format!(
                        "unrecognized glTF extension {extension}"
                    )));
                }
                scene
                    .metadata
                    .entry(extension.clone())
                    .or_insert(MetadataValue::Null);
                ctx.warn(Diagnostic::warning(
                    "gltf-extension",
                    format!("preserved unrecognized optional extension {extension}"),
                ));
            }
        }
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
        let resources = resources::Resources::new(&doc, bin)?;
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
