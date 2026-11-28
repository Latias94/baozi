//! glTF 2.0 JSON, embedded data URIs, and binary GLB.

mod animation;
mod appearance;
mod geometry;
mod graph;
mod vrm;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::io::Write;

use baozi_core::{FrontFaceWinding, MetadataMap, MetadataValue, Scene, SceneSpace, TopologyKind};
use baozi_postprocess::{ConvertSpace, PassContext, PostProcessPass as _, Triangulate};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};

use crate::{ExportContext, ExportError, ExportErrorKind, ExportFormatInfo, FormatExporter};

/// Buffer storage for `.gltf` output. `.glb` always uses a binary chunk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GltfBuffer {
    /// Write self-contained JSON, with the buffer embedded as a data URI.
    Embedded,
    /// Write JSON and a sibling `.bin` containing geometry and encoded images.
    Separate,
    /// Use a sibling buffer with a sink or file, and a data URI with a writer.
    #[default]
    Auto,
}

/// The built-in glTF 2.0 and GLB 2.0 encoder.
#[derive(Debug, Default, Clone, Copy)]
pub struct GltfExporter;

impl FormatExporter for GltfExporter {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo {
            id: "gltf",
            name: "glTF 2.0",
            extensions: &["glb", "gltf"],
        }
    }

    fn export(
        &self,
        scene: &Scene,
        ctx: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        let converted = adapt_scene(scene, ctx)?;
        let scene = converted.as_ref();
        let glb = ctx
            .name()
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("glb"));
        let storage = ctx.option::<GltfBuffer>().copied().unwrap_or_default();
        let mut builder = Builder::new(ctx);
        builder.document_metadata(&scene.metadata)?;
        appearance::write(&mut builder, scene)?;
        let meshes = geometry::write(&mut builder, scene)?;
        let mut graph = graph::Graph::write(&mut builder, scene, &meshes)?;
        animation::write(&mut builder, scene, &graph)?;
        vrm::write(&mut builder, scene, &mut graph)?;
        graph.finish(&mut builder, scene)?;
        builder.finish(glb, storage, writer)
    }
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
    let mut converted = scene.clone();
    let mut passes = PassContext::default();
    if polygons {
        Triangulate::polygons(&mut converted, &mut passes)
            .map_err(|err| invalid(err.to_string()))?;
    }
    if convert_space {
        ConvertSpace::gltf()
            .run(&mut converted, &mut passes)
            .map_err(|err| invalid(err.to_string()))?;
    }
    converted.validate().map_err(ExportErrorKind::Validation)?;
    for diagnostic in passes.into_diagnostics() {
        ctx.warn_loss("gltf.adaptation", diagnostic.message)?;
    }
    Ok(Cow::Owned(converted))
}

struct Builder<'ctx, 'options> {
    root: Map<String, Value>,
    ctx: &'ctx mut ExportContext<'options>,
    image_ids: Vec<Option<usize>>,
    accessors: Vec<Value>,
    views: Vec<Value>,
    bin: Vec<u8>,
    used: BTreeSet<&'static str>,
    required: BTreeSet<&'static str>,
}

impl<'ctx, 'options> Builder<'ctx, 'options> {
    fn new(ctx: &'ctx mut ExportContext<'options>) -> Self {
        Self {
            root: Map::new(),
            ctx,
            image_ids: Vec::new(),
            accessors: Vec::new(),
            views: Vec::new(),
            bin: Vec::new(),
            used: BTreeSet::new(),
            required: BTreeSet::new(),
        }
    }

    fn document_metadata(&mut self, metadata: &MetadataMap) -> Result<(), ExportError> {
        for key in metadata.keys() {
            let (location, key) = key
                .strip_prefix("asset.")
                .map_or(("document", key.as_str()), |key| ("asset", key));
            if extension_metadata_key(key) {
                self.warn_extension_metadata(location, key)?;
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
                _ => !extension_metadata_key(key.strip_prefix("asset.").unwrap_or(key)),
            });
        insert_extras(self.ctx, &mut self.root, metadata.get("extras"), rest)?;
        self.root.insert("asset".into(), Value::Object(asset));
        Ok(())
    }

