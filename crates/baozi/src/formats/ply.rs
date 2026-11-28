//! Stanford Polygon File Format geometry and attributes.

use std::collections::HashMap;

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, CustomAttribute, CustomAttributeData,
    LogicalMesh, MeshId, MeshInstance, MeshInstanceId, MetadataMap, MetadataValue, Node, NodeId,
    Positions, Primitive, Scene, TexcoordChannel, TexcoordValues, TopologyKind, TypedAttribute,
};
use baozi_import::util::binary::BinaryReader;
use baozi_import::util::text::UTF8_BOM;
use baozi_import::{
    Diagnostic, FormatImporter, FormatInfo, ImportContext, ImportError, ImportErrorKind,
    ImportLimits, ImportMode, MatchConfidence, ProbeInput, SourceLocation, try_reserve,
};

const TEXT_CHUNK: usize = 4096;
const ITEMS_PER_CHECK: usize = 256;

/// Reads ASCII and binary PLY geometry and attributes.
#[derive(Default, Debug, Clone, Copy)]
pub struct PlyImporter;

impl FormatImporter for PlyImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("ply", "PLY", &["ply"])
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        let header = probe.header;
        let hint = probe.extension_hint;
        let header = header.strip_prefix(UTF8_BOM).unwrap_or(header);
        if header.starts_with(b"ply\n") || header.starts_with(b"ply\r") {
            MatchConfidence::High
        } else if hint.is_some_and(|hint| hint.eq_ignore_ascii_case("ply")) {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let (header, text) = Header::read(ctx, &bytes)?;
        header.decode(ctx, text)
    }
}

#[derive(Clone, Copy)]
struct Mark {
    start: usize,
    len: usize,
    line: Option<usize>,
}

impl Mark {
    fn location(self, ctx: &ImportContext<'_>) -> SourceLocation {
        self.location_at(ctx, 0, self.len)
    }

    fn location_at(self, ctx: &ImportContext<'_>, offset: usize, len: usize) -> SourceLocation {
        let start = self.start + offset;
        SourceLocation {
            path: Some(ctx.source_path().clone()),
            byte_span: Some(start..start + len),
            line: self.line,
            column: self.line.map(|_| offset + 1),
        }
    }

    fn error(self, ctx: &ImportContext<'_>, message: impl Into<String>) -> ImportError {
        ImportError::invalid_at(message, self.location(ctx))
    }

    fn attach(self, ctx: &ImportContext<'_>, error: ImportError) -> ImportError {
        match error.kind() {
            ImportErrorKind::InvalidData {
                message,
                location: None,
            } => self.error(ctx, message.clone()),
            _ => error,
        }
    }

    fn unsupported(
        self,
        ctx: &mut ImportContext<'_>,
        code: &'static str,
        message: impl Into<String>,
    ) -> Result<(), ImportError> {
        recover(ctx, code, message, self.location(ctx))
    }
}

fn recover(
    ctx: &mut ImportContext<'_>,
    code: &'static str,
    message: impl Into<String>,
    location: SourceLocation,
) -> Result<(), ImportError> {
    if ctx.mode() == ImportMode::Strict {
        return Err(ImportError::invalid_at(message, location));
    }
    ctx.warn(Diagnostic::warning(code, message).at(location));
    Ok(())
}

struct Text<'a> {
    remaining: &'a [u8],
    offset: usize,
    line: usize,
    warned_bare_cr: bool,
}

impl<'a> Text<'a> {
    fn mark(&self, len: usize) -> Mark {
        Mark {
            start: self.offset,
            len,
            line: Some(self.line),
        }
    }

    fn next(
        &mut self,
        ctx: &mut ImportContext<'_>,
        allow_utf8: bool,
    ) -> Result<(&'a str, Mark), ImportError> {
        if self.remaining.is_empty() {
            return Err(self.mark(0).error(ctx, "unexpected end of PLY text"));
        }
        let mut end = 0;
        let mut terminator = 0;
        for chunk in self.remaining.chunks(TEXT_CHUNK) {
            ctx.check_cancelled()?;
            if let Some(index) = chunk.iter().position(|&byte| {
                !(matches!(byte, b'\t' | b' '..=b'~') || allow_utf8 && !byte.is_ascii())
            }) {
                end += index;
                terminator = match &self.remaining[end..] {
                    [b'\n', ..] => 1,
                    [b'\r', b'\n', ..] => 2,
                    [b'\r', ..] => {
                        if !self.warned_bare_cr {
                            recover(
                                ctx,
                                "ply.bare_cr",
                                "bare CR line ending in PLY text",
                                self.mark(0).location_at(ctx, end, 1),
                            )?;
                            self.warned_bare_cr = true;
                        }
                        1
                    }
                    _ => {
                        return Err(ImportError::invalid_at(
                            "invalid PLY text byte",
                            self.mark(0).location_at(ctx, end, 1),
                        ));
                    }
                };
                break;
            }
            end += chunk.len();
        }
        let mark = self.mark(end);
        let line = std::str::from_utf8(&self.remaining[..end]).map_err(|error| {
            let offset = error.valid_up_to();
            let len = error.error_len().unwrap_or(end - offset);
            ImportError::invalid_at(
                "invalid UTF-8 in PLY text",
                mark.location_at(ctx, offset, len),
            )
        })?;
        self.remaining = &self.remaining[end + terminator..];
        self.offset += end + terminator;
        self.line += 1;
        Ok((line, mark))
    }
}

#[derive(Clone, Copy)]
enum Encoding {
    Ascii,
    Binary(bool),
}

#[derive(Clone, Copy)]
enum Scalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Scalar {
    fn parse(name: &str, ctx: &ImportContext<'_>, mark: Mark) -> Result<Self, ImportError> {
        match name {
            "char" | "int8" => Ok(Self::I8),
            "uchar" | "uint8" => Ok(Self::U8),
            "short" | "int16" => Ok(Self::I16),
            "ushort" | "uint16" => Ok(Self::U16),
            "int" | "int32" => Ok(Self::I32),
            "uint" | "uint32" => Ok(Self::U32),
            "float" | "float32" => Ok(Self::F32),
            "double" | "float64" => Ok(Self::F64),
            _ => Err(mark.error(ctx, "unknown PLY scalar type")),
        }
    }

