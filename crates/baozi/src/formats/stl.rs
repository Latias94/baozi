use std::ops::Range;
use std::str::SplitAsciiWhitespace;

use baozi_core::{
    AttributeDomain, LogicalMesh, MeshId, MeshInstance, MeshInstanceId, Node, NodeId, Positions,
    Primitive, Scene, TopologyKind, TypedAttribute,
};
use baozi_import::util::binary::BinaryReader;
use baozi_import::util::text::{TextLine, TextScanner, UTF8_BOM};
use baozi_import::{
    Diagnostic, FormatImporter, FormatInfo, ImportContext, ImportError, ImportErrorKind,
    ImportLimits, ImportMode, MatchConfidence, SourceLocation, try_reserve,
};

const HEADER_BYTES: usize = 80;
const PREAMBLE_BYTES: usize = HEADER_BYTES + 4;
const FACET_BYTES: usize = 50;
const CHECKPOINT_BYTES: usize = 64 * 1024;

#[derive(Default, Debug, Clone, Copy)]
pub struct StlImporter;

impl FormatImporter for StlImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: "stl",
            name: "STL",
            extensions: &["stl"],
        }
    }

    fn can_read(&self, header: &[u8], extension_hint: Option<&str>) -> MatchConfidence {
        let hinted = extension_hint.is_some_and(|ext| ext.eq_ignore_ascii_case("stl"));
        let text = header
            .strip_prefix(UTF8_BOM)
            .unwrap_or(header)
            .trim_ascii_start();
        let solid = text
            .get(..5)
            .is_some_and(|word| word.eq_ignore_ascii_case(b"solid"))
            && text.get(5).is_none_or(u8::is_ascii_whitespace);

        if let Some((count, end)) = binary_layout(header) {
            let length = header.len() as u64;
            if end == length {
                return if hinted || solid {
                    MatchConfidence::High
                } else {
                    MatchConfidence::Medium
                };
            }
            if count > 0 && has_binary_bytes(header) {
                if end < length {
                    return MatchConfidence::Medium;
                }
                // In a short probe, consecutive empty attribute fields are weak binary evidence.
                let (records, _) = header[PREAMBLE_BYTES..].as_chunks::<FACET_BYTES>();
                if !solid
                    && records.len() >= 2
                    && records[..2].iter().all(|record| record.ends_with(&[0, 0]))
                {
                    return MatchConfidence::Low;
                }
            }
        }
        if solid {
            MatchConfidence::Medium
        } else if hinted {
            MatchConfidence::ExtensionOnly
        } else {
            MatchConfidence::None
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        if let Some((count, end)) = binary_layout(&bytes)
            && (end <= bytes.len() as u64 || has_binary_bytes(&bytes))
        {
            read_binary(ctx, &bytes, count, end)
        } else {
            read_ascii(ctx, &bytes)
        }
    }
}

fn binary_layout(bytes: &[u8]) -> Option<(u32, u64)> {
    let mut reader = BinaryReader::new(bytes.get(HEADER_BYTES..PREAMBLE_BYTES)?);
    let count = reader.read_u32_le().ok()?;
    let end = u64::from(count)
        .checked_mul(FACET_BYTES as u64)?
        .checked_add(PREAMBLE_BYTES as u64)?;
    Some((count, end))
}

fn has_binary_bytes(bytes: &[u8]) -> bool {
    let prefix = &bytes[..bytes.len().min(PREAMBLE_BYTES + FACET_BYTES)];
    prefix.iter().copied().any(invalid_text_byte)
        || std::str::from_utf8(prefix)
            .err()
            .is_some_and(|error| error.error_len().is_some())
}

fn invalid_text_byte(byte: u8) -> bool {
    matches!(byte, 0..=8 | 11..=12 | 14..=31 | 127)
}

