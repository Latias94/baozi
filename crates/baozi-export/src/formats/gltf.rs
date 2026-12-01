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
mod vrm;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::io::Write;

use baozi_core::{FrontFaceWinding, MetadataMap, MetadataValue, Scene, SceneSpace, TopologyKind};
use baozi_postprocess::{
    ConvertSpace, PassContext, PostProcessError, PostProcessErrorKind, PostProcessPass as _,
    Triangulate,
};
use serde_json::{Map, Value, json};

use crate::{
    ExportContext, ExportError, ExportErrorKind, ExportFormatInfo, ExportOption, FormatExporter,
};

use document::Document;
#[cfg(feature = "meshopt")]
use document::{accessor_value, aligned, buffer_view};
use extensions::{DeferredMetadata, ExtensionLoss, RegisteredExtensions};
pub use extensions::{
    GltfExportExtension, GltfExportExtensionContext, GltfExportExtensions, GltfExtensionTarget,
};

/// Buffer storage for `.gltf` output. `.glb` always uses a binary chunk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfBuffer {
    /// Write self-contained JSON, with the buffer embedded as a data URI.
    Embedded,
    /// Write JSON and a sibling `.bin` containing geometry and any embedded images.
    Separate,
    /// Use a sibling buffer with a sink or file, and a data URI with a writer.
    #[default]
    Auto,
}

impl ExportOption for GltfBuffer {}

/// Controls how encoded images are stored independently of the geometry buffer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfImageStorage {
    /// Store PNG, JPEG, WebP, and Basis KTX2 images in buffer views.
    #[default]
    EmbeddedInBuffer,
    /// Write PNG, JPEG, WebP, and Basis KTX2 as sibling images referenced by URI.
    /// Requires a destination with sidecar support when images are present.
    SeparateFiles,
}

impl ExportOption for GltfImageStorage {}

/// Geometry encoding for glTF and GLB output.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GltfCompression {
    /// Preserve attribute precision and store uncompressed buffers.
    #[default]
    None,
    /// Use normalized integer encodings for normals, tangents, colors, and exactly
    /// representable UV streams.
    Quantized,
    /// Use `EXT_meshopt_compression` for geometry and animation, with compact integer
    /// encodings for supported directions and rotations. Requires the `meshopt` feature.
    Meshopt,
}

impl ExportOption for GltfCompression {}

/// The built-in glTF 2.0 and GLB 2.0 encoder.
#[derive(Debug, Default, Clone, Copy)]
pub struct GltfExporter;

impl FormatExporter for GltfExporter {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("gltf", "glTF 2.0", &["glb", "gltf"])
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
    let compression = ctx.option::<GltfCompression>().copied().unwrap_or_default();
    if compression == GltfCompression::Meshopt && !cfg!(feature = "meshopt") {
        return Err(ExportError::unsupported(
            "gltf.compression",
            "meshopt export requires the meshopt feature",
        ));
    }
    let source_space = scene.space;
    let converted = adapt_scene(scene, ctx)?;
    let scene = converted.as_ref();
    let storage = ctx.option::<GltfBuffer>().copied().unwrap_or_default();
    let extensions = RegisteredExtensions::prepare(ctx)?;
    let mut builder = Builder::new(ctx, compression, extensions);
    builder.document_metadata(&scene.metadata)?;
    appearance::write(&mut builder, scene)?;
    let (meshes, materials) = geometry::write(&mut builder, scene)?;
    let mut graph = graph::Graph::write(&mut builder, scene, &meshes)?;
    animation::write(&mut builder, scene, &graph, materials, source_space)?;
    vrm::write(&mut builder, scene, &mut graph)?;
    graph.finish(&mut builder, scene)?;
    let extensions = std::mem::take(&mut builder.extensions);
    let builder = extensions.apply(builder, scene, &meshes)?;
    builder.finish(glb, storage)
}

