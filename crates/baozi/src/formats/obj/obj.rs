use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::sync::Arc;

use baozi_core::{
    AttributeDomain, ColorChannel, ColorInterpretation, CustomAttribute, CustomAttributeData,
    LegacyMaterial, LogicalMesh, Material, MaterialId, MeshId, MeshInstance, MeshInstanceId,
    MetadataValue, Node, NodeId, Positions, Primitive, Scene, SceneSpace, ShadingModel,
    TexcoordChannel, TexcoordValues, TopologyKind, TypedAttribute,
};
use baozi_import::{
    AssetPath, Diagnostic, ImportContext, ImportError, ImportErrorKind, ImportLimits, ImportMode,
    IoError, MatchConfidence, PathError, SourceLocation, try_reserve,
    util::text::{TextLine, TextScanner},
};

use super::{mtl, not_found, path_operand, uncomment_quoted};

const MAX_RECORD_BYTES: usize = 1024 * 1024;
const MAX_NAME_BYTES: usize = 64 * 1024;
const MAX_NUMBER_BYTES: usize = 128;
const SCAN_CHUNK: usize = 64 * 1024;
const GEOMETRY_CHUNK: usize = 4096;

pub(super) fn probe(header: &[u8]) -> MatchConfidence {
    let text = std::str::from_utf8(header).unwrap_or_else(|error| {
        std::str::from_utf8(&header[..error.valid_up_to()]).unwrap_or_default()
    });
    let mut positions = 0;
    for line in TextScanner::new(text) {
        let (keyword, args) = statement(uncomment(line.text));
        if keyword == "v" && vertex(args).is_some() {
            positions += 1;
        } else if positions > 0
            && let Some(kind) = ElementKind::from_keyword(keyword)
        {
            let mut count = 0;
            let valid = args.split_ascii_whitespace().all(|token| {
                count += 1;
                parse_corner(token, kind, [u32::MAX as usize; 3]).is_some()
            });
            if valid && count >= kind.minimum() {
                return MatchConfidence::High;
            }
        }
    }
    if positions >= 3 {
        MatchConfidence::Medium
    } else {
        MatchConfidence::None
    }
}

pub(super) fn read(
    text: &str,
    has_original_offsets: bool,
    origin: &AssetPath,
    space: SceneSpace,
    ctx: &mut ImportContext<'_>,
) -> Result<Scene, ImportError> {
    let mut parser = Parser {
        scene: Scene {
            space,
            ..Scene::default()
        },
        ..Parser::default()
    };
    scan_statements(
        text,
        has_original_offsets,
        origin,
        ctx,
        |record, location, ctx| parser.parse(record, location, ctx),
    )?;
    parser.finish(ctx)
}

pub(super) fn scan_statements<'a>(
    text: &str,
    has_original_offsets: bool,
    origin: &'a AssetPath,
    ctx: &mut ImportContext<'_>,
    mut visit: impl FnMut(&str, Location<'a>, &mut ImportContext<'_>) -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    let mut joined = String::new();
    let mut pending = None;
    let mut library_quotes = None;
    let mut next_poll = SCAN_CHUNK;
    for line in TextScanner::new(text) {
        let end = line.byte_offset.saturating_add(line.text.len());
        if end >= next_poll {
            ctx.check_cancelled()?;
            next_poll = end.saturating_add(SCAN_CHUNK);
        }
        ImportLimits::check_count("OBJ line bytes", line.text.len(), MAX_RECORD_BYTES)?;
        if pending.is_none() {
            library_quotes =
                (line.text.split_ascii_whitespace().next() == Some("mtllib")).then_some(false);
        }
        let piece = match &mut library_quotes {
            Some(quoted) => uncomment_quoted(line.text, quoted),
            None => uncomment(line.text),
        }
        .trim_ascii_end();
        let location = Location::new(origin, line, has_original_offsets);
        let continuation = piece.strip_suffix('\\');
        if let Some(start) = pending.or_else(|| continuation.map(|_| location)) {
            let segment = continuation.unwrap_or(piece).trim_ascii();
            let extra = segment.len() + usize::from(continuation.is_some());
            ImportLimits::check_count("OBJ record bytes", joined.len() + extra, MAX_RECORD_BYTES)?;
            reserve_string(&mut joined, extra)?;
            joined.push_str(segment);
            if continuation.is_some() {
                joined.push(' ');
                pending = Some(start);
            } else {
                visit(&joined, start, ctx)?;
                joined.clear();
                pending = None;
            }
        } else {
            visit(piece, location, ctx)?;
        }
    }
    ctx.check_cancelled()?;
    if let Some(location) = pending {
        return Err(location.error("unterminated OBJ line continuation"));
    }
    Ok(())
}

