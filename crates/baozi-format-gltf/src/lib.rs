#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! glTF 2.0 and GLB import for Baozi.

mod accessor;
mod appearance;
mod budget;
mod discovery;
mod draco;
mod extensions;
mod glb;
mod integer;
mod materials;
mod mesh;
#[cfg(feature = "meshopt")]
mod meshopt;
mod options;
mod provenance;
mod resources;
mod scene;
mod schema;
mod variants;
#[cfg(feature = "vrm")]
pub mod vrm;
mod xmp;

pub use baozi_import::GltfStrictPreset;
pub use draco::{
    DracoAccessorFormat, DracoAccessorRequest, DracoAccessorShape, DracoAttributeRequest,
    DracoComponentType, DracoDecodeRequest, DracoDecodedAccessor, DracoDecodedPrimitive,
    DracoDecoder,
};
pub use extensions::{
    GltfExtensionContext, GltfExtensionHost, GltfExtensionSite, GltfImportExtension,
};
pub use options::{
    GltfOptions, GltfSceneSelection, GltfSkinWeightSumPolicy, GltfStrictTolerances,
    GltfTangentsWithoutNormals,
};
pub use provenance::{
    animation_source_index, camera_source_index, image_source_index, light_source_index,
    material_source_index, mesh_source_index, node_source_index, skin_source_index,
    unique_animation_name,
};
use std::collections::HashSet;
use std::sync::Arc;

use baozi_core::{MetadataValue, Scene, SceneSpace};
use baozi_import::{
    AssetDependency, Diagnostic, FormatImporter, FormatInfo, ImportContext, ImportError,
    ImportLimits, ImportMode, MatchConfidence, ProbeInput, SceneSummary, Severity, SourceLocation,
    util::text::UTF8_BOM,
};

use crate::{
    extensions::{GltfExtensionSite::Animation, ImportExtensions},
    resources::DecodeContext,
    schema::{Document, ExtensionInspection, InspectionError, supports_extension},
};

/// Import option that lazily provides a decoder when the plugin has no default of its own.
#[derive(Debug, Clone, Copy)]
pub struct DracoDecoderFactory(fn(&ImportLimits) -> Arc<dyn DracoDecoder>);

impl baozi_import::ImportOption for DracoDecoderFactory {}

impl DracoDecoderFactory {
    /// Builds decoders from the limits of the active import. An explicit decoder takes precedence.
    pub const fn new(factory: fn(&ImportLimits) -> Arc<dyn DracoDecoder>) -> Self {
        Self(factory)
    }
}

/// Imports glTF 2.0 documents and binary GLB containers.
#[derive(Debug, Default, Clone, Copy)]
pub struct GltfImporter {
    default_draco: Option<DracoDecoderFactory>,
}

impl GltfImporter {
    /// Creates an importer that constructs a fallback decoder only for Draco assets.
    /// An explicitly configured decoder takes precedence.
    pub fn with_default_draco(factory: fn(&ImportLimits) -> Arc<dyn DracoDecoder>) -> Self {
        Self {
            default_draco: Some(DracoDecoderFactory::new(factory)),
        }
    }
}

#[cfg(not(feature = "vrm"))]
const EXTENSIONS: &[&str] = &["gltf", "glb"];
#[cfg(feature = "vrm")]
const EXTENSIONS: &[&str] = &["gltf", "glb", "vrm"];