fn read_binary(
    ctx: &mut ImportContext<'_>,
    bytes: &[u8],
    count: u32,
    end: u64,
) -> Result<Scene, ImportError> {
    if end > bytes.len() as u64 {
        return Err(ImportError::invalid_at(
            format!("binary STL declares {count} facets but its payload is truncated"),
            byte_location(ctx, HEADER_BYTES..PREAMBLE_BYTES),
        ));
    }
    let end = end as usize;
    if end < bytes.len() {
        recover(
            ctx,
            "stl-padding",
            "trailing bytes after the declared binary STL facets",
            byte_location(ctx, end..bytes.len()),
        )?;
    }
    if count == 0 {
        return Err(ImportError::invalid_data("STL contains no facets"));
    }
    let count = usize::try_from(count)
        .map_err(|_| ImportError::invalid_data("STL facet count exceeds the platform range"))?;
    let vertices = count
        .checked_mul(3)
        .ok_or_else(|| ImportError::invalid_data("STL vertex count overflow"))?;
    check_geometry(ctx, vertices)?;
    check_placement(ctx, 1)?;
    ctx.check_cancelled()?;

    let mut facets = Facets::default();
    facets.reserve(vertices, count)?;
    let mut reader = BinaryReader::new(&bytes[..end]);
    reader.skip(PREAMBLE_BYTES)?;
    for face in 0..count {
        if face.is_multiple_of(CHECKPOINT_BYTES / FACET_BYTES) {
            ctx.report_progress(Some(reader.position() as f32 / end as f32), "stl-binary")?;
        }
        let mut vectors = [[0.0; 3]; 4];
        for component in vectors.iter_mut().flatten() {
            *component = reader.read_f32_le()?;
            if !component.is_finite() {
                let offset = reader.position();
                return Err(ImportError::invalid_at(
                    "binary STL contains a non-finite component",
                    byte_location(ctx, offset - 4..offset),
                ));
            }
        }
        let [normal, vertices @ ..] = vectors;
        reader.skip(2)?;
        facets.push(normal, vertices);
    }
    ctx.check_cancelled()?;
    let mut scene = Scene::default();
    append_mesh(&mut scene, "<STL_BINARY>", facets)?;
    Ok(scene)
}

fn read_ascii(ctx: &mut ImportContext<'_>, bytes: &[u8]) -> Result<Scene, ImportError> {
    let mut lines = AsciiLines::new(ctx, bytes)?;
    let mut scene = Scene::default();
    let mut total_vertices = 0usize;
    while let Some(opening) = lines.next(ctx)? {
        let (keyword, name) = statement(opening);
        if !keyword.eq_ignore_ascii_case("solid") {
            return Err(line_error(ctx, opening, "expected solid"));
        }
        if !name.is_ascii() {
            recover(
                ctx,
                "stl-utf8-name",
                "non-ASCII solid name in STL",
                line_location(ctx, opening),
            )?;
        }
        let mut facets = Facets::default();
        loop {
            let Some(line) = lines.next(ctx)? else {
                recover(
                    ctx,
                    "stl-missing-endsolid",
                    "missing endsolid at the end of ASCII STL",
                    byte_location(ctx, bytes.len()..bytes.len()),
                )?;
                break;
            };
            let (keyword, rest) = statement(line);
            if keyword.eq_ignore_ascii_case("endsolid") {
                if name != rest {
                    recover(
                        ctx,
                        "stl-endsolid-name",
                        "endsolid name does not match the opening solid name",
                        line_location(ctx, line),
                    )?;
                }
                break;
            }
            if !keyword.eq_ignore_ascii_case("facet") {
                return Err(line_error(ctx, line, "expected facet or endsolid"));
            }
            if facets.normals.is_empty() {
                check_placement(ctx, scene.meshes.len() + 1)?;
            }
            total_vertices = total_vertices
                .checked_add(3)
                .ok_or_else(|| ImportError::invalid_data("STL vertex count overflow"))?;
            check_geometry(ctx, total_vertices)?;
            read_ascii_facet(ctx, &mut lines, line, &mut facets)?;
        }
        if facets.normals.is_empty() {
            ctx.warn(
                Diagnostic::warning("stl-empty-solid", "ignored a solid without facets")
                    .at(line_location(ctx, opening)),
            );
        } else {
            append_mesh(&mut scene, name, facets)?;
        }
    }
    if scene.meshes.is_empty() {
        return Err(ImportError::invalid_data("STL contains no facets"));
    }
    ctx.check_cancelled()?;
    Ok(scene)
}

struct AsciiLines<'a> {
    scanner: TextScanner<'a>,
    bytes: &'a [u8],
    next_checkpoint: usize,
    warned_bare_cr: bool,
}