fn uncomment(text: &str) -> &str {
    text.split_once('#').map_or(text, |(head, _)| head)
}

pub(super) fn statement(text: &str) -> (&str, &str) {
    let text = text.trim_ascii_start();
    let end = text
        .find(|ch: char| ch.is_ascii_whitespace())
        .unwrap_or(text.len());
    let (keyword, rest) = text.split_at(end);
    (keyword, rest.trim_ascii())
}

#[derive(Clone, Copy)]
pub(super) struct Location<'a> {
    pub(super) origin: &'a AssetPath,
    line: usize,
    column: usize,
    byte_span: Option<[usize; 2]>,
}

impl<'a> Location<'a> {
    fn new(origin: &'a AssetPath, line: TextLine<'_>, has_original_offsets: bool) -> Self {
        let indentation = line.text.len() - line.text.trim_ascii_start().len();
        Self {
            origin,
            line: line.number,
            column: 1 + indentation,
            byte_span: has_original_offsets.then_some([
                line.byte_offset + indentation,
                line.byte_offset + line.text.len(),
            ]),
        }
    }

    pub(super) fn source(self) -> SourceLocation {
        SourceLocation {
            path: Some(self.origin.clone()),
            line: Some(self.line),
            column: Some(self.column),
            byte_span: self.byte_span.map(|[start, end]| start..end),
        }
    }

    fn error(self, message: impl Into<String>) -> ImportError {
        ImportError::invalid_at(message, self.source())
    }

    fn warn(self, ctx: &mut ImportContext<'_>, code: &'static str, message: impl Into<String>) {
        ctx.warn(Diagnostic::warning(code, message).at(self.source()));
    }
}

#[derive(Clone, Copy)]
struct SourceVertex {
    position: [f32; 3],
    color: Option<NonZeroU32>,
}

#[derive(Clone, Copy)]
struct VertexColor {
    rgba: [f32; 4],
    components: u32,
}

#[derive(Clone, Copy)]
struct SourceUv {
    value: [f32; 3],
    width: u8,
}

#[derive(Default)]
struct Geometry {
    vertices: Vec<SourceVertex>,
    colors: Vec<VertexColor>,
    texcoords: Vec<SourceUv>,
    normals: Vec<[f32; 3]>,
}

#[derive(Clone, Copy)]
struct Corner {
    vertex: u32,
    texcoord: Option<NonZeroU32>,
    normal: Option<NonZeroU32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ElementKind {
    Point,
    Line,
    Face,
}

impl ElementKind {
    fn from_keyword(keyword: &str) -> Option<Self> {
        match keyword {
            "p" => Some(Self::Point),
            "l" => Some(Self::Line),
            "f" => Some(Self::Face),
            _ => None,
        }
    }

    fn minimum(self) -> usize {
        match self {
            Self::Point => 1,
            Self::Line => 2,
            Self::Face => 3,
        }
    }

    fn topology(self, count: usize) -> TopologyKind {
        match self {
            Self::Point => TopologyKind::Points,
            Self::Line => TopologyKind::Lines,
            Self::Face if count == 3 => TopologyKind::Triangles,
            Self::Face => TopologyKind::Polygons,
        }
    }