impl FormatImporter for GltfImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("gltf", "glTF 2.0", EXTENSIONS)
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        let header = probe.header;
        let extension_hint = probe.extension_hint;
        if header.starts_with(glb::MAGIC) {
            return MatchConfidence::High;
        }
        let json = header
            .strip_prefix(UTF8_BOM)
            .unwrap_or(header)
            .trim_ascii_start();
        if json.first() == Some(&b'{') && schema::has_gltf_asset(json) {
            MatchConfidence::High
        } else if extension_hint
            .is_some_and(|hint| EXTENSIONS.iter().any(|ext| hint.eq_ignore_ascii_case(ext)))
        {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    /// Lists declared scenes without loading their dependencies or decoding geometry.
    /// Only an explicit glTF `scene` index marks a scene as the default.
    /// The importer's scene selection option does not change the list.
    fn list_scenes(&self, ctx: &mut ImportContext<'_>) -> Result<Vec<SceneSummary>, ImportError> {
        discovery::list_scenes(ctx)
    }

    fn list_dependencies(
        &self,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Vec<AssetDependency>, ImportError> {
        discovery::list_dependencies(ctx)
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let strict_tolerances = ctx.strict_tolerances();
        strict_tolerances.validate()?;
        let bytes = ctx.read_primary()?;
        let (json, bin) = glb::split(&bytes, ctx)?;
        let json = json_payload(json, ctx)?;
        let extensions = ImportExtensions::new(ctx.option::<GltfOptions>())?;
        let mut inspection = schema::inspect_json(
            json,
            ctx.mode(),
            strict_tolerances.node_rotation_component_bounds,
            ctx.limits().max_diagnostics,
            &extensions,
            &ctx.budget(),
            ctx.cancellation(),
        )
        .map_err(|error| match error {
            InspectionError::Json(error) => json_error(ctx, error),
            InspectionError::PayloadJson {
                message,
                line,
                column,
            } => json_error_at(ctx, message, line, column),
            InspectionError::Import(error) => error,
        })?;
        let mut doc: Document =
            serde_json::from_slice(json).map_err(|error| json_error(ctx, error))?;
        doc.pointer_hosts = std::mem::take(&mut inspection.pointer_hosts);
        doc.registered_extensions = extensions;
        if inspection.has_draco_primitive
            || doc
                .extensions_required
                .iter()
                .flatten()
                .any(|name| name == draco::EXTENSION)
        {
            doc.draco_decoder = ctx
                .option::<GltfOptions>()
                .and_then(|options| options.draco_decoder.clone())
                .or_else(|| {
                    self.default_draco
                        .or_else(|| ctx.option::<DracoDecoderFactory>().copied())
                        .map(|factory| (factory.0)(ctx.limits()))
                });
        }
        ctx.check_cancelled()?;
        check_version(&doc.asset.version, doc.asset.min_version.as_deref())?;
        ImportLimits::check_count("nodes", doc.nodes.len(), ctx.limits().max_nodes)?;
        ImportLimits::check_count("meshes", doc.meshes.len(), ctx.limits().max_meshes)?;
        let mut scene = Scene {
            space: SceneSpace::GLTF,
            metadata: doc.metadata(doc.extras.as_deref(), doc.extensions.as_ref())?,
            ..Default::default()
        };
        let events = std::mem::take(&mut inspection.custom);
        check_extensions(&doc, inspection, &events, &mut scene, ctx)?;
        if let Some(required) = doc
            .extensions_required
            .as_ref()
            .filter(|names| !names.is_empty())
        {
            scene.metadata.insert(
                "gltf.extensionsRequired".into(),
                MetadataValue::Array(
                    required
                        .iter()
                        .cloned()
                        .map(MetadataValue::String)
                        .collect(),
                ),
            );
        }
        doc.xmp = xmp::XmpPackets::read(&doc, ctx)?;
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
            doc.metadata(doc.asset.extras.as_deref(), doc.asset.extensions.as_ref())?
        {
            scene.metadata.insert(format!("asset.{key}"), value);
        }
        if let Some(packet) = doc.xmp.resolve(doc.asset.extensions.as_ref(), ctx)? {
            scene
                .metadata
                .insert(format!("asset.{}", xmp::NAME), packet);
        }
        let resources = resources::Resources::new(&doc, bin, ctx)?;
        variants::read(&doc, &mut scene, resources.budget(), ctx)?;
        let selection = ctx
            .option::<GltfOptions>()
            .map(|options| options.scene_selection)
            .unwrap_or_default();
        let project_animations = events
            .iter()
            .any(|event| matches!(event.site, Animation(_)));
        let mut graph = scene::read_scene(&doc, &resources, selection, &mut scene, ctx)?;
        let mut appearance = materials::read_appearance(&doc, &mut scene, resources.budget(), ctx)?;
        #[cfg(feature = "vrm")]
        let vrm = vrm::read(
            &doc,
            &graph.nodes,
            &appearance.material_ids,
            resources.budget(),
            ctx,
        )?;
        #[cfg(feature = "vrm")]
        let thumbnail = vrm.as_ref().and_then(|vrm| vrm.thumbnail_source);
        #[cfg(not(feature = "vrm"))]
        let thumbnail = None;
        let images = resources.read_images(&mut scene, thumbnail, ctx)?;
        #[cfg(feature = "vrm")]
        if let Some(vrm) = vrm {
            vrm.attach(&images.ids, &mut scene);
        }
        appearance.validate_images(&mut scene, &images.external_paths, ctx)?;
        // Lenient image validation can remove bindings that animation pointers target.
        scene::read_animations(
            &doc,
            &resources,
            &mut graph,
            &appearance,
            &mut scene,
            ctx,
            project_animations,
        )?;
        let projection = extensions::Projection {
            graph: &graph,
            appearance: &appearance,
            images: &images.ids,
        };
        extensions::read(events, &doc, &resources, projection, &mut scene, ctx)?;
        Ok(scene)
    }
}

fn json_payload<'a>(bytes: &'a [u8], ctx: &mut ImportContext<'_>) -> Result<&'a [u8], ImportError> {
    if let Some(json) = bytes.strip_prefix(UTF8_BOM) {
        if ctx.mode() == ImportMode::Strict {
            return Err(ImportError::invalid_data("unexpected UTF-8 BOM in glTF"));
        }
        ctx.warn(Diagnostic::warning("gltf-bom", "ignored UTF-8 BOM"));
        Ok(json)
    } else {
        Ok(bytes)
    }
}

fn json_error(ctx: &ImportContext<'_>, error: serde_json::Error) -> ImportError {
    json_error_at(ctx, error.to_string(), error.line(), error.column())
}

fn json_error_at(
    ctx: &ImportContext<'_>,
    message: String,
    line: usize,
    column: usize,
) -> ImportError {
    ImportError::invalid_at(
        message,
        SourceLocation::default()
            .with_path(Some(ctx.source_path().clone()))
            .with_line(Some(line))
            .with_column(Some(column)),
    )
}

fn check_version(version: &str, min_version: Option<&str>) -> Result<(), ImportError> {
    if version != "2.0" || min_version.is_some_and(|version| version != "2.0") {
        return Err(ImportError::invalid_data(
            "the document requires an unsupported glTF version",
        ));
    }
    Ok(())
}

fn check_extensions(
    doc: &Document,
    inspection: ExtensionInspection<'_>,
    events: &[extensions::PendingExtension<'_>],
    scene: &mut Scene,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let ExtensionInspection {
        mut unknown,
        present_supported,
        invalid_hosts,
        invalid_hosts_truncated,
        misplaced_custom,
        misplaced_supported,
        ..
    } = inspection;
    let custom = &doc.registered_extensions;
    let strict = ctx.mode() == ImportMode::Strict;
    let used = doc.extensions_used.iter().flatten();
    let required = doc.extensions_required.iter().flatten();
    let mut used_names: HashSet<&str> = HashSet::new();
    for name in used.clone() {
        if !used_names.insert(name.as_str()) {
            ctx.recover(
                "gltf.duplicate_extension",
                format!("duplicate glTF extension {name:?} in extensionsUsed"),
                None,
            )?;
        }
    }
    let mut required_names: HashSet<&str> = HashSet::new();
    for name in required {
        if !required_names.insert(name.as_str()) {
            ctx.recover(
                "gltf.duplicate_extension",
                format!("duplicate glTF extension {name:?} in extensionsRequired"),
                None,
            )?;
            continue;
        }
        if !supports_extension(name) && !custom.contains(name) {
            return Err(ImportError::invalid_data(format!(
                "unsupported required glTF extension {name}"
            )));
        }
        if name == "EXT_meshopt_compression" && !cfg!(feature = "meshopt") {
            return Err(ImportError::invalid_data(
                "EXT_meshopt_compression requires the meshopt Cargo feature",
            ));
        }
        if name == draco::EXTENSION && doc.draco_decoder.is_none() {
            return Err(draco::missing_decoder());
        }
        if strict && !used_names.contains(name.as_str()) {
            return Err(ImportError::invalid_data(format!(
                "required glTF extension {name} is missing from extensionsUsed"
            )));
        }
        if misplaced_custom.contains(name.as_str()) {
            return Err(ImportError::invalid_data(format!(
                "required custom glTF extension {name} has an invalid host"
            )));
        }
        if misplaced_supported.contains(name.as_str()) {
            return Err(ImportError::invalid_data(format!(
                "required glTF extension {name} has an invalid host"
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
    if !custom.is_empty() {
        let mut payloads = HashSet::new();
        for event in events {
            if !payloads.contains(event.name) {
                baozi_import::util::alloc::try_reserve_set(
                    &mut payloads,
                    1,
                    "glTF extension declarations",
                )?;
                payloads.insert(event.name);
            }
        }
        for (name, required) in doc
            .extensions_required
            .iter()
            .flatten()
            .map(|name| (name, true))
            .chain(used.clone().map(|name| (name, false)))
        {
            if custom.contains(name)
                && !payloads.contains(name.as_str())
                && !misplaced_custom.contains(name.as_str())
            {
                scene
                    .metadata
                    .entry(name.clone())
                    .or_insert(MetadataValue::Bool(required));
            }
        }
    }
    for name in used {
        if !supports_extension(name) && !custom.contains(name) && !unknown.contains(name) {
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
        for diagnostic in invalid_hosts {
            ctx.warn(diagnostic);
        }
        if invalid_hosts_truncated {
            ctx.record_dropped_diagnostic(Severity::Warning);
        }
    }
    Ok(())
}
