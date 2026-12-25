#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! glTF 2.0 JSON, embedded data URIs, and binary GLB.

mod animation;
mod appearance;
mod compression;
mod document;
mod extensions;
mod geometry;
mod graph;
#[cfg(feature = "meshopt")]
mod meshopt;
mod options;
mod resources;
mod vrm;
mod xmp;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::io::Write;

use baozi_core::{
    FrontFaceWinding, MetadataMap, MetadataValue, Scene, SceneSpace, TopologyKind, ValidationError,
};
use baozi_postprocess::{
    ConvertSpace, PassContext, PostProcessError, PostProcessErrorKind, Triangulate,
};
use serde_json::{Map, Value, json};

use baozi_export::{ExportContext, ExportError, ExportErrorKind, ExportFormatInfo, FormatExporter};

use document::Document;
#[cfg(feature = "meshopt")]
use document::{accessor_value, aligned, buffer_view};
use extensions::{DeferredMetadata, ExtensionLoss, RegisteredExtensions};
pub use extensions::{
    GltfExportExtension, GltfExportExtensionContext, GltfExportExtensions, GltfExtensionTarget,
};
pub use options::{GltfBufferLayout, GltfCompression, GltfExportOptions, GltfImageLayout};
use resources::ResourceIndices;

/// The built-in glTF 2.0 and GLB 2.0 encoder.
#[derive(Debug, Default, Clone, Copy)]
pub struct GltfExporter;

impl FormatExporter for GltfExporter {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("gltf", "glTF 2.0", &["glb", "gltf"])
    }

    fn validate_scene(&self, scene: &Scene) -> Result<(), ValidationError> {
        scene.validate_allowing_sparse_morph_conflicts()
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        let glb = is_glb(ctx.name());
        let document = build_document(scene, ctx, glb)?;
        document.write(writer, glb, ctx)
    }

    fn export_owned(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
    ) -> Result<Vec<u8>, ExportError> {
        let glb = is_glb(ctx.name());
        let document = build_document(scene, ctx, glb)?;
        document.into_bytes(glb, ctx)
    }
}

fn is_glb(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("glb"))
}

fn build_document(
    scene: &Scene,
    ctx: &mut ExportContext<'_>,
    glb: bool,
) -> Result<Document, ExportError> {
    let options = GltfExportOptions::resolve(ctx);
    if options.compression == GltfCompression::Meshopt && !cfg!(feature = "meshopt") {
        return Err(ExportError::unsupported(
            "gltf.compression",
            "meshopt export requires the meshopt feature",
        ));
    }
    let source_space = scene.space;
    let usage = geometry::mesh_usage(scene, ctx)?;
    let resources = ResourceIndices::select(scene, &usage, ctx)?;
    let converted = adapt_scene(scene, &usage, &resources, ctx)?;
    let scene = converted.scene.as_ref();
    let extensions = RegisteredExtensions::prepare(ctx)?;
    let mut builder = Builder::new(ctx, options.compression, extensions, &resources);
    builder.document_metadata(&scene.metadata)?;
    appearance::write(&mut builder, scene, options.image_layout)?;
    let (meshes, materials) = geometry::write(&mut builder, scene, &usage)?;
    let mut graph = graph::Graph::write(&mut builder, scene, &meshes)?;
    animation::write(
        &mut builder,
        scene,
        &mut graph,
        &materials,
        source_space,
        &converted.uv_animation_losses,
    )?;
    appearance::require_spec_gloss_without_fallback(&mut builder)?;
    vrm::write(&mut builder, scene, &mut graph, &materials)?;
    graph.finish(&mut builder, scene)?;
    builder.finish_xmp();
    let extensions = std::mem::take(&mut builder.extensions);
    let mut builder = extensions.apply(builder, scene, &meshes)?;
    builder.require_authored_extensions(&scene.metadata)?;
    builder.finish(glb, options.buffer_layout)
}

struct AdaptedScene<'a> {
    scene: Cow<'a, Scene>,
    uv_animation_losses: Vec<(usize, usize)>,
}