    fn width(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }

    fn is_signed_integer(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32)
    }

    fn color_value(self, value: f64) -> f64 {
        match self {
            Self::I8 => (value - f64::from(i8::MIN)) / f64::from(u8::MAX),
            Self::U8 => value / f64::from(u8::MAX),
            Self::I16 => (value - f64::from(i16::MIN)) / f64::from(u16::MAX),
            Self::U16 => value / f64::from(u16::MAX),
            Self::I32 => (value - f64::from(i32::MIN)) / f64::from(u32::MAX),
            Self::U32 => value / f64::from(u32::MAX),
            Self::F32 | Self::F64 => value,
        }
    }
}

#[derive(Clone, Copy)]
enum Shape {
    Scalar(Scalar),
    List { count: Scalar, item: Scalar },
}

impl Shape {
    fn fixed(self) -> Scalar {
        match self {
            Self::Scalar(scalar) | Self::List { count: scalar, .. } => scalar,
        }
    }
}

struct Property<'a> {
    name: &'a str,
    shape: Shape,
    mark: Mark,
    field: Field,
}

struct Element<'a> {
    name: &'a str,
    count: usize,
    width: usize,
    properties: Vec<Property<'a>>,
    slots: HashMap<&'a str, usize>,
    mark: Mark,
}

struct Header<'a> {
    encoding: Encoding,
    elements: Vec<Element<'a>>,
    metadata: MetadataMap,
}

impl<'a> Header<'a> {
    fn read(ctx: &mut ImportContext<'_>, bytes: &'a [u8]) -> Result<(Self, Text<'a>), ImportError> {
        let mut text = Text {
            remaining: bytes,
            offset: 0,
            line: 1,
            warned_bare_cr: false,
        };
        if let Some(remaining) = bytes.strip_prefix(UTF8_BOM) {
            text.mark(UTF8_BOM.len())
                .unsupported(ctx, "ply.bom", "UTF-8 BOM in PLY header")?;
            text.remaining = remaining;
            text.offset = UTF8_BOM.len();
        }
        let (magic, mark) = text.next(ctx, false)?;
        if magic != "ply" {
            return Err(mark.error(ctx, "missing PLY magic"));
        }
        let mut only_bare_cr = &bytes[mark.start + mark.len..text.offset] == b"\r";
        let mut encoding = None;
        let mut elements: Vec<Element<'_>> = Vec::new();
        let mut element_names = HashMap::new();
        let mut comments = Vec::new();
        let mut obj_info = Vec::new();
        loop {
            let (source, mark) = text.next(ctx, true)?;
            let ending = &bytes[mark.start + mark.len..text.offset];
            let prior_bare_cr = only_bare_cr;
            only_bare_cr &= ending == b"\r";
            let mut line = source;
            let Some(keyword) = token(&mut line, ctx).map_err(|error| mark.attach(ctx, error))?
            else {
                continue;
            };
            if matches!(keyword, "comment" | "obj_info") {
                let values = if keyword == "comment" {
                    &mut comments
                } else {
                    &mut obj_info
                };
                push(
                    values,
                    MetadataValue::String(copy_text(ctx, line.get(1..).unwrap_or(""))?),
                    "PLY header metadata",
                )?;
                continue;
            }
            for (chunk_index, chunk) in source.as_bytes().chunks(TEXT_CHUNK).enumerate() {
                ctx.check_cancelled()?;
                if let Some(index) = chunk.iter().position(|byte| !byte.is_ascii()) {
                    let offset = chunk_index * TEXT_CHUNK + index;
                    return Err(ImportError::invalid_at(
                        "non-ASCII byte in PLY header syntax",
                        mark.location_at(ctx, offset, 1),
                    ));
                }
            }
            let mut args = [""; 5];
            for arg in &mut args {
                *arg = token(&mut line, ctx)
                    .map_err(|error| mark.attach(ctx, error))?
                    .unwrap_or("");
            }
            match (keyword, args) {
                ("format", [name, "1.0", "", ..]) if encoding.is_none() => {
                    encoding = Some(match name {
                        "ascii" => Encoding::Ascii,
                        "binary_little_endian" => Encoding::Binary(true),
                        "binary_big_endian" => Encoding::Binary(false),
                        _ => return Err(mark.error(ctx, "unknown PLY encoding")),
                    });
                }
                ("element", [name, count, "", ..]) if encoding.is_some() && !name.is_empty() => {
                    let count = count
                        .parse()
                        .map_err(|_| mark.error(ctx, "invalid PLY element count"))?;
                    insert_slot(&mut element_names, name, ctx, mark)?;
                    push(
                        &mut elements,
                        Element {
                            name,
                            count,
                            width: 0,
                            properties: Vec::new(),
                            slots: HashMap::new(),
                            mark,
                        },
                        "PLY elements",
                    )?;
                }
                ("property", args) => {
                    let (name, shape) = match args {
                        [ty, name, "", ..] if !name.is_empty() => {
                            (name, Shape::Scalar(Scalar::parse(ty, ctx, mark)?))
                        }
                        ["list", count, item, name, ""] if !name.is_empty() => {
                            let count = Scalar::parse(count, ctx, mark)?;
                            if count.is_float() {
                                return Err(mark.error(ctx, "PLY list counts must be integers"));
                            }
                            let item = Scalar::parse(item, ctx, mark)?;
                            (name, Shape::List { count, item })
                        }
                        _ => return Err(mark.error(ctx, "invalid PLY property declaration")),
                    };
                    let element = elements
                        .last_mut()
                        .ok_or_else(|| mark.error(ctx, "PLY property has no element"))?;
                    insert_slot(&mut element.slots, name, ctx, mark)?;
                    element.width = element
                        .width
                        .checked_add(shape.fixed().width())
                        .ok_or_else(|| mark.error(ctx, "PLY row width overflows"))?;
                    push(
                        &mut element.properties,
                        Property {
                            name,
                            shape,
                            mark,
                            field: Field::Ignore,
                        },
                        "PLY properties",
                    )?;
                }
                ("end_header", ["", ..]) if !ending.is_empty() => {
                    if prior_bare_cr
                        && ending == b"\r\n"
                        && encoding.is_some_and(|value| !matches!(value, Encoding::Ascii))
                    {
                        text.offset -= 1;
                        text.remaining = &bytes[text.offset..];
                    }
                    break;
                }
                _ => return Err(mark.error(ctx, "invalid PLY header declaration")),
            }
        }
        let encoding = encoding.ok_or_else(|| ImportError::invalid_data("missing PLY format"))?;
        let metadata = [("ply:comments", comments), ("ply:obj_info", obj_info)]
            .into_iter()
            .filter(|(_, values)| !values.is_empty())
            .map(|(key, values)| (key.into(), MetadataValue::Array(values)))
            .collect();
        Ok((
            Self {
                encoding,
                elements,
                metadata,
            },
            text,
        ))
    }