impl<'a> AsciiLines<'a> {
    fn new(ctx: &mut ImportContext<'_>, bytes: &'a [u8]) -> Result<Self, ImportError> {
        if bytes.starts_with(UTF8_BOM) {
            recover(
                ctx,
                "stl-bom",
                "UTF-8 BOM in ASCII STL",
                byte_location(ctx, 0..UTF8_BOM.len()),
            )?;
        }
        let text = std::str::from_utf8(bytes).map_err(|error| {
            let offset = error.valid_up_to();
            ImportError::invalid_at(
                "invalid UTF-8 in ASCII STL",
                byte_location(ctx, offset..offset + 1),
            )
        })?;
        ctx.check_cancelled()?;
        Ok(Self {
            scanner: TextScanner::new(text),
            bytes,
            next_checkpoint: 0,
            warned_bare_cr: false,
        })
    }

    fn next(&mut self, ctx: &mut ImportContext<'_>) -> Result<Option<TextLine<'a>>, ImportError> {
        for line in self.scanner.by_ref() {
            let end = line.byte_offset + line.text.len();
            if end >= self.next_checkpoint {
                ctx.check_cancelled()?;
                self.next_checkpoint = end.saturating_add(CHECKPOINT_BYTES);
            }
            if let Some(index) = line.text.bytes().position(invalid_text_byte) {
                let offset = line.byte_offset + index;
                return Err(ImportError::invalid_at(
                    "invalid control byte in ASCII STL",
                    byte_location(ctx, offset..offset + 1),
                ));
            }
            if let [b'\r', tail @ ..] = &self.bytes[end..]
                && !self.warned_bare_cr
                && !tail.starts_with(b"\n")
            {
                let mut location = byte_location(ctx, end..end + 1);
                location.line = Some(line.number);
                recover(
                    ctx,
                    "stl-bare-cr",
                    "bare CR line ending in ASCII STL",
                    location,
                )?;
                self.warned_bare_cr = true;
            }
            if !line.text.trim_ascii().is_empty() {
                return Ok(Some(line));
            }
        }
        Ok(None)
    }

    fn expect(&mut self, ctx: &mut ImportContext<'_>) -> Result<TextLine<'a>, ImportError> {
        self.next(ctx)?
            .ok_or_else(|| ImportError::invalid_data("unexpected end of ASCII STL facet"))
    }

    fn expect_words(
        &mut self,
        ctx: &mut ImportContext<'_>,
        expected: &str,
    ) -> Result<(), ImportError> {
        let line = self.expect(ctx)?;
        let mut words = line.text.split_ascii_whitespace();
        if take_words(&mut words, expected) && words.next().is_none() {
            Ok(())
        } else {
            Err(line_error(ctx, line, format!("expected {expected}")))
        }
    }
}

fn statement(line: TextLine<'_>) -> (&str, &str) {
    let text = line.text.trim_ascii();
    text.split_once(|ch: char| ch.is_ascii_whitespace())
        .map_or((text, ""), |(keyword, rest)| {
            (keyword, rest.trim_ascii_start())
        })
}

fn take_words(words: &mut SplitAsciiWhitespace<'_>, expected: &str) -> bool {
    expected.split_ascii_whitespace().all(|word| {
        words
            .next()
            .is_some_and(|token| token.eq_ignore_ascii_case(word))
    })
}

fn read_ascii_facet(
    ctx: &mut ImportContext<'_>,
    lines: &mut AsciiLines<'_>,
    line: TextLine<'_>,
    facets: &mut Facets,
) -> Result<(), ImportError> {
    let normal = read_ascii_vector(ctx, line, "facet normal")?;
    lines.expect_words(ctx, "outer loop")?;
    let mut vertices = [[0.0; 3]; 3];
    for vertex in &mut vertices {
        let line = lines.expect(ctx)?;
        *vertex = read_ascii_vector(ctx, line, "vertex")?;
    }
    lines.expect_words(ctx, "endloop")?;
    lines.expect_words(ctx, "endfacet")?;
    facets.reserve(3, 1)?;
    facets.push(normal, vertices);
    Ok(())
}

fn read_ascii_vector(
    ctx: &ImportContext<'_>,
    line: TextLine<'_>,
    expected: &str,
) -> Result<[f32; 3], ImportError> {
    let mut words = line.text.split_ascii_whitespace();
    let invalid = || {
        line_error(
            ctx,
            line,
            format!("expected {expected} with three finite components"),
        )
    };
    if !take_words(&mut words, expected) {
        return Err(invalid());
    }
    let mut value = [0.0; 3];
    for component in &mut value {
        *component = words
            .next()
            .and_then(|text| text.parse::<f32>().ok())
            .filter(|value| value.is_finite())
            .ok_or_else(invalid)?;
    }
    if words.next().is_some() {
        return Err(invalid());
    }
    Ok(value)
}

fn check_geometry(ctx: &ImportContext<'_>, vertices: usize) -> Result<(), ImportError> {
    ImportLimits::check_count("vertices", vertices, ctx.limits().max_vertices)?;
    ImportLimits::check_count("indices", vertices, ctx.limits().max_indices)
}

fn check_placement(ctx: &ImportContext<'_>, count: usize) -> Result<(), ImportError> {
    ImportLimits::check_count("meshes", count, ctx.limits().max_meshes)?;
    ImportLimits::check_count("nodes", count, ctx.limits().max_nodes)?;
    ImportLimits::check_count("node depth", 1, ctx.limits().max_depth)
}

#[derive(Default)]
struct Facets {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
}

impl Facets {
    fn reserve(&mut self, vertices: usize, faces: usize) -> Result<(), ImportError> {
        try_reserve(&mut self.positions, vertices, "STL positions")?;
        try_reserve(&mut self.normals, faces, "STL normals")
    }

    fn push(&mut self, normal: [f32; 3], vertices: [[f32; 3]; 3]) {
        self.positions.extend_from_slice(&vertices);
        self.normals.push(normal);
    }
}

fn append_mesh(scene: &mut Scene, name: &str, facets: Facets) -> Result<(), ImportError> {
    let index = u32::try_from(scene.meshes.len())
        .map_err(|_| ImportError::invalid_data("STL mesh index overflow"))?;
    let node = NodeId(index);
    let instance = MeshInstanceId(index);
    try_reserve(&mut scene.roots, 1, "STL roots")?;
    try_reserve(&mut scene.nodes, 1, "STL nodes")?;
    try_reserve(&mut scene.meshes, 1, "STL meshes")?;
    try_reserve(&mut scene.mesh_instances, 1, "STL instances")?;

    let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F32(facets.positions));
    primitive.normals = Some(TypedAttribute {
        domain: AttributeDomain::Face,
        values: facets.normals,
    });
    let mesh = LogicalMesh {
        name: owned_name(name)?,
        primitives: vec![primitive],
        ..Default::default()
    };
    let root = Node {
        name: owned_name(name)?,
        mesh_instances: vec![instance],
        ..Default::default()
    };
    scene.roots.push(node);
    scene.nodes.push(root);
    scene.meshes.push(mesh);
    scene.mesh_instances.push(MeshInstance {
        node,
        mesh: MeshId(index),
        skin: None,
        morph_weights: None,
        metadata: Default::default(),
    });
    Ok(())
}

fn owned_name(name: &str) -> Result<Option<String>, ImportError> {
    if name.is_empty() {
        return Ok(None);
    }
    let mut value = String::new();
    value
        .try_reserve_exact(name.len())
        .map_err(|_| ImportErrorKind::Allocation {
            resource: "STL solid name",
            additional: name.len(),
        })?;
    value.push_str(name);
    Ok(Some(value))
}

fn byte_location(ctx: &ImportContext<'_>, byte_span: Range<usize>) -> SourceLocation {
    SourceLocation {
        path: Some(ctx.source_path().clone()),
        byte_span: Some(byte_span),
        ..Default::default()
    }
}

fn line_location(ctx: &ImportContext<'_>, line: TextLine<'_>) -> SourceLocation {
    SourceLocation {
        line: Some(line.number),
        ..byte_location(ctx, line.byte_offset..line.byte_offset + line.text.len())
    }
}

fn line_error(
    ctx: &ImportContext<'_>,
    line: TextLine<'_>,
    message: impl Into<String>,
) -> ImportError {
    ImportError::invalid_at(message, line_location(ctx, line))
}

fn recover(
    ctx: &mut ImportContext<'_>,
    code: &'static str,
    message: &'static str,
    location: SourceLocation,
) -> Result<(), ImportError> {
    if ctx.mode() == ImportMode::Strict {
        return Err(ImportError::invalid_at(message, location));
    }
    ctx.warn(Diagnostic::warning(code, message).at(location));
    Ok(())
}