fn adapt_scene<'a>(
    scene: &'a Scene,
    usage: &[geometry::MeshUsage],
    resources: &ResourceIndices,
    ctx: &mut ExportContext<'_>,
) -> Result<AdaptedScene<'a>, ExportError> {
    let borrowed = || AdaptedScene {
        scene: Cow::Borrowed(scene),
        uv_animation_losses: Vec::new(),
    };
    let draws = || {
        scene
            .meshes
            .iter()
            .zip(usage)
            .filter(|(_, usage)| usage.is_visual())
            .flat_map(|(mesh, _)| &mesh.primitives)
    };
    let topologies = || draws().map(|primitive| primitive.topology);
    let polygons = topologies().any(|topology| topology == TopologyKind::Polygons);
    let convert_space = scene.space != SceneSpace::GLTF;
    if !polygons && !convert_space {
        return Ok(borrowed());
    }
    if polygons {
        ctx.warn_loss(
            "gltf.polygon_triangulation",
            "glTF requires polygon faces to be triangulated",
        )?;
    }
    let missing_conventions = [
        (scene.space.handedness.is_none(), "handedness"),
        (scene.space.up_axis.is_none(), "up axis"),
        (scene.space.front_axis.is_none(), "front axis"),
        (scene.space.unit_scale_to_meters.is_none(), "unit scale"),
        (
            scene.space.front_face_winding.is_none(),
            "front-face winding",
        ),
        (scene.space.uv_origin.is_none(), "UV origin"),
    ]
    .into_iter()
    .filter_map(|(missing, convention)| missing.then_some(convention))
    .collect::<Vec<_>>();
    if !missing_conventions.is_empty() {
        ctx.warn_loss(
            "gltf.unknown_space",
            format!(
                "assumed glTF conventions for unspecified {}",
                missing_conventions.join(", ")
            ),
        )?;
    }
    if scene
        .space
        .unit_scale_to_meters
        .is_some_and(|units| units != 1.0)
    {
        ctx.warn_loss(
            "gltf.unit_scale",
            "rescaled scene lengths to meters for glTF",
        )?;
        if scene.lights.iter().any(|light| light.intensity != 0.0) {
            ctx.warn_loss(
                "gltf.light_intensity_scale",
                "kept authored light intensities during unit conversion",
            )?;
        }
    }
    if scene.space.front_face_winding == Some(FrontFaceWinding::Clockwise)
        && topologies().any(|topology| {
            matches!(
                topology,
                TopologyKind::TriangleStrip | TopologyKind::TriangleFan
            )
        })
    {
        ctx.warn_loss(
            "gltf.winding_topology",
            "converted clockwise triangle strips or fans into triangle lists to reverse winding",
        )?;
    }
    ctx.check_cancelled()?;
    let has_extensions = ctx
        .option::<GltfExportExtensions>()
        .is_some_and(|extensions| !extensions.is_empty());
    // Extension callbacks require the complete glTF space declaration even for identity conversions.
    if !polygons && !has_extensions {
        let has_vrm_uv_binds = scene
            .vrm
            .as_deref()
            .and_then(|vrm| vrm.avatar.as_ref())
            .and_then(|avatar| avatar.expressions.as_ref())
            .is_some_and(|expressions| {
                expressions
                    .preset
                    .values()
                    .chain(expressions.custom.values())
                    .any(|expr| !expr.texture_transform_binds.is_empty())
            });
        let skip_uv_conversion = !has_vrm_uv_binds
            && !draws().any(|primitive| !primitive.texcoords.is_empty())
            && scene
                .materials
                .iter()
                .zip(&resources.materials)
                .all(|(material, id)| {
                    id.is_none()
                        || (material.bindings.is_empty()
                            && !material
                                .toon
                                .is_some_and(baozi_core::ToonFactors::animates_uvs))
                });
        let target = SceneSpace {
            uv_origin: if skip_uv_conversion {
                scene.space.uv_origin
            } else {
                SceneSpace::GLTF.uv_origin
            },
            ..SceneSpace::GLTF
        };
        if ConvertSpace::new(target)
            .is_identity(scene.space)
            .map_err(adaptation_error)?
        {
            return Ok(borrowed());
        }
    }
    let mut converted = scene.clone();
    let mut passes = PassContext::new().with_cancellation(ctx.cancellation().clone());
    for (mesh, usage) in converted.meshes.iter_mut().zip(usage) {
        if !usage.is_visual() {
            ctx.check_cancelled()?;
            mesh.primitives.clear();
        }
    }
    if polygons {
        Triangulate::polygons(&mut converted, &mut passes).map_err(adaptation_error)?;
    }
    let uv_animation_losses = if convert_space {
        if !has_extensions {
            resources.clear_omitted_conversion_data(&mut converted, ctx)?;
            animation::omit_collision_only_tracks(&mut converted, resources, ctx)?;
        }
        ConvertSpace::gltf()
            .run_with_uv_animation_losses(&mut converted, &mut passes)
            .map_err(adaptation_error)?
    } else {
        Vec::new()
    };
    ctx.check_cancelled()?;
    GltfExporter
        .validate_scene(&converted)
        .map_err(ExportErrorKind::Validation)?;
    for diagnostic in passes.into_diagnostics() {
        // Animation projection reports unavailable UV value conversions per channel.
        if diagnostic.code != "space.uv_animation_pointer" {
            ctx.warn_loss("gltf.adaptation", diagnostic.message)?;
        }
    }
    Ok(AdaptedScene {
        scene: Cow::Owned(converted),
        uv_animation_losses,
    })
}