    fn index_count(self, count: usize) -> usize {
        if self == Self::Line {
            2 * (count - 1)
        } else {
            count
        }
    }
}

fn parse_corner(token: &str, kind: ElementKind, [v, vt, vn]: [usize; 3]) -> Option<Corner> {
    if token.len() > 3 * MAX_NUMBER_BYTES + 2 {
        return None;
    }
    let mut parts = token.split('/');
    let vertex = index(parts.next()?, v)?.get() - 1;
    let texcoord = parts.next();
    let normal = parts.next();
    match kind {
        ElementKind::Point if texcoord.is_some() => return None,
        ElementKind::Line if normal.is_some() || texcoord == Some("") => return None,
        ElementKind::Face if parts.next().is_some() => return None,
        _ => {}
    }
    Some(Corner {
        vertex,
        texcoord: match texcoord {
            Some(value) if !value.is_empty() => Some(index(value, vt)?),
            _ => None,
        },
        normal: match normal {
            Some(value) if !value.is_empty() => Some(index(value, vn)?),
            _ => None,
        },
    })
}

fn index(token: &str, len: usize) -> Option<NonZeroU32> {
    if token.len() > MAX_NUMBER_BYTES {
        return None;
    }
    let raw = token.parse::<i64>().ok()?;
    let resolved = if raw < 0 { len as i64 + raw + 1 } else { raw };
    let resolved = NonZeroU32::new(u32::try_from(resolved).ok()?)?;
    (resolved.get() as usize <= len).then_some(resolved)
}

fn row(index: NonZeroU32) -> usize {
    index.get() as usize - 1
}

fn components<const N: usize>(args: &str) -> Option<([f32; N], usize)> {
    let mut values = [0.0; N];
    let mut count = 0;
    for arg in args.split_ascii_whitespace() {
        if arg.len() > MAX_NUMBER_BYTES {
            return None;
        }
        let value = arg.parse::<f32>().ok()?;
        if !value.is_finite() {
            return None;
        }
        *values.get_mut(count)? = value;
        count += 1;
    }
    Some((values, count))
}

fn vertex(args: &str) -> Option<([f32; 3], Option<VertexColor>)> {
    let ([x, y, z, r, g, b, a], count) = components(args)?;
    let position = [x, y, z];
    match count {
        3 => Some((position, None)),
        4 if r != 0.0 => {
            let position = position.map(|component| component / r);
            position
                .iter()
                .all(|v| v.is_finite())
                .then_some((position, None))
        }
        6 | 7 => Some((
            position,
            Some(VertexColor {
                rgba: [r, g, b, if count == 6 { 1.0 } else { a }],
                components: (count - 3) as u32,
            }),
        )),
        _ => None,
    }
}

fn smoothing(args: &str, mode: ImportMode) -> Option<u32> {
    if args == "off"
        || (mode == ImportMode::Lenient && (args.is_empty() || args.eq_ignore_ascii_case("off")))
    {
        return Some(0);
    }
    if mode == ImportMode::Lenient && args.eq_ignore_ascii_case("on") {
        return Some(1);
    }
    if args.len() <= MAX_NUMBER_BYTES && args.bytes().all(|byte| byte.is_ascii_digit()) {
        return args.parse().ok();
    }
    None
}

#[derive(Default)]
struct Parser<'a> {
    scene: Scene,
    geometry: Geometry,
    corners: Vec<Corner>,
    batch: Option<Batch>,
    object_name: String,
    object_ordinal: Option<usize>,
    object_has_mesh: bool,
    group: Group,
    smoothing: Option<u32>,
    materials: Materials<'a>,
    output_vertices: usize,
    output_indices: usize,
    group_name_bytes: usize,
}

impl<'a> Parser<'a> {
    fn parse(
        &mut self,
        text: &str,
        at: Location<'a>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let (keyword, args) = statement(text);
        match keyword {
            "" => {}
            "v" => {
                let (position, color) =
                    vertex(args).ok_or_else(|| at.error("invalid OBJ vertex"))?;
                let geometry = &mut self.geometry;
                check_table(
                    "vertices",
                    geometry.vertices.len(),
                    ctx.limits().max_vertices,
                )?;
                let color = if let Some(color) = color {
                    try_reserve(&mut geometry.colors, 1, "OBJ source colors")?;
                    geometry.colors.push(color);
                    NonZeroU32::new(geometry.colors.len() as u32)
                } else {
                    None
                };
                try_reserve(&mut geometry.vertices, 1, "OBJ source vertices")?;
                geometry.vertices.push(SourceVertex { position, color });
            }
            "vt" => {
                let (value, count) = components(args)
                    .filter(|(_, count)| *count > 0)
                    .ok_or_else(|| at.error("invalid OBJ texture coordinate"))?;
                let table = &mut self.geometry.texcoords;
                check_table(
                    "OBJ texture coordinates",
                    table.len(),
                    ctx.limits().max_indices,
                )?;
                try_reserve(table, 1, "OBJ source texture coordinates")?;
                table.push(SourceUv {
                    value,
                    width: count.max(2) as u8,
                });
            }
            "vn" => {
                let (value, _) = components(args)
                    .filter(|(_, count)| *count == 3)
                    .ok_or_else(|| at.error("invalid OBJ normal"))?;
                let table = &mut self.geometry.normals;
                check_table("OBJ normals", table.len(), ctx.limits().max_indices)?;
                try_reserve(table, 1, "OBJ source normals")?;
                table.push(value);
            }
            "o" => {
                self.flush_batch(ctx)?;
                set_name(&mut self.object_name, args)?;
                self.object_ordinal = Some(self.object_ordinal.map_or(0, |index| index + 1));
                self.object_has_mesh = false;
            }
            "g" => {
                if self.group.name != args {
                    set_name(&mut self.group.name, args)?;
                    self.group.revision += 1;
                }
            }
            "s" => {
                self.smoothing = Some(
                    smoothing(args, ctx.mode())
                        .ok_or_else(|| at.error("invalid OBJ smoothing group"))?,
                );
            }
            "mtllib" => self.materials.read_libraries(args, at, ctx)?,
            "usemtl" => self.materials.select(args, at)?,
            _ => {
                if let Some(kind) = ElementKind::from_keyword(keyword) {
                    return self.element(kind, args, at, ctx);
                }
                ImportLimits::check_count("OBJ keyword bytes", keyword.len(), MAX_NUMBER_BYTES)?;
                let message = format!("unsupported OBJ statement '{keyword}'");
                if ctx.mode() == ImportMode::Strict {
                    return Err(at.error(message));
                }
                at.warn(ctx, "obj.unsupported_statement", message);
            }
        }
        Ok(())
    }