fn adapt_scene<'a>(
    scene: &'a Scene,
    ctx: &mut ExportContext<'_>,
) -> Result<Cow<'a, Scene>, ExportError> {
    let topologies = || {
        scene
            .meshes
            .iter()
            .flat_map(|mesh| mesh.primitives.iter().map(|primitive| primitive.topology))
    };
    let polygons = topologies().any(|topology| topology == TopologyKind::Polygons);
    let convert_space = scene.space != SceneSpace::GLTF;
    if !polygons && !convert_space {
        return Ok(Cow::Borrowed(scene));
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
        if scene
            .materials
            .iter()
            .any(|material| material.toon.is_some_and(|toon| toon.outline_width != 0.0))
        {
            ctx.warn_loss(
                "gltf.toon_outline_scale",
                "kept authored toon outline widths during unit conversion",
            )?;
        }
        if scene.lights.iter().any(|light| light.intensity != 0.0) {
            ctx.warn_loss(
                "gltf.light_intensity_scale",
                "kept authored light intensities during unit conversion",
            )?;
        }
    }
    if convert_space && scene.metadata.contains_key("vrm") {
        ctx.warn_loss(
            "gltf.vrm_space",
            "kept VRM metadata in its authored space during glTF space conversion",
        )?;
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
        let skip_uv_conversion = !scene.meshes.iter().any(|mesh| {
            mesh.primitives
                .iter()
                .any(|primitive| !primitive.texcoords.is_empty())
        }) && scene
            .materials
            .iter()
            .all(|material| material.bindings.is_empty());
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
            return Ok(Cow::Borrowed(scene));
        }
    }
    let mut converted = scene.clone();
    let mut passes = PassContext::new().with_cancellation(ctx.cancellation().clone());
    if polygons {
        Triangulate::polygons(&mut converted, &mut passes).map_err(adaptation_error)?;
    }
    if convert_space {
        ConvertSpace::gltf()
            .run(&mut converted, &mut passes)
            .map_err(adaptation_error)?;
    }
    ctx.check_cancelled()?;
    converted.validate().map_err(ExportErrorKind::Validation)?;
    for diagnostic in passes.into_diagnostics() {
        // Animation projection reports unavailable UV value conversions per channel.
        if diagnostic.code != "space.uv_animation_pointer" {
            ctx.warn_loss("gltf.adaptation", diagnostic.message)?;
        }
    }
    Ok(Cow::Owned(converted))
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
    image_ids: Vec<Option<usize>>,
    accessors: Vec<Value>,
    views: Vec<Value>,
    bin: Vec<u8>,
    #[cfg(feature = "meshopt")]
    fallback_len: usize,
    used: BTreeSet<Cow<'static, str>>,
    required: BTreeSet<Cow<'static, str>>,
}

impl<'ctx, 'options> Builder<'ctx, 'options> {
    fn new(
        ctx: &'ctx mut ExportContext<'options>,
        compression: GltfCompression,
        extensions: RegisteredExtensions,
    ) -> Self {
        Self {
            root: Map::new(),
            ctx,
            compression,
            extensions,
            deferred_metadata: DeferredMetadata::default(),
            image_ids: Vec::new(),
            accessors: Vec::new(),
            views: Vec::new(),
            bin: Vec::new(),
            #[cfg(feature = "meshopt")]
            fallback_len: 0,
            used: BTreeSet::new(),
            required: BTreeSet::new(),
        }
    }

    fn document_metadata(&mut self, metadata: &'ctx MetadataMap) -> Result<(), ExportError> {
        for (source_key, value) in metadata {
            let (location, key) = source_key
                .strip_prefix("asset.")
                .map_or(("document", source_key.as_str()), |key| ("asset", key));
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
        let rest = metadata
            .iter()
            .filter(|(key, value)| match (key.as_str(), value) {
                ("extras" | "asset.extras", _)
                | ("gltf.scene", MetadataValue::Map(_))
                | ("asset.generator" | "asset.copyright", MetadataValue::String(_)) => false,
                ("vrm", MetadataValue::Map(entries)) if entries.contains_key("projection") => false,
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
        for (key, value) in metadata {
            if extension_metadata_key(key) {
                self.extension_metadata(target, key, value, "gltf.extension_metadata", location)?;
            }
        }
        object_with_metadata(self.ctx, name, metadata, |key| {
            !(extension_metadata_key(key)
                || matches!(target, Some(GltfExtensionTarget::Node(_)))
                    && self.extensions.defers_extras(key))
        })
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

fn unit<const N: usize>(value: [f32; N]) -> bool {
    (vector_length(value) - 1.0).abs() <= 4.0 * f64::from(f32::EPSILON)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExportOptions;
    use baozi_core::Primitive;

    #[test]
    fn adaptation_borrows_geometry_when_only_unused_uv_conventions_differ() {
        let options = ExportOptions::new();
        let mut context = ExportContext::new("asset.glb", &options, false);
        let mut scene = Scene {
            space: SceneSpace {
                uv_origin: Some(baozi_core::UvOrigin::BottomLeft),
                ..SceneSpace::GLTF
            },
            meshes: vec![baozi_core::LogicalMesh::new(vec![Primitive::new(
                TopologyKind::Points,
                vec![[0.0_f32; 3]].into(),
            )])],
            ..Scene::default()
        };
        let Cow::Borrowed(adapted) = adapt_scene(&scene, &mut context).unwrap() else {
            panic!("expected borrowed geometry for untextured scene");
        };
        assert!(std::ptr::eq(adapted, &scene));
        scene.meshes[0].primitives[0]
            .texcoords
            .push(baozi_core::TexcoordChannel::new(
                baozi_core::AttributeDomain::Vertex,
                baozi_core::TexcoordValues::Vec2(vec![[0.25, 0.0]]),
            ));
        assert!(matches!(
            adapt_scene(&scene, &mut context).unwrap(),
            Cow::Owned(_)
        ));
    }

    #[test]
    fn preprocessing_scan_stops_before_next_chunk() {
        let options = ExportOptions::new();
        let ctx = ExportContext::new("asset.glb", &options, false);
        let rows = [(); CHECK_ROWS + 1];

        let error = any_in_chunks(&ctx, &rows, CHECK_ROWS, |chunk| {
            assert_eq!(chunk.len(), CHECK_ROWS);
            options.cancellation().cancel();
            false
        })
        .unwrap_err();
        assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
    }
}