fn adaptation_error(error: PostProcessError) -> ExportError {
    match error.kind() {
        PostProcessErrorKind::Cancelled => ExportErrorKind::Cancelled.into(),
        _ => ExportError::invalid_data(error.to_string()),
    }
}

struct Builder<'ctx, 'options> {
    root: Map<String, Value>,
    ctx: &'ctx mut ExportContext<'options>,
    compression: GltfCompression,
    extensions: RegisteredExtensions,
    deferred_metadata: DeferredMetadata<'ctx>,
    resources: &'ctx ResourceIndices,
    image_ids: Vec<Option<usize>>,
    accessors: Vec<Value>,
    views: Vec<Value>,
    bin: Vec<u8>,
    #[cfg(feature = "meshopt")]
    fallback_len: usize,
    xmp: xmp::XmpRegistry,
    used: BTreeSet<Cow<'static, str>>,
    required: BTreeSet<Cow<'static, str>>,
}

impl<'ctx, 'options> Builder<'ctx, 'options> {
    fn new(
        ctx: &'ctx mut ExportContext<'options>,
        compression: GltfCompression,
        extensions: RegisteredExtensions,
        resources: &'ctx ResourceIndices,
    ) -> Self {
        Self {
            root: Map::new(),
            ctx,
            compression,
            extensions,
            deferred_metadata: DeferredMetadata::default(),
            resources,
            image_ids: Vec::new(),
            accessors: Vec::new(),
            views: Vec::new(),
            bin: Vec::new(),
            #[cfg(feature = "meshopt")]
            fallback_len: 0,
            xmp: xmp::XmpRegistry::default(),
            used: BTreeSet::new(),
            required: BTreeSet::new(),
        }
    }