    fn decode(self, ctx: &mut ImportContext<'_>, text: Text<'a>) -> Result<Scene, ImportError> {
        let vertex = self
            .elements
            .iter()
            .find(|element| element.name == "vertex")
            .ok_or_else(|| ImportError::invalid_data("missing PLY vertex element"))?;
        let vertices = vertex.count;
        let limits = *ctx.limits();
        ImportLimits::check_count(
            "vertices",
            vertices,
            limits.max_vertices.min(u32::MAX as usize),
        )?;
        ImportLimits::check_count("meshes", 1, limits.max_meshes)?;
        ImportLimits::check_count("nodes", 1, limits.max_nodes)?;
        ImportLimits::check_count("node depth", 1, limits.max_depth)?;
        let has_vertex_normals = vertex
            .scalars(["nx", "ny", "nz"])
            .iter()
            .all(Option::is_some);
        let mut body = match self.encoding {
            Encoding::Ascii => Body::Ascii(text),
            Encoding::Binary(little) => Body::Binary(BinaryBody {
                reader: BinaryReader::new(text.remaining),
                little,
                offset: text.offset,
                fixed_remaining: self.binary_size(ctx, text.remaining.len())?,
            }),
        };
        ctx.report_progress(None, "ply-body")?;
        let mut vertex = Primitive::default();
        let mut surfaces = Vec::new();
        let mut indices = Indices {
            vertices,
            limit: limits.max_indices,
            used: 0,
        };
        for element in self.elements {
            let kind = match element.name {
                "vertex" => Kind::Vertex,
                "face" => Kind::Face,
                "tristrips" => Kind::Strip,
                _ => Kind::Ignored,
            };
            if kind == Kind::Ignored {
                element.mark.unsupported(
                    ctx,
                    "ply.element_ignored",
                    format!("skipping unsupported PLY element {}", element.name),
                )?;
            }
            let primitive = element.read(ctx, &mut body, kind, has_vertex_normals, &mut indices)?;
            if kind == Kind::Vertex {
                vertex = primitive;
            } else if primitive
                .indices
                .as_ref()
                .is_some_and(|indices| !indices.is_empty())
            {
                push(&mut surfaces, primitive, "PLY primitives")?;
            }
        }
        ctx.check_cancelled()?;
        body.finish(ctx)?;
        if surfaces.len() == 2 {
            ImportLimits::check_count("vertices", vertices.saturating_mul(2), limits.max_vertices)?;
            merge(&mut surfaces[1], duplicate_vertex(ctx, &vertex)?)?;
        }
        if let Some(surface) = surfaces.first_mut() {
            merge(surface, vertex)?;
        } else {
            push(&mut surfaces, vertex, "PLY primitives")?;
        }
        let node_id = NodeId(0);
        let mut node = Node::new();
        node.mesh_instances = vec![MeshInstanceId(0)];
        let mut mesh = LogicalMesh::new(surfaces);
        mesh.metadata = self.metadata;
        Ok(Scene {
            roots: vec![node_id],
            nodes: vec![node],
            meshes: vec![mesh],
            mesh_instances: vec![MeshInstance::new(MeshId(0), node_id)],
            ..Default::default()
        })
    }

    fn binary_size(&self, ctx: &ImportContext<'_>, available: usize) -> Result<usize, ImportError> {
        let mut remaining = available;
        for element in &self.elements {
            ctx.check_cancelled()?;
            if element.count != 0 && element.width == 0 {
                return Err(element
                    .mark
                    .error(ctx, "positive-count binary PLY element has no properties"));
            }
            remaining = element
                .width
                .checked_mul(element.count)
                .and_then(|size| remaining.checked_sub(size))
                .ok_or_else(|| {
                    element
                        .mark
                        .error(ctx, "binary PLY elements exceed the available payload")
                })?;
        }
        Ok(available - remaining)
    }
}

fn insert_slot<'a>(
    names: &mut HashMap<&'a str, usize>,
    name: &'a str,
    ctx: &ImportContext<'_>,
    mark: Mark,
) -> Result<(), ImportError> {
    names
        .try_reserve(1)
        .map_err(|_| ImportErrorKind::Allocation {
            resource: "PLY header names",
            additional: 1,
        })?;
    if names.insert(name, names.len()).is_some() {
        return Err(mark.error(ctx, format!("duplicate PLY declaration {name}")));
    }
    Ok(())
}

enum Body<'a> {
    Ascii(Text<'a>),
    Binary(BinaryBody<'a>),
}

struct BinaryBody<'a> {
    reader: BinaryReader<'a>,
    little: bool,
    offset: usize,
    // List items may only consume bytes beyond the fixed fields of unread records.
    fixed_remaining: usize,
}

impl BinaryBody<'_> {
    fn mark(&self, len: usize) -> Mark {
        Mark {
            start: self.offset + self.reader.position(),
            len,
            line: None,
        }
    }
}