    fn warn_extension_metadata(&mut self, location: &str, key: &str) -> Result<(), ExportError> {
        self.ctx.warn_loss(
            "gltf.extension_metadata",
            format!("{location} has unsupported extension metadata {key:?}"),
        )
    }

    fn entity_object(
        &mut self,
        name: Option<&str>,
        metadata: &MetadataMap,
        location: &str,
    ) -> Result<Map<String, Value>, ExportError> {
        for key in metadata.keys() {
            if extension_metadata_key(key) {
                self.warn_extension_metadata(location, key)?;
            }
        }
        object_with_metadata(self.ctx, name, metadata, |key| !extension_metadata_key(key))
    }

    fn extend(&mut self, name: &'static str) {
        self.used.insert(name);
    }

    fn require(&mut self, name: &'static str) {
        self.extend(name);
        self.required.insert(name);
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

    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> Result<usize, ExportError> {
        self.write_view(bytes.len(), target, None, |output| {
            output.extend_from_slice(bytes)
        })
    }

    fn write_view(
        &mut self,
        len: usize,
        target: Option<u32>,
        stride: Option<usize>,
        encode: impl FnOnce(&mut Vec<u8>),
    ) -> Result<usize, ExportError> {
        let offset = aligned(self.bin.len())?;
        let end = offset
            .checked_add(len)
            .filter(|&end| u32::try_from(end).is_ok())
            .ok_or_else(|| invalid("glTF buffer exceeds the 32-bit byte range"))?;
        self.bin
            .try_reserve(end - self.bin.len())
            .map_err(|error| invalid(format!("could not reserve glTF buffer: {error}")))?;
        self.bin.resize(offset, 0);
        encode(&mut self.bin);
        debug_assert_eq!(end, self.bin.len());
        let mut view = json!({"buffer": 0, "byteOffset": offset, "byteLength": len});
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        if let Some(stride) = stride {
            view["byteStride"] = json!(stride);
        }
        let index = self.views.len();
        self.views.push(view);
        Ok(index)
    }

    fn accessor(&mut self, value: Value) -> usize {
        let index = self.accessors.len();
        self.accessors.push(value);
        index
    }

    fn f32_rows<const N: usize>(
        &mut self,
        rows: &[[f32; N]],
        kind: &str,
        target: Option<u32>,
    ) -> Result<Value, ExportError> {
        if cfg!(target_endian = "little") {
            let view = self.view(bytemuck::cast_slice(rows.as_flattened()), target)?;
            Ok(
                json!({"bufferView": view, "componentType": 5126, "count": rows.len(), "type": kind}),
            )
        } else {
            self.rows(rows.as_flattened(), N, kind, 5126, target, f32::to_le_bytes)
        }
    }

    fn rows<T: Copy, const SIZE: usize>(
        &mut self,
        values: &[T],
        lanes: usize,
        kind: &str,
        component: u32,
        target: Option<u32>,
        to_bytes: impl Fn(T) -> [u8; SIZE],
    ) -> Result<Value, ExportError> {
        let width = lanes * SIZE;
        let stride = if target == Some(VERTEX_BUFFER) {
            aligned(width)?
        } else {
            width
        };
        let count = values.len() / lanes;
        let length = count
            .checked_mul(stride)
            .ok_or_else(|| invalid("glTF accessor byte length overflow"))?;
        let view = self.write_view(length, target, (stride != width).then_some(stride), |bin| {
            for row in values.chunks_exact(lanes) {
                for &value in row {
                    bin.extend_from_slice(&to_bytes(value));
                }
                bin.resize(bin.len() + stride - width, 0);
            }
        })?;
        Ok(json!({"bufferView": view, "componentType": component, "count": count, "type": kind}))
    }

    fn finish(
        mut self,
        glb: bool,
        storage: GltfBuffer,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        let accessors = std::mem::take(&mut self.accessors);
        self.array("accessors", accessors);
        let views = std::mem::take(&mut self.views);
        self.array("bufferViews", views);
        let used = std::mem::take(&mut self.used);
        self.array(
            "extensionsUsed",
            used.into_iter().map(Value::from).collect(),
        );
        let required = std::mem::take(&mut self.required);
        self.array(
            "extensionsRequired",
            required.into_iter().map(Value::from).collect(),
        );
        if !self.bin.is_empty() {
            let mut buffer = json!({"byteLength": self.bin.len()});
            if !glb {
                let separate = match storage {
                    GltfBuffer::Auto => self.ctx.supports_sidecars(),
                    GltfBuffer::Separate => true,
                    GltfBuffer::Embedded => false,
                };
                if separate {
                    let name = format!("{}.bin", self.ctx.sidecar_stem());
                    self.ctx
                        .stage_sidecar(&name, || std::mem::take(&mut self.bin))?;
                    buffer["uri"] = Value::from(name);
                } else {
                    let mut uri = String::from("data:application/octet-stream;base64,");
                    STANDARD.encode_string(&self.bin, &mut uri);
                    buffer["uri"] = Value::String(uri);
                }
            }
            self.root
                .insert("buffers".into(), Value::Array(vec![buffer]));
        }
        let json = serde_json::to_vec(&self.root).map_err(|error| invalid(error.to_string()))?;
        if glb {
            write_glb(writer, &json, &self.bin)
        } else {
            writer.write_all(&json)?;
            Ok(())
        }
    }
}

const VERTEX_BUFFER: u32 = 34962;
const INDEX_BUFFER: u32 = 34963;

fn aligned(size: usize) -> Result<usize, ExportError> {
    size.checked_next_multiple_of(4)
        .ok_or_else(|| invalid("glTF chunk size overflow"))
}

fn write_glb(writer: &mut dyn Write, json: &[u8], bin: &[u8]) -> Result<(), ExportError> {
    let json_size = aligned(json.len())?;
    let bin_size = aligned(bin.len())?;
    let overhead = if bin.is_empty() { 20 } else { 28 };
    let len = json_size
        .checked_add(bin_size)
        .and_then(|size| size.checked_add(overhead))
        .and_then(|size| u32::try_from(size).ok())
        .ok_or_else(|| invalid("GLB container exceeds 4 GiB"))?;
    writer.write_all(b"glTF")?;
    writer.write_all(&2u32.to_le_bytes())?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&(json_size as u32).to_le_bytes())?;
    writer.write_all(b"JSON")?;
    writer.write_all(json)?;
    writer.write_all(&[b' '; 3][..json_size - json.len()])?;
    if !bin.is_empty() {
        writer.write_all(&(bin_size as u32).to_le_bytes())?;
        writer.write_all(b"BIN\0")?;
        writer.write_all(bin)?;
        writer.write_all(&[0; 3][..bin_size - bin.len()])?;
    }
    Ok(())
}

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
    let source = source
        .map(|source| metadata_value(ctx, source))
        .transpose()?;
    let mut others = others.peekable();
    if others.peek().is_none() {
        if let Some(source) = source {
            value.insert("extras".into(), source);
        }
    } else {
        let mut extras = match source {
            Some(Value::Object(map)) => map,
            Some(other) => Map::from_iter([("extras".into(), other)]),
            None => Map::new(),
        };
        for (key, item) in others {
            if let serde_json::map::Entry::Vacant(entry) = extras.entry(key.clone()) {
                entry.insert(metadata_value(ctx, item)?);
            }
        }
        value.insert("extras".into(), Value::Object(extras));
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

fn bounds<const N: usize>(accessor: &mut Value, rows: &[[f32; N]], include_zero: bool) {
    let Some(first) = rows
        .first()
        .copied()
        .or_else(|| include_zero.then_some([0.0; N]))
    else {
        return;
    };
    let mut low = if include_zero { [0.0; N] } else { first };
    let mut high = low;
    for row in rows {
        for (lane, &value) in row.iter().enumerate() {
            low[lane] = low[lane].min(value);
            high[lane] = high[lane].max(value);
        }
    }
    accessor["min"] = json!(low.as_slice());
    accessor["max"] = json!(high.as_slice());
}

fn unit<const N: usize>(value: [f32; N]) -> bool {
    (value
        .iter()
        .map(|&x| f64::from(x).powi(2))
        .sum::<f64>()
        .sqrt()
        - 1.0)
        .abs()
        <= 4.0 * f64::from(f32::EPSILON)
}