    fn document_metadata(&mut self, metadata: &'ctx MetadataMap) -> Result<(), ExportError> {
        let mut asset_xmp = None;
        for (source_key, value) in metadata {
            let (location, key) = source_key
                .strip_prefix("asset.")
                .map_or(("document", source_key.as_str()), |key| ("asset", key));
            if location == "asset" && key == xmp::EXTENSION {
                asset_xmp = Some(value);
                continue;
            }
            if extension_metadata_key(key) {
                self.extension_metadata(
                    (location == "document").then_some(GltfExtensionTarget::Document),
                    key,
                    value,
                    "gltf.extension_metadata",
                    location,
                )?;
            }
        }
        let mut asset = Map::from_iter([("version".into(), json!("2.0"))]);
        for (field, key) in [
            ("generator", "asset.generator"),
            ("copyright", "asset.copyright"),
            ("extras", "asset.extras"),
        ] {
            if let Some(value) = metadata
                .get(key)
                .filter(|value| field == "extras" || matches!(value, MetadataValue::String(_)))
            {
                asset.insert(field.to_owned(), metadata_value(self.ctx, value)?);
            }
        }
        asset.entry("generator").or_insert(json!("baozi"));
        if let Some(value) = asset_xmp {
            self.xmp.attach(self.ctx, &mut asset, value, "asset")?;
        }
        let rest = metadata
            .iter()
            .filter(|(key, value)| match (key.as_str(), value) {
                ("extras" | "asset.extras" | "gltf.extensionsRequired", _)
                | ("gltf.scene", MetadataValue::Map(_))
                | ("asset.generator" | "asset.copyright", MetadataValue::String(_)) => false,
                _ => {
                    !extension_metadata_key(key.strip_prefix("asset.").unwrap_or(key))
                        && !self.extensions.defers_extras(key)
                }
            });
        insert_extras(self.ctx, &mut self.root, metadata.get("extras"), rest)?;
        self.root.insert("asset".into(), Value::Object(asset));
        Ok(())
    }

    fn warn_extension_metadata(&mut self, location: &str, key: &str) -> Result<(), ExportError> {
        extensions::warn_metadata_loss(self.ctx, "gltf.extension_metadata", location, key)
    }

    fn extension_metadata(
        &mut self,
        target: Option<GltfExtensionTarget>,
        key: &'ctx str,
        value: &'ctx MetadataValue,
        code: &'static str,
        location: &str,
    ) -> Result<(), ExportError> {
        if let Some(target) = target
            && self.extensions.contains(key)
        {
            self.deferred_metadata.push(
                target,
                ExtensionLoss {
                    key,
                    value,
                    code,
                    location: location.into(),
                },
            );
            Ok(())
        } else {
            extensions::warn_metadata_loss(self.ctx, code, location, key)
        }
    }

    fn entity_object(
        &mut self,
        name: Option<&str>,
        metadata: &'ctx MetadataMap,
        location: &str,
    ) -> Result<Map<String, Value>, ExportError> {
        self.host_object(None, name, metadata, location)
    }

    fn host_object(
        &mut self,
        target: Option<GltfExtensionTarget>,
        name: Option<&str>,
        metadata: &'ctx MetadataMap,
        location: &str,
    ) -> Result<Map<String, Value>, ExportError> {
        let is_node = matches!(target, Some(GltfExtensionTarget::Node(_)));
        let allows_xmp = matches!(
            target,
            Some(
                GltfExtensionTarget::Node(_)
                    | GltfExtensionTarget::Mesh(_)
                    | GltfExtensionTarget::Animation(_)
            )
        );
        for (key, value) in metadata {
            if (allows_xmp && key == xmp::EXTENSION) || (is_node && key == graph::VISIBILITY) {
                continue;
            }
            if extension_metadata_key(key) {
                self.extension_metadata(target, key, value, "gltf.extension_metadata", location)?;
            }
        }
        object_with_metadata(self.ctx, name, metadata, |key| {
            !(extension_metadata_key(key)
                || is_node
                    && (key == graph::VISIBILITY_EXTRAS || self.extensions.defers_extras(key)))
        })
    }

    fn scene_object(
        &mut self,
        name: Option<&str>,
        metadata: &'ctx MetadataMap,
    ) -> Result<Map<String, Value>, ExportError> {
        for (key, value) in metadata {
            if key == xmp::EXTENSION {
                continue;
            }
            if extension_metadata_key(key) {
                self.extension_metadata(None, key, value, "gltf.extension_metadata", "scene")?;
            }
        }
        let mut output =
            object_with_metadata(self.ctx, name, metadata, |key| !extension_metadata_key(key))?;
        self.attach_xmp(&mut output, metadata, "scene")?;
        Ok(output)
    }