impl<'a> Body<'a> {
    fn row(
        &mut self,
        ctx: &mut ImportContext<'_>,
        skip_blanks: bool,
    ) -> Result<(Row<'a, '_>, Mark), ImportError> {
        match self {
            Self::Ascii(text) => loop {
                let (line, mark) = text.next(ctx, false)?;
                if !skip_blanks || !line.trim_ascii_start().is_empty() {
                    return Ok((Row::Ascii(line), mark));
                }
            },
            Self::Binary(body) => {
                let mark = body.mark(body.reader.remaining().min(1));
                Ok((Row::Binary(body), mark))
            }
        }
    }

    fn finish(self, ctx: &mut ImportContext<'_>) -> Result<(), ImportError> {
        let trailing = match self {
            Self::Ascii(text) => text.mark(text.remaining.len()),
            Self::Binary(body) => body.mark(body.reader.remaining()),
        };
        if trailing.len != 0 {
            trailing.unsupported(
                ctx,
                "ply.trailing_data",
                "trailing data after declared PLY elements",
            )?;
        }
        Ok(())
    }
}

enum Row<'a, 'r> {
    Ascii(&'a str),
    Binary(&'r mut BinaryBody<'a>),
}

fn token<'a>(text: &mut &'a str, ctx: &ImportContext<'_>) -> Result<Option<&'a str>, ImportError> {
    while !text.is_empty() && matches!(text.as_bytes()[0], b' ' | b'\t') {
        let scan = text.len().min(TEXT_CHUNK);
        let trimmed = text.as_bytes()[..scan].trim_ascii_start();
        *text = &text[scan - trimmed.len()..];
        if !trimmed.is_empty() {
            break;
        }
        ctx.check_cancelled()?;
    }
    if text.is_empty() {
        return Ok(None);
    }
    let prefix = &text.as_bytes()[..text.len().min(TEXT_CHUNK + 1)];
    let end = prefix
        .iter()
        .position(|&byte| matches!(byte, b' ' | b'\t'))
        .unwrap_or(prefix.len());
    if end > TEXT_CHUNK {
        return Err(ImportError::invalid_data("oversized PLY token"));
    }
    let (word, remaining) = text.split_at(end);
    *text = remaining;
    Ok(Some(word))
}

impl Row<'_, '_> {
    fn scalar(&mut self, ctx: &ImportContext<'_>, ty: Scalar) -> Result<f64, ImportError> {
        let value = match self {
            Self::Ascii(text) => {
                let word = token(text, ctx)?
                    .ok_or_else(|| ImportError::invalid_data("missing PLY scalar"))?;
                macro_rules! parse {
                    ($ty:ty) => {
                        word.parse::<$ty>()
                            .map(f64::from)
                            .map_err(|_| ImportError::invalid_data("invalid PLY scalar"))?
                    };
                }
                match ty {
                    Scalar::I8 => parse!(i8),
                    Scalar::U8 => parse!(u8),
                    Scalar::I16 => parse!(i16),
                    Scalar::U16 => parse!(u16),
                    Scalar::I32 => parse!(i32),
                    Scalar::U32 => parse!(u32),
                    Scalar::F32 => parse!(f32),
                    Scalar::F64 => parse!(f64),
                }
            }
            Self::Binary(body) => {
                let reader = &mut body.reader;
                macro_rules! read {
                    ($le:ident, $be:ident) => {
                        f64::from(if body.little {
                            reader.$le()?
                        } else {
                            reader.$be()?
                        })
                    };
                }
                match ty {
                    Scalar::I8 => f64::from(reader.read_i8()?),
                    Scalar::U8 => f64::from(reader.read_u8()?),
                    Scalar::I16 => read!(read_i16_le, read_i16_be),
                    Scalar::U16 => read!(read_u16_le, read_u16_be),
                    Scalar::I32 => read!(read_i32_le, read_i32_be),
                    Scalar::U32 => read!(read_u32_le, read_u32_be),
                    Scalar::F32 => read!(read_f32_le, read_f32_be),
                    Scalar::F64 if body.little => reader.read_f64_le()?,
                    Scalar::F64 => reader.read_f64_be()?,
                }
            }
        };
        if value.is_finite() {
            Ok(value)
        } else {
            Err(ImportError::invalid_data("non-finite PLY scalar"))
        }
    }

    fn fixed(&mut self, ctx: &ImportContext<'_>, ty: Scalar) -> Result<f64, ImportError> {
        if let Self::Binary(body) = self {
            body.fixed_remaining -= ty.width();
        }
        self.scalar(ctx, ty)
    }

    fn list(
        &mut self,
        ctx: &ImportContext<'_>,
        count: Scalar,
        item: Scalar,
    ) -> Result<usize, ImportError> {
        let count = self.fixed(ctx, count)?;
        if count < 0.0 {
            return Err(ImportError::invalid_data("negative PLY list count"));
        }
        let count = count as usize;
        let possible = match self {
            Self::Ascii(text) => text.len() / 2,
            Self::Binary(body) => (body.reader.remaining() - body.fixed_remaining) / item.width(),
        };
        if count > possible {
            return Err(ImportError::invalid_data(
                "PLY list exceeds the available payload",
            ));
        }
        Ok(count)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Vertex,
    Face,
    Strip,
    Ignored,
}

#[derive(Clone, Copy)]
enum Field {
    Xyz(usize),
    Normal(usize),
    Uv(usize),
    Color(usize),
    Custom(usize),
    Indices,
    CornerUv,
    Ignore,
}

impl Element<'_> {
    fn scalars<const N: usize>(&self, names: [&str; N]) -> [Option<usize>; N] {
        names.map(|name| {
            self.slots
                .get(name)
                .copied()
                .filter(|&index| matches!(self.properties[index].shape, Shape::Scalar(_)))
        })
    }

    fn channel_slots<const N: usize>(
        &self,
        ctx: &mut ImportContext<'_>,
        groups: &[[&str; N]],
        required: usize,
        name: &str,
    ) -> Result<Option<[Option<usize>; N]>, ImportError> {
        let mut partial = false;
        for group in groups {
            let slots = self.scalars(*group);
            if slots[..required].iter().all(Option::is_some) {
                return Ok(Some(slots));
            }
            partial |= slots.iter().flatten().count() >= 2;
        }
        if partial {
            self.mark.unsupported(
                ctx,
                "ply.partial_channel",
                format!("retaining incomplete PLY {name} as custom scalar fields"),
            )?;
        }
        Ok(None)
    }