    fn element(
        &mut self,
        kind: ElementKind,
        args: &str,
        at: Location<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let sizes = [
            self.geometry.vertices.len(),
            self.geometry.texcoords.len(),
            self.geometry.normals.len(),
        ];
        self.corners.clear();
        let available = ctx.limits().max_indices - self.output_indices;
        let max_corners = if kind == ElementKind::Line {
            available / 2 + 1
        } else {
            available
        };
        let mut uv_width = 0;
        let mut uv_count = 0;
        let mut normal_count = 0;
        for (i, token) in args.split_ascii_whitespace().enumerate() {
            if i != 0 && i.is_multiple_of(GEOMETRY_CHUNK) {
                ctx.check_cancelled()?;
            }
            if i >= max_corners {
                return Err(ImportErrorKind::LimitExceeded {
                    resource: "indices",
                    actual: (self.output_indices as u64)
                        .saturating_add(kind.index_count(i + 1) as u64),
                    maximum: ctx.limits().max_indices as u64,
                }
                .into());
            }
            let corner = parse_corner(token, kind, sizes)
                .ok_or_else(|| at.error("invalid OBJ index reference"))?;
            if let Some(id) = corner.texcoord {
                uv_count += 1;
                uv_width = uv_width.max(self.geometry.texcoords[row(id)].width);
            }
            normal_count += usize::from(corner.normal.is_some());
            try_reserve(&mut self.corners, 1, "OBJ element corners")?;
            self.corners.push(corner);
        }
        let count = self.corners.len();
        if count < kind.minimum() {
            return Err(at.error("OBJ element has too few vertices"));
        }
        for (present, code, label) in [
            (
                uv_count,
                "obj.partial_texcoord_channel",
                "texture coordinate",
            ),
            (normal_count, "obj.partial_normal_channel", "normal"),
        ] {
            if present != 0 && present != count {
                if ctx.mode() == ImportMode::Strict {
                    return Err(at.error(format!("OBJ element has a partial {label} channel")));
                }
                at.warn(
                    ctx,
                    code,
                    format!("filled missing OBJ {label} values with zero"),
                );
            }
        }

        let key = BatchKey {
            topology: kind.topology(count),
            material: self.materials.bind()?,
            uv_width,
            normals: normal_count != 0,
        };
        if self.batch.as_ref().is_some_and(|batch| batch.key != key) {
            self.flush_batch(ctx)?;
        }
        if !self.object_has_mesh {
            self.start_mesh(ctx)?;
        }
        let batch = self.batch.get_or_insert_with(|| Batch::new(key));
        let index_count = kind.index_count(count);
        let element = Element {
            corners: &self.corners,
            index_count,
            group: &self.group,
            smoothing: (kind == ElementKind::Face)
                .then_some(self.smoothing)
                .flatten(),
        };
        batch.add_element(
            element,
            &self.geometry,
            &mut self.output_vertices,
            &mut self.group_name_bytes,
            ctx,
        )?;
        self.output_indices += index_count;
        Ok(())
    }