    fn attach_xmp(
        &mut self,
        owner: &mut Map<String, Value>,
        metadata: &MetadataMap,
        location: &str,
    ) -> Result<(), ExportError> {
        if let Some(value) = metadata.get(xmp::EXTENSION) {
            self.xmp.attach(self.ctx, owner, value, location)?;
        }
        Ok(())
    }

    fn finish_xmp(&mut self) {
        let packets = self.xmp.take_packets();
        if !packets.is_empty() {
            self.root_extension(xmp::EXTENSION, json!({ "packets": packets }));
        }
    }

    fn omit_extension_host(&mut self, target: GltfExtensionTarget) -> Result<(), ExportError> {
        self.deferred_metadata.omit(self.ctx, target)
    }

    fn extend(&mut self, name: &'static str) {
        self.used.insert(Cow::Borrowed(name));
    }

    fn require(&mut self, name: &'static str) {
        self.extend(name);
        self.required.insert(Cow::Borrowed(name));
    }

    fn require_authored_extensions(&mut self, metadata: &MetadataMap) -> Result<(), ExportError> {
        if let Some(MetadataValue::Array(names)) = metadata.get("gltf.extensionsRequired") {
            for name in names {
                self.ctx.check_cancelled()?;
                if let MetadataValue::String(name) = name
                    && let Some(emitted) = self.used.get(name.as_str())
                {
                    self.required.insert(emitted.clone());
                }
            }
        }
        Ok(())
    }

    fn root_extension(&mut self, name: &'static str, value: Value) {
        self.extend(name);
        extension(&mut self.root, name, value);
    }

    fn array(&mut self, name: &str, items: Vec<Value>) {
        if !items.is_empty() {
            self.root.insert(name.to_owned(), Value::Array(items));
        }
    }
}

const VERTEX_BUFFER: u32 = 34962;
const INDEX_BUFFER: u32 = 34963;
const CHECK_ROWS: usize = 1024;
const COPY_CHUNK_BYTES: usize = 1024 * 1024;

fn extension(owner: &mut Map<String, Value>, name: &str, payload: Value) {
    let extensions = owner
        .entry("extensions")
        .or_insert_with(|| Value::Object(Map::new()));
    extensions
        .as_object_mut()
        .expect("extension object")
        .insert(name.to_owned(), payload);
}

fn extension_metadata_key(key: &str) -> bool {
    key == "extensions"
        || key.split_once('_').is_some_and(|(prefix, suffix)| {
            !prefix.is_empty()
                && !suffix.is_empty()
                && prefix
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        })
}

fn object_with_metadata(
    ctx: &mut ExportContext<'_>,
    name: Option<&str>,
    metadata: &MetadataMap,
    include: impl Fn(&str) -> bool,
) -> Result<Map<String, Value>, ExportError> {
    let mut value = Map::new();
    if let Some(name) = name {
        value.insert("name".into(), Value::from(name));
    }
    insert_extras(
        ctx,
        &mut value,
        metadata.get("extras"),
        metadata
            .iter()
            .filter(|(key, _)| *key != "extras" && include(key)),
    )?;
    Ok(value)
}

fn insert_extras<'a>(
    ctx: &mut ExportContext<'_>,
    value: &mut Map<String, Value>,
    source: Option<&MetadataValue>,
    others: impl Iterator<Item = (&'a String, &'a MetadataValue)>,
) -> Result<(), ExportError> {
    if let Some(source) = source {
        value.insert("extras".into(), metadata_value(ctx, source)?);
    }
    let mut others = others.peekable();
    if others.peek().is_some() {
        let extras = object_extras(value);
        for (key, item) in others {
            if let serde_json::map::Entry::Vacant(entry) = extras.entry(key.clone()) {
                entry.insert(metadata_value(ctx, item)?);
            }
        }
    }
    Ok(())
}