    fn layout(
        &mut self,
        ctx: &mut ImportContext<'_>,
        kind: Kind,
        has_vertex_normals: bool,
        capacity: usize,
    ) -> Result<Primitive, ImportError> {
        let mut output = Primitive::new(TopologyKind::Points, Positions::default());
        if kind == Kind::Ignored {
            return Ok(output);
        }
        let domain = if kind == Kind::Vertex {
            AttributeDomain::Vertex
        } else {
            AttributeDomain::Face
        };
        if kind == Kind::Vertex {
            let xyz = self.scalars(["x", "y", "z"]);
            if !xyz.iter().all(Option::is_some) {
                return Err(self
                    .mark
                    .error(ctx, "PLY vertex requires scalar x, y and z"));
            }
            self.bind(xyz, Field::Xyz);
            let wide = xyz.into_iter().flatten().any(|index| {
                matches!(
                    self.properties[index].shape.fixed(),
                    Scalar::F64 | Scalar::I32 | Scalar::U32
                )
            });
            output.positions = if wide {
                Positions::F64(reserved(capacity, "PLY positions")?)
            } else {
                Positions::F32(reserved(capacity, "PLY positions")?)
            };
            if let Some(uv) = self.channel_slots(
                ctx,
                &[["s", "t"], ["u", "v"], ["texture_u", "texture_v"]],
                2,
                "texcoords",
            )? {
                self.bind(uv, Field::Uv);
                output
                    .texcoords
                    .push(texcoords(domain, reserved(capacity, "PLY vertex UVs")?));
            }
        }
        if (kind == Kind::Vertex || !has_vertex_normals)
            && let Some(normal) = self.channel_slots(ctx, &[["nx", "ny", "nz"]], 3, "normals")?
        {
            self.bind(normal, Field::Normal);
            output.normals = Some(TypedAttribute {
                domain,
                values: reserved(capacity, "PLY normals")?,
            });
        }
        if let Some(rgba) = self.channel_slots(
            ctx,
            &[
                ["red", "green", "blue", "alpha"],
                ["r", "g", "b", "a"],
                [
                    "diffuse_red",
                    "diffuse_green",
                    "diffuse_blue",
                    "diffuse_alpha",
                ],
            ],
            3,
            "colors",
        )? {
            if let Some(&index) = rgba
                .iter()
                .flatten()
                .find(|&&index| self.properties[index].shape.fixed().is_signed_integer())
            {
                self.properties[index].mark.unsupported(
                    ctx,
                    "ply.signed_color",
                    "normalizing signed integer PLY color components",
                )?;
            }
            self.bind(rgba, Field::Color);
            let integer_rgb = rgba[..3]
                .iter()
                .flatten()
                .all(|&index| !self.properties[index].shape.fixed().is_float());
            output.colors.push(ColorChannel {
                name: None,
                domain,
                color_space: if integer_rgb {
                    ColorInterpretation::SrgbColor
                } else {
                    ColorInterpretation::LinearColor
                },
                values: reserved(capacity, "PLY colors")?,
            });
        }
        let mut topology = false;
        for (index, property) in self.properties.iter_mut().enumerate() {
            poll(ctx, index)?;
            if matches!(property.shape, Shape::List { .. })
                && matches!(kind, Kind::Face | Kind::Strip)
                && matches!(property.name, "vertex_indices" | "vertex_index")
            {
                if topology
                    || !matches!(property.shape, Shape::List { item, .. } if !item.is_float())
                {
                    return Err(property
                        .mark
                        .error(ctx, "PLY topology needs one integer vertex-index list"));
                }
                property.field = Field::Indices;
                topology = true;
            } else if matches!(property.shape, Shape::List { .. })
                && kind == Kind::Face
                && property.name == "texcoord"
            {
                if !matches!(property.shape, Shape::List { item, .. } if item.is_float()) {
                    return Err(property
                        .mark
                        .error(ctx, "PLY face.texcoord must be a floating-point list"));
                }
                property.field = Field::CornerUv;
                if self.count != 0 {
                    output
                        .texcoords
                        .push(texcoords(AttributeDomain::Corner, Vec::new()));
                }
            } else if matches!(property.field, Field::Ignore) {
                match property.shape {
                    Shape::Scalar(ty) => {
                        property.field = Field::Custom(output.custom_attributes.len());
                        push(
                            &mut output.custom_attributes,
                            custom(ctx, property.name, domain, ty, capacity)?,
                            "PLY custom attributes",
                        )?;
                    }
                    Shape::List { .. } if self.count != 0 => property.mark.unsupported(
                        ctx,
                        "ply.list_ignored",
                        format!(
                            "skipping unsupported PLY list {}.{}",
                            self.name, property.name
                        ),
                    )?,
                    Shape::List { .. } => {}
                }
            }
        }
        if matches!(kind, Kind::Face | Kind::Strip) && self.count != 0 && !topology {
            return Err(self.mark.error(ctx, "missing PLY vertex-index list"));
        }
        if matches!(kind, Kind::Face | Kind::Strip) {
            output.topology = TopologyKind::Triangles;
            output.indices = Some(Vec::new());
        }
        Ok(output)
    }

