//! Stream Wavefront OBJ statements into object meshes and compatible primitive runs.
//! Resolve indices against the source tables at each statement, while carrying
//! source locations and stateful group, material and smoothing assignments.

use std::num::NonZeroU32;

use baozi_core::{
    LogicalMesh, MeshId, MeshInstance, MeshInstanceId, MetadataValue, Node, NodeId, Scene,
    SceneSpace, TopologyKind,
};
use baozi_import::util::alloc::try_reserve;
use baozi_import::util::number::{parse_f32, parse_i64};
use baozi_import::{
    AssetPath, ByteReservation, DecodeBudget, ImportContext, ImportError, ImportErrorKind,
    ImportLimits, ImportMode, MatchConfidence, util::text::TextScanner,
};

use super::{
    DECODED_BYTES, GEOMETRY_CHUNK, STAGING_BYTES,
    batch::{
        Batch, BatchKey, Corner, Element, Geometry, Group, SourceUv, SourceVertex, VertexColor, row,
    },
    check_table, copy_string,
    mtl::Materials,
    scan::{Location, scan_statements, statement, uncomment},
    set_name,
};

const MAX_NUMBER_BYTES: usize = 128;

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
    let mut staging = ctx.budget().reserve(STAGING_BYTES, 0)?;
    let decoded = DecodeBudget::new(*ctx.limits(), ctx.budget()).with_resource(DECODED_BYTES);
    // Joined records keep their first physical location. Report a byte span
    // only when the decoded text still has the original byte offsets.
    scan_statements(
        text,
        has_original_offsets,
        origin,
        ctx,
        |record, location, ctx| parser.parse(record, location, ctx, &mut staging, &decoded),
    )?;
    parser.finish(ctx, staging)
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
    let raw = parse_i64(token).ok()?;
    // OBJ indices are one-based. A negative index counts back from the most
    // recent entry in its own v, vt or vn table at this statement.
    let resolved = if raw < 0 { len as i64 + raw + 1 } else { raw };
    let resolved = NonZeroU32::new(u32::try_from(resolved).ok()?)?;
    (resolved.get() as usize <= len).then_some(resolved)
}

fn components<const N: usize>(args: &str) -> Option<([f32; N], usize)> {
    let mut values = [0.0; N];
    let mut count = 0;
    for arg in args.split_ascii_whitespace() {
        if arg.len() > MAX_NUMBER_BYTES {
            return None;
        }
        let value = parse_f32(arg).ok()?;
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
    corner_high_water: usize,
    batch: Option<Batch>,
    object_name: String,
    object_ordinal: Option<usize>,
    object_has_mesh: bool,
    group: Group,
    smoothing: Option<u32>,
    materials: Materials<'a>,
    output_vertices: usize,
    output_indices: usize,
}

impl<'a> Parser<'a> {
    fn parse(
        &mut self,
        text: &str,
        at: Location<'a>,
        ctx: &mut ImportContext<'_>,
        staging: &mut ByteReservation,
        decoded: &DecodeBudget,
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
                let bytes = size_of::<SourceVertex>()
                    + usize::from(color.is_some()) * size_of::<VertexColor>();
                staging.reserve_more(STAGING_BYTES, bytes as u64)?;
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
                staging.reserve_more(STAGING_BYTES, size_of::<SourceUv>() as u64)?;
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
                staging.reserve_more(STAGING_BYTES, size_of::<[f32; 3]>() as u64)?;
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
                    return self.element(kind, args, at, ctx, staging, decoded);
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
        staging: &mut ByteReservation,
        decoded: &DecodeBudget,
    ) -> Result<(), ImportError> {
        let sizes = [
            self.geometry.vertices.len(),
            self.geometry.texcoords.len(),
            self.geometry.normals.len(),
        ];
        self.corners.clear();
        let available = ctx.limits().max_indices - self.output_indices;
        // A polyline emits two indices per segment, so its source corner
        // count alone would understate the output budget.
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
            if self.corners.len() == self.corner_high_water {
                staging.reserve_more(STAGING_BYTES, size_of::<Corner>() as u64)?;
                self.corner_high_water += 1;
            }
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
        if self.batch.is_none() {
            self.batch = Some(Batch::new(key, ctx)?);
        }
        let batch = self
            .batch
            .as_mut()
            .expect("OBJ has an active geometry batch");
        let index_count = kind.index_count(count);
        let element = Element {
            corners: &self.corners,
            index_count,
            group: &self.group,
            // Only faces carry smoothing. None keeps an unauthored state
            // distinct from an explicit hard edge group (0).
            smoothing: (kind == ElementKind::Face)
                .then_some(self.smoothing)
                .flatten(),
        };
        batch.add_element(
            element,
            &self.geometry,
            &mut self.output_vertices,
            ctx,
            decoded,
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

    fn finish(
        mut self,
        ctx: &mut ImportContext<'_>,
        staging: ByteReservation,
    ) -> Result<Scene, ImportError> {
        self.flush_batch(ctx)?;
        if self.scene.meshes.is_empty() {
            return Err(ImportError::invalid_data("OBJ contains no geometry"));
        }
        // Meshes own their projected data, so source geometry can release
        // its staging budget before materials and images are finalized.
        drop(self.geometry);
        drop(self.corners);
        drop(staging);
        self.materials.finish(&mut self.scene, ctx)?;
        Ok(self.scene)
    }
}