    fn start_mesh(&mut self, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
        ctx.check_cancelled()?;
        let scene = &mut self.scene;
        check_table("meshes", scene.meshes.len(), ctx.limits().max_meshes)?;
        check_table("nodes", scene.nodes.len(), ctx.limits().max_nodes)?;
        ImportLimits::check_count("node depth", 1, ctx.limits().max_depth)?;
        try_reserve(&mut scene.meshes, 1, "OBJ meshes")?;
        try_reserve(&mut scene.nodes, 1, "OBJ nodes")?;
        try_reserve(&mut scene.mesh_instances, 1, "OBJ mesh instances")?;
        try_reserve(&mut scene.roots, 1, "OBJ roots")?;

        let ordinal = *self.object_ordinal.get_or_insert(0);
        let name = std::mem::take(&mut self.object_name);
        let mut mesh = LogicalMesh::default();
        mesh.metadata
            .insert("obj:ordinal".into(), MetadataValue::Uint(ordinal as u64));
        let mut node = Node::default();
        if !name.is_empty() {
            mesh.metadata.insert(
                "obj:object".into(),
                MetadataValue::String(copy_string(&name)?),
            );
            node.name = Some(copy_string(&name)?);
            mesh.name = Some(name);
        }
        try_reserve(&mut node.mesh_instances, 1, "OBJ node instances")?;
        node.mesh_instances
            .push(MeshInstanceId::new(scene.mesh_instances.len() as u32));
        let node_id = NodeId::new(scene.nodes.len() as u32);
        scene.mesh_instances.push(MeshInstance::new(
            MeshId::new(scene.meshes.len() as u32),
            node_id,
        ));
        scene.meshes.push(mesh);
        scene.nodes.push(node);
        scene.roots.push(node_id);
        self.object_has_mesh = true;
        Ok(())
    }

    fn flush_batch(&mut self, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
        if let Some(batch) = self.batch.take() {
            let primitive = batch.finish(ctx)?;
            let mesh = self
                .scene
                .meshes
                .last_mut()
                .expect("a batch always has a mesh");
            try_reserve(&mut mesh.primitives, 1, "OBJ primitives")?;
            mesh.primitives.push(primitive);
        }
        Ok(())
    }

    fn finish(mut self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        self.flush_batch(ctx)?;
        if self.scene.meshes.is_empty() {
            return Err(ImportError::invalid_data("OBJ contains no geometry"));
        }
        self.materials.finish(&mut self.scene, ctx)?;
        Ok(self.scene)
    }
}

fn check_table(resource: &'static str, len: usize, limit: usize) -> Result<(), ImportError> {
    ImportLimits::check_count(
        resource,
        len.saturating_add(1),
        limit.min(u32::MAX as usize),
    )
}

fn reserve_string(text: &mut String, additional: usize) -> Result<(), ImportError> {
    text.try_reserve(additional).map_err(|_| {
        ImportErrorKind::Allocation {
            resource: "OBJ text",
            additional,
        }
        .into()
    })
}

fn copy_string(text: &str) -> Result<String, ImportError> {
    let mut value = String::new();
    reserve_string(&mut value, text.len())?;
    value.push_str(text);
    Ok(value)
}

fn set_name(value: &mut String, name: &str) -> Result<(), ImportError> {
    ImportLimits::check_count("OBJ name bytes", name.len(), MAX_NAME_BYTES)?;
    value.clear();
    reserve_string(value, name.len())?;
    value.push_str(name);
    Ok(())
}

#[derive(Default)]
struct Group {
    name: String,
    revision: usize,
}

struct GroupRun {
    name: String,
    revision: usize,
    start: usize,
    count: usize,
}

struct Element<'a> {
    corners: &'a [Corner],
    index_count: usize,
    group: &'a Group,
    smoothing: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BatchKey {
    topology: TopologyKind,
    material: Option<MaterialId>,
    uv_width: u8,
    normals: bool,
}

struct Batch {
    key: BatchKey,
    remap: HashMap<u32, u32>,
    positions: Vec<[f32; 3]>,
    colors: Option<(Vec<[f32; 4]>, Vec<u32>)>,
    indices: Vec<u32>,
    texcoords: Option<TexcoordValues>,
    normals: Option<Vec<[f32; 3]>>,
    face_sizes: Vec<u32>,
    smoothing: Option<Vec<u32>>,
    face_count: usize,
    groups: Vec<GroupRun>,
}

impl Batch {
    fn new(key: BatchKey) -> Self {
        Self {
            key,
            remap: HashMap::new(),
            positions: Vec::new(),
            colors: None,
            indices: Vec::new(),
            texcoords: match key.uv_width {
                0 => None,
                3 => Some(TexcoordValues::Vec3(Vec::new())),
                _ => Some(TexcoordValues::Vec2(Vec::new())),
            },
            normals: key.normals.then(Vec::new),
            face_sizes: Vec::new(),
            smoothing: None,
            face_count: 0,
            groups: Vec::new(),
        }
    }