    fn read(
        mut self,
        ctx: &mut ImportContext<'_>,
        body: &mut Body<'_>,
        kind: Kind,
        has_vertex_normals: bool,
        indices: &mut Indices,
    ) -> Result<Primitive, ImportError> {
        let strict = ctx.mode() == ImportMode::Strict;
        if kind == Kind::Face && strict {
            indices.check(self.count.saturating_mul(3))?;
        }
        let capacity = if matches!(body, Body::Binary(_)) {
            match kind {
                Kind::Face => self.count.min((indices.limit - indices.used) / 3),
                Kind::Strip => 0,
                _ => self.count,
            }
        } else {
            0
        };
        let mut output = self.layout(ctx, kind, has_vertex_normals, capacity)?;
        let mut record = Record {
            xyz: [0.0; 3],
            normal: [0.0; 3],
            uv: [0.0; 2],
            rgba: [0.0, 0.0, 0.0, 1.0],
            color_clamped: false,
            custom: reserved(output.custom_attributes.len(), "PLY scalar record")?,
        };
        record.custom.resize(output.custom_attributes.len(), 0.0);
        let mut sizes = reserved(
            if kind == Kind::Face { capacity } else { 0 },
            "PLY face sizes",
        )?;
        let strip_attribute_width = if kind == Kind::Strip {
            let mut width = usize::from(output.normals.is_some()) * std::mem::size_of::<[f32; 3]>()
                + output.colors.len() * std::mem::size_of::<[f32; 4]>();
            for attribute in &output.custom_attributes {
                width += match &attribute.data {
                    CustomAttributeData::F64(_) => std::mem::size_of::<f64>(),
                    CustomAttributeData::F32(_)
                    | CustomAttributeData::I32(_)
                    | CustomAttributeData::U32(_) => std::mem::size_of::<u32>(),
                    _ => {
                        return Err(ImportError::invalid_data(
                            "unsupported PLY custom attribute storage",
                        ));
                    }
                };
            }
            width
        } else {
            0
        };
        let strip_attribute_limit =
            usize::try_from(ctx.limits().max_total_bytes).unwrap_or(usize::MAX);
        let skip_blanks = !strict && !self.properties.is_empty();
        let mut warned_color_clamp = false;
        let mut skipped_faces = None;
        let mut polygon = false;
        for index in 0..self.count {
            poll(ctx, index)?;
            let (mut row, mark) = body.row(ctx, skip_blanks)?;
            let (corners, repetitions) = record
                .read(ctx, &mut row, &self.properties, &mut output, kind, indices)
                .map_err(|error| mark.attach(ctx, error))?;
            if kind == Kind::Face {
                if corners == 2 {
                    skipped_faces.get_or_insert((mark, 0_usize)).1 += 1;
                    continue;
                }
                polygon |= corners != 3;
                push(&mut sizes, corners as u32, "PLY face sizes")?;
            }
            if record.color_clamped && !warned_color_clamp {
                mark.unsupported(
                    ctx,
                    "ply.color_clamped",
                    "clamping PLY floating-point color components to [0, 1]",
                )?;
                warned_color_clamp = true;
            }
            if kind != Kind::Ignored && repetitions != 0 {
                if strip_attribute_width != 0 {
                    let bytes = output
                        .face_count()
                        .checked_mul(strip_attribute_width)
                        .ok_or_else(|| {
                            ImportError::invalid_data("PLY strip attribute size overflow")
                        })?;
                    ImportLimits::check_count(
                        "PLY strip attribute bytes",
                        bytes,
                        strip_attribute_limit,
                    )?;
                }
                record.emit(ctx, &mut output, kind, repetitions)?;
            }
        }
        if let Some((mark, count)) = skipped_faces {
            mark.unsupported(
                ctx,
                "ply.degenerate_face",
                format!("skipped {count} two-vertex PLY face records"),
            )?;
        }
        if polygon {
            output.topology = TopologyKind::Polygons;
            output.polygon_face_sizes = Some(sizes);
        }
        Ok(output)
    }

    fn bind<const N: usize>(&mut self, slots: [Option<usize>; N], field: fn(usize) -> Field) {
        for (lane, index) in slots.into_iter().enumerate() {
            if let Some(index) = index {
                self.properties[index].field = field(lane);
            }
        }
    }
}

struct Record {
    xyz: [f64; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    rgba: [f32; 4],
    color_clamped: bool,
    custom: Vec<f64>,
}

#[derive(Clone, Copy)]
struct Indices {
    vertices: usize,
    limit: usize,
    used: usize,
}

impl Indices {
    fn check(self, count: usize) -> Result<(), ImportError> {
        ImportLimits::check_count("indices", self.used.saturating_add(count), self.limit)
    }

    fn take(&mut self, count: usize) -> Result<(), ImportError> {
        self.check(count)?;
        self.used += count;
        Ok(())
    }