fn metadata_value(
    ctx: &mut ExportContext<'_>,
    value: &MetadataValue,
) -> Result<Value, ExportError> {
    Ok(match value {
        MetadataValue::Null => Value::Null,
        MetadataValue::Bool(value) => json!(value),
        MetadataValue::Int(value) => json!(value),
        MetadataValue::Uint(value) => json!(value),
        MetadataValue::Float(value) => json!(value),
        MetadataValue::String(value) => json!(value),
        MetadataValue::Bytes(value) => json!(value),
        MetadataValue::Vec2(value) => json!(value),
        MetadataValue::Vec3(value) => json!(value),
        MetadataValue::Vec4(value) => json!(value),
        MetadataValue::Mat4(value) => json!(value),
        MetadataValue::Array(values) => Value::Array(
            values
                .iter()
                .map(|value| metadata_value(ctx, value))
                .collect::<Result<_, _>>()?,
        ),
        MetadataValue::Map(values) => Value::Object(
            values
                .iter()
                .map(|(key, value)| Ok((key.clone(), metadata_value(ctx, value)?)))
                .collect::<Result<_, ExportError>>()?,
        ),
        _ => {
            ctx.warn_loss(
                "gltf.metadata_value",
                "glTF replaces unsupported metadata values with null",
            )?;
            Value::Null
        }
    })
}

fn object_extras(object: &mut Map<String, Value>) -> &mut Map<String, Value> {
    let extras = object.entry("extras").or_insert_with(|| json!({}));
    if !extras.is_object() {
        let original = std::mem::take(extras);
        *extras = json!({"extras": original});
    }
    extras.as_object_mut().expect("extras object")
}

fn invalid(message: impl Into<String>) -> ExportError {
    ExportErrorKind::InvalidData(message.into()).into()
}

fn glb_allocation(error: std::collections::TryReserveError) -> ExportError {
    invalid(format!("could not reserve GLB buffer: {error}"))
}

fn any_in_chunks<T>(
    ctx: &ExportContext<'_>,
    values: &[T],
    chunk_size: usize,
    mut predicate: impl FnMut(&[T]) -> bool,
) -> Result<bool, ExportError> {
    for chunk in values.chunks(chunk_size) {
        ctx.check_cancelled()?;
        if predicate(chunk) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn map_in_chunks<T, U>(
    ctx: &ExportContext<'_>,
    mut source: impl ExactSizeIterator<Item = T>,
    chunk_size: usize,
    mut map: impl FnMut(T) -> U,
) -> Result<Vec<U>, ExportError> {
    let mut values = Vec::with_capacity(source.len());
    for _ in (0..source.len()).step_by(chunk_size) {
        ctx.check_cancelled()?;
        values.extend(source.by_ref().take(chunk_size).map(&mut map));
    }
    Ok(values)
}

fn bounds<const N: usize>(
    ctx: &ExportContext<'_>,
    accessor: &mut Value,
    rows: &[[f32; N]],
    include_zero: bool,
) -> Result<(), ExportError> {
    let mut low = if include_zero {
        [0.0; N]
    } else if let Some(&first) = rows.first() {
        first
    } else {
        return Ok(());
    };
    let mut high = low;
    for chunk in rows.chunks(CHECK_ROWS) {
        ctx.check_cancelled()?;
        for row in chunk {
            for (lane, &value) in row.iter().enumerate() {
                low[lane] = low[lane].min(value);
                high[lane] = high[lane].max(value);
            }
        }
    }
    accessor["min"] = json!(low.as_slice());
    accessor["max"] = json!(high.as_slice());
    Ok(())
}

fn vector_length<const N: usize>(value: [f32; N]) -> f64 {
    value
        .iter()
        .map(|&lane| f64::from(lane).powi(2))
        .sum::<f64>()
        .sqrt()
}

const UNIT_LENGTH_TOLERANCE: f64 = 4.0 * f32::EPSILON as f64;

fn unit<const N: usize>(value: [f32; N]) -> bool {
    (vector_length(value) - 1.0).abs() <= UNIT_LENGTH_TOLERANCE
}

#[cfg(test)]
mod tests;