    fn add_element(
        &mut self,
        element: Element<'_>,
        geometry: &Geometry,
        output_vertices: &mut usize,
        group_name_bytes: &mut usize,
        ctx: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let count = element.corners.len();
        let topology = self.key.topology;
        let faces = match topology {
            TopologyKind::Points => count,
            TopologyKind::Lines => count - 1,
            TopologyKind::Triangles | TopologyKind::Polygons => 1,
            _ => {
                return Err(ImportError::invalid_data(
                    "unsupported OBJ element topology",
                ));
            }
        };
        self.record_group(element.group, faces, group_name_bytes, ctx.limits())?;
        if topology == TopologyKind::Polygons {
            try_reserve(&mut self.face_sizes, 1, "OBJ polygon face sizes")?;
            self.face_sizes.push(count as u32);
        }
        if let (None, Some(_)) = (&self.smoothing, element.smoothing) {
            let mut groups = Vec::new();
            extend_defaults(&mut groups, self.face_count, 0, "OBJ smoothing groups", ctx)?;
            self.smoothing = Some(groups);
        }
        if let Some(groups) = &mut self.smoothing {
            try_reserve(groups, 1, "OBJ smoothing groups")?;
            groups.push(element.smoothing.unwrap_or(0));
        }
        self.face_count += faces;

        let additional = element.index_count;
        try_reserve(&mut self.indices, additional, "OBJ indices")?;
        if let Some(normals) = &mut self.normals {
            try_reserve(normals, additional, "OBJ corner normals")?;
        }
        match &mut self.texcoords {
            Some(TexcoordValues::Vec2(values)) => {
                try_reserve(values, additional, "OBJ corner UVs")?
            }
            Some(TexcoordValues::Vec3(values)) => {
                try_reserve(values, additional, "OBJ corner UVs")?
            }
            Some(_) => {
                return Err(ImportError::invalid_data(
                    "unsupported OBJ texture coordinate storage",
                ));
            }
            None => {}
        }
        for (index, &corner) in element.corners.iter().enumerate() {
            if index != 0 && index.is_multiple_of(GEOMETRY_CHUNK) {
                ctx.check_cancelled()?;
            }
            let vertex = self.local_vertex(corner.vertex, geometry, output_vertices, ctx)?;
            self.push_corner(vertex, corner, geometry);
            // In a polyline, each interior corner belongs to both adjacent edges.
            if topology == TopologyKind::Lines && index != 0 && index + 1 != count {
                self.push_corner(vertex, corner, geometry);
            }
        }
        Ok(())
    }

    fn local_vertex(
        &mut self,
        source: u32,
        geometry: &Geometry,
        output_vertices: &mut usize,
        ctx: &ImportContext<'_>,
    ) -> Result<u32, ImportError> {
        if let Some(&local) = self.remap.get(&source) {
            return Ok(local);
        }
        check_table("vertices", *output_vertices, ctx.limits().max_vertices)?;
        self.remap
            .try_reserve(1)
            .map_err(|_| ImportErrorKind::Allocation {
                resource: "OBJ position remap",
                additional: 1,
            })?;
        try_reserve(&mut self.positions, 1, "OBJ positions")?;
        let vertex = geometry.vertices[source as usize];
        let color = vertex.color.map(|id| geometry.colors[row(id)]);
        if self.colors.is_none() && color.is_some() {
            let (mut colors, mut widths) = (Vec::new(), Vec::new());
            let prior = self.positions.len();
            extend_defaults(&mut colors, prior, [1.0; 4], "OBJ vertex colors", ctx)?;
            extend_defaults(&mut widths, prior, 0, "OBJ color component counts", ctx)?;
            self.colors = Some((colors, widths));
        }
        if let Some((colors, widths)) = &mut self.colors {
            try_reserve(colors, 1, "OBJ vertex colors")?;
            try_reserve(widths, 1, "OBJ color component counts")?;
            let color = color.unwrap_or(VertexColor {
                rgba: [1.0; 4],
                components: 0,
            });
            colors.push(color.rgba);
            widths.push(color.components);
        }
        let local = self.positions.len() as u32;
        self.positions.push(vertex.position);
        self.remap.insert(source, local);
        *output_vertices += 1;
        Ok(local)
    }