    fn vertex(self, value: f64) -> Result<u32, ImportError> {
        if value < 0.0 || value >= self.vertices as f64 {
            return Err(ImportError::invalid_data(
                "PLY vertex index is out of bounds",
            ));
        }
        Ok(value as u32)
    }
}

impl Record {
    fn read(
        &mut self,
        ctx: &ImportContext<'_>,
        row: &mut Row<'_, '_>,
        properties: &[Property<'_>],
        output: &mut Primitive,
        kind: Kind,
        budget: &mut Indices,
    ) -> Result<(usize, usize), ImportError> {
        let mut face = None;
        let mut uv = None;
        let mut repetitions = 1;
        let min_face_corners = if ctx.mode() == ImportMode::Strict {
            3
        } else {
            2
        };
        self.color_clamped = false;
        for (index, property) in properties.iter().enumerate() {
            poll(ctx, index)?;
            match property.shape {
                Shape::Scalar(ty) => {
                    let value = row.fixed(ctx, ty)?;
                    match property.field {
                        Field::Xyz(lane) => self.xyz[lane] = value,
                        Field::Normal(lane) => self.normal[lane] = finite_f32(value)?,
                        Field::Uv(lane) => self.uv[lane] = finite_f32(value)?,
                        Field::Color(lane) => {
                            let value = ty.color_value(value);
                            let value = if (0.0..=1.0).contains(&value) {
                                value
                            } else {
                                if ctx.mode() == ImportMode::Strict {
                                    return Err(ImportError::invalid_data(
                                        "invalid PLY color component",
                                    ));
                                }
                                self.color_clamped = true;
                                value.clamp(0.0, 1.0)
                            };
                            self.rgba[lane] = value as f32;
                        }
                        Field::Custom(slot) => self.custom[slot] = value,
                        _ => {}
                    }
                }
                Shape::List { count, item } => {
                    let count = row.list(ctx, count, item)?;
                    match property.field {
                        Field::Indices => {
                            let indices = output.indices.get_or_insert_with(Vec::new);
                            if kind == Kind::Strip {
                                repetitions = strip(ctx, row, item, count, indices, budget)?;
                            } else {
                                if count < min_face_corners {
                                    return Err(ImportError::invalid_data(
                                        "PLY face needs at least three indices",
                                    ));
                                }
                                check_uv(Some(count), uv)?;
                                let keep = count >= 3;
                                if keep {
                                    budget.take(count)?;
                                    try_reserve(indices, count, "PLY face indices")?;
                                }
                                for index in 0..count {
                                    poll(ctx, index)?;
                                    let vertex = budget.vertex(row.scalar(ctx, item)?)?;
                                    if keep {
                                        indices.push(vertex);
                                    }
                                }
                                face = Some(count);
                            }
                        }
                        Field::CornerUv => {
                            let pairs = count / 2;
                            if !count.is_multiple_of(2) || pairs < min_face_corners {
                                return Err(ImportError::invalid_data(
                                    "PLY face.texcoord needs two values per corner",
                                ));
                            }
                            check_uv(face, Some(pairs))?;
                            let keep = pairs >= 3;
                            let values = channel_values(&mut output.texcoords[0]);
                            if keep {
                                if face.is_none() {
                                    budget.check(pairs)?;
                                }
                                try_reserve(values, pairs, "PLY corner UVs")?;
                            }
                            for index in 0..pairs {
                                poll(ctx, index)?;
                                let pair = [
                                    finite_f32(row.scalar(ctx, item)?)?,
                                    finite_f32(row.scalar(ctx, item)?)?,
                                ];
                                if keep {
                                    values.push(pair);
                                }
                            }
                            uv = Some(pairs);
                        }
                        _ => {
                            for index in 0..count {
                                poll(ctx, index)?;
                                row.scalar(ctx, item)?;
                            }
                        }
                    }
                }
            }
        }
        if let Row::Ascii(text) = row
            && token(text, ctx)?.is_some()
        {
            return Err(ImportError::invalid_data("trailing tokens in PLY record"));
        }
        Ok((face.unwrap_or(0), repetitions))
    }

    fn emit(
        &self,
        ctx: &ImportContext<'_>,
        output: &mut Primitive,
        kind: Kind,
        repetitions: usize,
    ) -> Result<(), ImportError> {
        if kind == Kind::Vertex {
            match &mut output.positions {
                Positions::F32(values) => {
                    push(values, self.xyz.map(|value| value as f32), "PLY positions")?
                }
                Positions::F64(values) => push(values, self.xyz, "PLY positions")?,
                _ => {
                    return Err(ImportError::invalid_data(
                        "unsupported PLY position storage",
                    ));
                }
            }
            if let Some(channel) = output.texcoords.first_mut() {
                push(channel_values(channel), self.uv, "PLY vertex UVs")?;
            }
        }
        if let Some(normals) = &mut output.normals {
            repeat(ctx, &mut normals.values, self.normal, repetitions)?;
        }
        if let Some(color) = output.colors.first_mut() {
            repeat(ctx, &mut color.values, self.rgba, repetitions)?;
        }
        for (index, (attribute, &value)) in output
            .custom_attributes
            .iter_mut()
            .zip(&self.custom)
            .enumerate()
        {
            poll(ctx, index)?;
            match &mut attribute.data {
                CustomAttributeData::F32(values) => repeat(ctx, values, value as f32, repetitions)?,
                CustomAttributeData::F64(values) => repeat(ctx, values, value, repetitions)?,
                CustomAttributeData::I32(values) => repeat(ctx, values, value as i32, repetitions)?,
                CustomAttributeData::U32(values) => repeat(ctx, values, value as u32, repetitions)?,
                _ => {
                    return Err(ImportError::invalid_data(
                        "unsupported PLY custom attribute storage",
                    ));
                }
            }
        }
        Ok(())
    }
}

fn strip(
    ctx: &ImportContext<'_>,
    row: &mut Row<'_, '_>,
    item: Scalar,
    count: usize,
    indices: &mut Vec<u32>,
    budget: &mut Indices,
) -> Result<usize, ImportError> {
    let start = indices.len();
    let mut previous = [0; 2];
    let mut segment: usize = 0;
    for index in 0..count {
        poll(ctx, index)?;
        let value = row.scalar(ctx, item)?;
        if value == -1.0 {
            check_strip_length(segment)?;
            segment = 0;
            continue;
        }
        let vertex = budget.vertex(value)?;
        if segment < 2 {
            previous[segment] = vertex;
        } else {
            budget.take(3)?;
            try_reserve(indices, 3, "PLY strip indices")?;
            let first = segment % 2;
            indices.extend_from_slice(&[previous[first], previous[1 - first], vertex]);
            previous = [previous[1], vertex];
        }
        segment += 1;
    }
    check_strip_length(segment)?;
    Ok((indices.len() - start) / 3)
}

fn check_strip_length(count: usize) -> Result<(), ImportError> {
    if matches!(count, 1 | 2) {
        return Err(ImportError::invalid_data(
            "PLY triangle strip needs at least three indices per segment",
        ));
    }
    Ok(())
}

fn check_uv(face: Option<usize>, uv: Option<usize>) -> Result<(), ImportError> {
    if let (Some(face), Some(uv)) = (face, uv)
        && face != uv
    {
        return Err(ImportError::invalid_data(
            "PLY face.texcoord needs two values per corner",
        ));
    }
    Ok(())
}

fn finite_f32(value: f64) -> Result<f32, ImportError> {
    let value = value as f32;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(ImportError::invalid_data(
            "PLY attribute exceeds finite f32 range",
        ))
    }
}

fn channel_values(channel: &mut TexcoordChannel) -> &mut Vec<[f32; 2]> {
    let TexcoordValues::Vec2(values) = &mut channel.values else {
        unreachable!()
    };
    values
}

fn texcoords(domain: AttributeDomain, values: Vec<[f32; 2]>) -> TexcoordChannel {
    TexcoordChannel {
        name: None,
        domain,
        values: TexcoordValues::Vec2(values),
    }
}

fn custom(
    ctx: &ImportContext<'_>,
    name: &str,
    domain: AttributeDomain,
    ty: Scalar,
    capacity: usize,
) -> Result<CustomAttribute, ImportError> {
    const RESOURCE: &str = "PLY custom scalar values";
    let data = match ty {
        Scalar::F32 => CustomAttributeData::F32(reserved(capacity, RESOURCE)?),
        Scalar::F64 => CustomAttributeData::F64(reserved(capacity, RESOURCE)?),
        Scalar::I8 | Scalar::I16 | Scalar::I32 => {
            CustomAttributeData::I32(reserved(capacity, RESOURCE)?)
        }
        Scalar::U8 | Scalar::U16 | Scalar::U32 => {
            CustomAttributeData::U32(reserved(capacity, RESOURCE)?)
        }
    };
    Ok(CustomAttribute {
        name: copy_text(ctx, name)?,
        domain,
        data,
        lanes: 1,
    })
}

fn merge(surface: &mut Primitive, mut vertex: Primitive) -> Result<(), ImportError> {
    surface.positions = vertex.positions;
    surface.normals = vertex.normals.or(surface.normals.take());
    prepend(&mut surface.texcoords, &mut vertex.texcoords)?;
    prepend(&mut surface.colors, &mut vertex.colors)?;
    prepend(
        &mut surface.custom_attributes,
        &mut vertex.custom_attributes,
    )?;
    Ok(())
}

fn prepend<T>(target: &mut Vec<T>, prefix: &mut Vec<T>) -> Result<(), ImportError> {
    try_reserve(prefix, target.len(), "PLY merged channels")?;
    prefix.append(target);
    std::mem::swap(target, prefix);
    Ok(())
}

fn duplicate_vertex(ctx: &ImportContext<'_>, source: &Primitive) -> Result<Primitive, ImportError> {
    let positions = match &source.positions {
        Positions::F32(values) => Positions::F32(copy_values(ctx, values)?),
        Positions::F64(values) => Positions::F64(copy_values(ctx, values)?),
        _ => {
            return Err(ImportError::invalid_data(
                "unsupported PLY position storage",
            ));
        }
    };
    let mut output = Primitive::new(TopologyKind::Points, positions);
    if let Some(normals) = &source.normals {
        output.normals = Some(TypedAttribute {
            domain: normals.domain,
            values: copy_values(ctx, &normals.values)?,
        });
    }
    for channel in &source.texcoords {
        let TexcoordValues::Vec2(values) = &channel.values else {
            unreachable!()
        };
        output
            .texcoords
            .push(texcoords(channel.domain, copy_values(ctx, values)?));
    }
    for channel in &source.colors {
        output.colors.push(ColorChannel {
            name: None,
            domain: channel.domain,
            color_space: channel.color_space,
            values: copy_values(ctx, &channel.values)?,
        });
    }
    output.custom_attributes = reserved(source.custom_attributes.len(), "PLY custom attributes")?;
    for attr in &source.custom_attributes {
        let data = match &attr.data {
            CustomAttributeData::F32(values) => CustomAttributeData::F32(copy_values(ctx, values)?),
            CustomAttributeData::F64(values) => CustomAttributeData::F64(copy_values(ctx, values)?),
            CustomAttributeData::I32(values) => CustomAttributeData::I32(copy_values(ctx, values)?),
            CustomAttributeData::U32(values) => CustomAttributeData::U32(copy_values(ctx, values)?),
            _ => {
                return Err(ImportError::invalid_data(
                    "unsupported PLY custom attribute storage",
                ));
            }
        };
        output.custom_attributes.push(CustomAttribute {
            name: copy_text(ctx, &attr.name)?,
            domain: attr.domain,
            data,
            lanes: attr.lanes,
        });
    }
    Ok(output)
}

fn reserved<T>(len: usize, resource: &'static str) -> Result<Vec<T>, ImportError> {
    let mut values = Vec::new();
    try_reserve(&mut values, len, resource)?;
    Ok(values)
}

fn push<T>(values: &mut Vec<T>, value: T, resource: &'static str) -> Result<(), ImportError> {
    try_reserve(values, 1, resource)?;
    values.push(value);
    Ok(())
}

fn repeat<T: Copy>(
    ctx: &ImportContext<'_>,
    values: &mut Vec<T>,
    value: T,
    count: usize,
) -> Result<(), ImportError> {
    try_reserve(values, count, "PLY attribute values")?;
    let mut remaining = count;
    while remaining > 0 {
        let batch = remaining.min(ITEMS_PER_CHECK);
        if count > ITEMS_PER_CHECK {
            ctx.check_cancelled()?;
        }
        values.resize(values.len() + batch, value);
        remaining -= batch;
    }
    Ok(())
}

fn copy_text(ctx: &ImportContext<'_>, text: &str) -> Result<String, ImportError> {
    let mut copy = String::new();
    copy.try_reserve(text.len())
        .map_err(|_| ImportErrorKind::Allocation {
            resource: "PLY text",
            additional: text.len(),
        })?;
    let mut start = 0;
    while start < text.len() {
        ctx.check_cancelled()?;
        let mut end = (start + TEXT_CHUNK).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        copy.push_str(&text[start..end]);
        start = end;
    }
    Ok(copy)
}

fn copy_values<T: Copy>(ctx: &ImportContext<'_>, values: &[T]) -> Result<Vec<T>, ImportError> {
    let mut copy = reserved(values.len(), "PLY vertex channels")?;
    for chunk in values.chunks(ITEMS_PER_CHECK) {
        ctx.check_cancelled()?;
        copy.extend_from_slice(chunk);
    }
    Ok(copy)
}

fn poll(ctx: &ImportContext<'_>, index: usize) -> Result<(), ImportError> {
    if index.is_multiple_of(ITEMS_PER_CHECK) {
        ctx.check_cancelled()?;
    }
    Ok(())
}