    fn push_corner(&mut self, vertex: u32, corner: Corner, geometry: &Geometry) {
        self.indices.push(vertex);
        if let Some(normals) = &mut self.normals {
            normals.push(
                corner
                    .normal
                    .map_or([0.0; 3], |id| geometry.normals[row(id)]),
            );
        }
        if let Some(texcoords) = &mut self.texcoords {
            let [u, v, w] = corner
                .texcoord
                .map_or([0.0; 3], |id| geometry.texcoords[row(id)].value);
            match texcoords {
                TexcoordValues::Vec2(values) => values.push([u, v]),
                TexcoordValues::Vec3(values) => values.push([u, v, w]),
                _ => unreachable!("OBJ corner UV storage was checked before appending"),
            }
        }
    }

    fn record_group(
        &mut self,
        group: &Group,
        faces: usize,
        group_name_bytes: &mut usize,
        limits: &ImportLimits,
    ) -> Result<(), ImportError> {
        if let Some(run) = self.groups.last_mut() {
            if run.revision == group.revision || run.name == group.name {
                run.revision = group.revision;
                run.count += faces;
                return Ok(());
            }
        } else if group.name.is_empty() {
            return Ok(());
        }
        let total = group_name_bytes
            .checked_add(group.name.len())
            .ok_or_else(|| ImportError::invalid_data("OBJ group name bytes overflow"))?;
        ImportLimits::check_count(
            "OBJ group name bytes",
            total,
            usize::try_from(limits.max_total_bytes).unwrap_or(usize::MAX),
        )?;
        try_reserve(&mut self.groups, 1, "OBJ group memberships")?;
        self.groups.push(GroupRun {
            name: copy_string(&group.name)?,
            revision: group.revision,
            start: self.face_count,
            count: faces,
        });
        *group_name_bytes = total;
        Ok(())
    }

    fn finish(self, ctx: &ImportContext<'_>) -> Result<Primitive, ImportError> {
        let mut primitive = Primitive::new(self.key.topology, Positions::F32(self.positions));
        primitive.material = self.key.material;
        primitive.indices = Some(self.indices);
        primitive.polygon_face_sizes =
            (self.key.topology == TopologyKind::Polygons).then_some(self.face_sizes);
        primitive.smoothing_groups = self.smoothing;
        primitive.normals = self.normals.map(|values| TypedAttribute {
            domain: AttributeDomain::Corner,
            values,
        });
        if let Some(values) = self.texcoords {
            primitive.texcoords.push(TexcoordChannel {
                name: None,
                domain: AttributeDomain::Corner,
                values,
            });
        }
        if let Some((values, widths)) = self.colors {
            primitive.colors.push(ColorChannel {
                name: None,
                domain: AttributeDomain::Vertex,
                color_space: ColorInterpretation::LinearColor,
                values,
            });
            primitive.custom_attributes.push(CustomAttribute {
                name: "obj:color_components".into(),
                domain: AttributeDomain::Vertex,
                data: CustomAttributeData::U32(widths),
                lanes: 1,
            });
        }
        for (index, group) in self.groups.into_iter().enumerate() {
            if index.is_multiple_of(GEOMETRY_CHUNK) {
                ctx.check_cancelled()?;
            }
            for (field, value) in [
                ("names", MetadataValue::String(group.name)),
                ("start", MetadataValue::Uint(group.start as u64)),
                ("count", MetadataValue::Uint(group.count as u64)),
            ] {
                primitive
                    .metadata
                    .insert(format!("obj:group{index}_{field}"), value);
            }
        }
        Ok(primitive)
    }
}

fn extend_defaults<T: Copy>(
    values: &mut Vec<T>,
    count: usize,
    default: T,
    resource: &'static str,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    try_reserve(values, count, resource)?;
    let end = values.len() + count;
    while values.len() < end {
        ctx.check_cancelled()?;
        values.resize((values.len() + GEOMETRY_CHUNK).min(end), default);
    }
    Ok(())
}

#[derive(Default)]
struct Materials<'a> {
    libraries: HashSet<AssetPath>,
    definitions: mtl::Definitions,
    used: HashMap<String, MaterialId>,
    order: Vec<(String, Location<'a>)>,
    pending: Option<Location<'a>>,
    name: String,
    active: Option<MaterialId>,
}

impl<'a> Materials<'a> {
    fn read_libraries(
        &mut self,
        args: &str,
        at: Location<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        visit_libraries(args, at, ctx, false, |reference, acquired, ctx| {
            self.accept_library(reference, acquired, at, ctx)
        })
    }

    fn accept_library(
        &mut self,
        reference: &str,
        acquired: Result<(AssetPath, Arc<[u8]>), ImportError>,
        at: Location<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        ctx.check_cancelled()?;
        match acquired {
            Ok((origin, bytes)) => {
                if !self.libraries.contains(&origin) {
                    self.libraries
                        .try_reserve(1)
                        .map_err(|_| ImportErrorKind::Allocation {
                            resource: "OBJ material libraries",
                            additional: 1,
                        })?;
                    mtl::read_mtl(&bytes, &origin, ctx, &mut self.definitions)?;
                    self.libraries.insert(origin);
                }
            }
            Err(error) if ctx.mode() == ImportMode::Lenient && library_unavailable(&error) => {
                at.warn(
                    ctx,
                    "obj.mtl_unavailable",
                    format!("could not read OBJ material library '{reference}': {error}"),
                );
            }
            Err(error) => return Err(error.with_location(at.source())),
        }
        Ok(())
    }

    fn select(&mut self, name: &str, at: Location<'a>) -> Result<(), ImportError> {
        if self.name != name {
            set_name(&mut self.name, name)?;
            self.active = None;
            self.pending = (!name.is_empty()).then_some(at);
        }
        Ok(())
    }

    fn bind(&mut self) -> Result<Option<MaterialId>, ImportError> {
        let Some(location) = self.pending.take() else {
            return Ok(self.active);
        };
        let id = if let Some(&id) = self.used.get(&self.name) {
            id
        } else {
            check_table("OBJ materials", self.order.len(), u32::MAX as usize)?;
            self.used
                .try_reserve(1)
                .map_err(|_| ImportErrorKind::Allocation {
                    resource: "OBJ material bindings",
                    additional: 1,
                })?;
            try_reserve(&mut self.order, 1, "OBJ referenced materials")?;
            let id = MaterialId::new(self.order.len() as u32);
            self.used.insert(copy_string(&self.name)?, id);
            self.order.push((copy_string(&self.name)?, location));
            id
        };
        self.active = Some(id);
        Ok(self.active)
    }

    fn finish(mut self, scene: &mut Scene, ctx: &mut ImportContext<'_>) -> Result<(), ImportError> {
        let mut textures = mtl::TextureCache::default();
        try_reserve(&mut scene.materials, self.order.len(), "OBJ materials")?;
        for (index, (name, location)) in self.order.into_iter().enumerate() {
            if index.is_multiple_of(GEOMETRY_CHUNK) {
                ctx.check_cancelled()?;
            }
            let material = if let Some((origin, definition)) = self.definitions.remove(&name) {
                definition.finish(name, &origin, ctx, scene, &mut textures)?
            } else {
                let message = format!("undefined OBJ material '{name}'");
                if ctx.mode() == ImportMode::Strict {
                    return Err(location.error(message));
                }
                location.warn(ctx, "obj.material_missing", message);
                Material {
                    name: Some(name),
                    shading_model: ShadingModel::LegacyPhong,
                    legacy: Some(LegacyMaterial::default()),
                    ..Material::default()
                }
            };
            scene.materials.push(material);
        }
        Ok(())
    }
}

type Library = Result<(AssetPath, Arc<[u8]>), ImportError>;

pub(super) fn visit_libraries(
    args: &str,
    at: Location<'_>,
    ctx: &mut ImportContext<'_>,
    discovery: bool,
    mut visit: impl FnMut(&str, Library, &mut ImportContext<'_>) -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    if args.is_empty() {
        return Ok(());
    }
    let reference =
        path_operand(args).ok_or_else(|| at.error("invalid quoted OBJ material library path"))?;
    let read = |reference: &str, ctx: &mut ImportContext<'_>| {
        ImportLimits::check_count("OBJ library path bytes", reference.len(), MAX_NAME_BYTES)?;
        ctx.read_relative(at.origin, reference)
    };
    let acquired = read(reference, ctx);
    if !args.starts_with('"')
        && acquired.as_ref().is_err_and(|error| match error.kind() {
            ImportErrorKind::Reference {
                source: IoError::Path(PathError::InvalidUri),
                ..
            } => at.origin.is_uri(),
            _ if discovery => library_unavailable(error),
            _ => not_found(error),
        })
        && reference.split_ascii_whitespace().nth(1).is_some()
    {
        for reference in reference.split_ascii_whitespace() {
            let acquired = read(reference, ctx);
            visit(reference, acquired, ctx)?;
        }
        Ok(())
    } else {
        visit(reference, acquired, ctx)
    }
}

pub(super) fn library_unavailable(error: &ImportError) -> bool {
    matches!(error.io_error(), Some(IoError::NoBackend)) || not_found(error)
}
