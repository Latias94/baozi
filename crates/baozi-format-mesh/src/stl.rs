//! Stereolithography triangle geometry.

use std::borrow::Cow;
use std::ops::Range;
use std::str::SplitAsciiWhitespace;

use baozi_core::{
    AlphaMode, AttributeDomain, BlendMode, ColorChannel, ColorInterpretation, LogicalMesh,
    Material, MeshId, MeshInstance, MeshInstanceId, Node, NodeId, PbrMetallicRoughness, Positions,
    Primitive, Scene, TopologyKind, TypedAttribute,
};
use baozi_import::util::alloc::try_reserve;
use baozi_import::util::binary::BinaryReader;
use baozi_import::util::number::parse_f32;
use baozi_import::util::text::{TextLine, TextScanner, UTF8_BOM, decode_text};
use baozi_import::{
    Diagnostic, FormatImporter, FormatInfo, ImportContext, ImportError, ImportErrorKind,
    ImportLimits, ImportMode, MatchConfidence, ProbeInput, SourceLocation,
};

use crate::geometry_budget::array_bytes;

const HEADER_BYTES: usize = 80;
const PREAMBLE_BYTES: usize = HEADER_BYTES + 4;
const FACET_BYTES: usize = 50;
const CHECKPOINT_BYTES: usize = 64 * 1024;
const FACET_COLOR_FLAG: u16 = 0x8000;
const WHITE: [f32; 4] = [1.0; 4];
const DECODED_BYTES: &str = "STL decoded geometry bytes";

/// Reads binary and ASCII STL geometry.
#[derive(Default, Debug, Clone, Copy)]
pub struct StlImporter;

impl FormatImporter for StlImporter {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("stl", "STL", &["stl"])
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        let header = probe.header;
        let extension_hint = probe.extension_hint;
        let hinted = extension_hint.is_some_and(|ext| ext.eq_ignore_ascii_case("stl"));
        let text = header.strip_prefix(UTF8_BOM).unwrap_or(header);
        let solid = starts_with_solid(text.iter().copied()) || has_utf16_solid_prefix(header);

        if let Some((count, end)) = binary_layout(header) {
            let length = header.len() as u64;
            if end == probe.total_len.unwrap_or(length) {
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
            && (end <= bytes.len() as u64
                || (has_binary_bytes(&bytes)
                    && (ctx.mode() != ImportMode::Lenient || !has_utf16_solid_prefix(&bytes))))
        {
            read_binary(ctx, &bytes, count, end)
        } else {
            read_ascii(ctx, &bytes)
        }
    }
}

fn starts_with_solid(bytes: impl Iterator<Item = u8>) -> bool {
    let mut text = bytes.skip_while(u8::is_ascii_whitespace);
    b"solid".iter().all(|letter| {
        text.next()
            .is_some_and(|byte| byte.eq_ignore_ascii_case(letter))
    }) && text.next().is_none_or(|byte| byte.is_ascii_whitespace())
}

fn has_utf16_solid_prefix(bytes: &[u8]) -> bool {
    let (text, low_byte) = match bytes {
        [0xff, 0xfe, text @ ..] => (text, 0),
        [0xfe, 0xff, text @ ..] => (text, 1),
        _ => return false,
    };
    let code_units = text.as_chunks::<2>().0.iter().map(|unit| {
        if unit[1 - low_byte] == 0 {
            unit[low_byte]
        } else {
            0
        }
    });
    starts_with_solid(code_units)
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
        recover(
            ctx,
            "stl-empty-solid",
            "STL contains no facets",
            byte_location(ctx, HEADER_BYTES..PREAMBLE_BYTES),
        )?;
        ctx.check_cancelled()?;
        return Ok(Scene::default());
    }
    let count = usize::try_from(count)
        .map_err(|_| ImportError::invalid_data("STL facet count exceeds the platform range"))?;
    let vertices = count
        .checked_mul(3)
        .ok_or_else(|| ImportError::invalid_data("STL vertex count overflow"))?;
    ImportLimits::check_count("vertices", vertices, ctx.limits().max_vertices)?;
    check_placement(ctx, 1)?;
    ctx.check_cancelled()?;

    let mut facets = Facets::default();
    facets.reserve(ctx, vertices, count)?;
    let mut reader = BinaryReader::new(&bytes[..end]);
    reader.skip(PREAMBLE_BYTES)?;
    let mut has_facet_colors = false;
    let mut has_fallback_facets = false;
    for face in 0..count {
        if face.is_multiple_of(CHECKPOINT_BYTES / FACET_BYTES) {
            ctx.report_progress("stl-binary", Some(reader.position() as f32 / end as f32))?;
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
        let has_color = reader.read_u16_le()? & FACET_COLOR_FLAG != 0;
        has_facet_colors |= has_color;
        has_fallback_facets |= !has_color;
        facets.push(normal, vertices);
    }
    ctx.check_cancelled()?;

    let object_color = binary_object_color(&bytes[..HEADER_BYTES]);
    let fallback = object_color.unwrap_or(WHITE);
    let mut scene = Scene::default();
    let mut primitive = facets.into_primitive();
    if has_facet_colors {
        let (records, _) = bytes[PREAMBLE_BYTES..end].as_chunks::<FACET_BYTES>();
        let colors = read_facet_colors(ctx, records, object_color)?;
        try_reserve(&mut primitive.colors, 1, "STL color channels")?;
        primitive.colors.push(colors);
    }
    if has_facet_colors || object_color.is_some() {
        // The face stream already contains the fallback when explicit colors are present.
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
            base_color: if has_facet_colors { WHITE } else { fallback },
            metallic: 0.0,
            roughness: 1.0,
        });
        material.name = Some("STL Default Material".into());
        if has_fallback_facets && fallback[3] < 1.0 {
            material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
        }
        try_reserve(&mut scene.materials, 1, "STL materials")?;
        primitive.material = Some(scene.add_material(material));
    }
    append_mesh(&mut scene, "<STL_BINARY>", primitive)?;
    Ok(scene)
}

fn binary_object_color(header: &[u8]) -> Option<[f32; 4]> {
    const TOKEN: &[u8] = b"COLOR=";
    header.windows(TOKEN.len() + 4).find_map(|window| {
        let rgba: [u8; 4] = window.strip_prefix(TOKEN)?.try_into().ok()?;
        Some(rgba.map(|component| f32::from(component) / 255.0))
    })
}

fn read_facet_colors(
    ctx: &ImportContext<'_>,
    records: &[[u8; FACET_BYTES]],
    object_color: Option<[f32; 4]>,
) -> Result<ColorChannel, ImportError> {
    let fallback = object_color.unwrap_or(WHITE);
    let materialise = object_color.is_some();
    let charge = ctx.reserve_bytes(DECODED_BYTES, array_bytes::<[f32; 4]>(records.len())?)?;
    let mut colors = Vec::new();
    try_reserve(&mut colors, records.len(), "STL facet colors")?;
    for (face, record) in records.iter().enumerate() {
        if face.is_multiple_of(CHECKPOINT_BYTES / FACET_BYTES) {
            ctx.check_cancelled()?;
        }
        let [.., low, high] = *record;
        let attribute = u16::from_le_bytes([low, high]);
        colors.push(decode_facet_color(attribute, materialise).unwrap_or(fallback));
    }
    ctx.check_cancelled()?;
    charge.commit();
    Ok(ColorChannel::new(
        AttributeDomain::Face,
        ColorInterpretation::LinearColor,
        colors,
    ))
}

fn decode_facet_color(attribute: u16, materialise: bool) -> Option<[f32; 4]> {
    // Keep Baozi's set-bit validity rule in both channel orders.
    if attribute & FACET_COLOR_FLAG == 0 {
        return None;
    }
    let [low, green, high] =
        [0_u32, 5, 10].map(|shift| f32::from((attribute >> shift) & 0x1f) * (1.0 / 31.0));
    Some(if materialise {
        [low, green, high, 1.0]
    } else {
        [high, green, low, 1.0]
    })
}

fn read_ascii(ctx: &mut ImportContext<'_>, bytes: &[u8]) -> Result<Scene, ImportError> {
    if bytes.starts_with(UTF8_BOM) {
        recover(
            ctx,
            "stl-bom",
            "UTF-8 BOM in ASCII STL",
            byte_location(ctx, 0..UTF8_BOM.len()),
        )?;
    }
    let (text, recovered_encoding, _text_charge) = match std::str::from_utf8(bytes) {
        Ok(text) => (Cow::Borrowed(text), false, None),
        Err(error) => {
            let offset = error.valid_up_to();
            recover(
                ctx,
                "stl-encoding",
                "invalid UTF-8 in ASCII STL",
                byte_location(ctx, offset..offset + 1),
            )?;
            let charge = ctx.reserve_bytes(
                "STL geometry staging bytes",
                array_bytes::<[u8; 3]>(bytes.len())?,
            )?;
            let (text, recovered) = decode_text(bytes, ImportMode::Lenient)?;
            (text, recovered, Some(charge))
        }
    };
    ctx.check_cancelled()?;
    let mut lines = AsciiLines::new(&text, !recovered_encoding);
    let mut scene = Scene::default();
    let mut total_vertices = 0usize;
    let mut has_complete_solid = false;
    while let Some(opening) = lines.next(ctx)? {
        let (keyword, name) = statement(opening);
        if !keyword.eq_ignore_ascii_case("solid") {
            return Err(lines.line_error(ctx, opening, "expected solid"));
        }
        if !recovered_encoding && !name.is_ascii() {
            recover(
                ctx,
                "stl-utf8-name",
                "non-ASCII solid name in STL",
                lines.line_location(ctx, opening),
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
                        lines.line_location(ctx, line),
                    )?;
                }
                has_complete_solid = true;
                break;
            }
            if !keyword.eq_ignore_ascii_case("facet") {
                return Err(lines.line_error(ctx, line, "expected facet or endsolid"));
            }
            if facets.normals.is_empty() {
                check_placement(ctx, scene.meshes.len() + 1)?;
            }
            total_vertices = total_vertices
                .checked_add(3)
                .ok_or_else(|| ImportError::invalid_data("STL vertex count overflow"))?;
            ImportLimits::check_count("vertices", total_vertices, ctx.limits().max_vertices)?;
            read_ascii_facet(ctx, &mut lines, line, &mut facets)?;
        }
        if facets.normals.is_empty() {
            ctx.warn(
                Diagnostic::warning("stl-empty-solid", "ignored a solid without facets")
                    .at(lines.line_location(ctx, opening)),
            );
        } else {
            append_mesh(&mut scene, name, facets.into_primitive())?;
        }
    }
    if scene.meshes.is_empty() && (!has_complete_solid || ctx.mode() == ImportMode::Strict) {
        return Err(ImportError::invalid_data("STL contains no facets"));
    }
    ctx.check_cancelled()?;
    Ok(scene)
}

struct AsciiLines<'a> {
    scanner: TextScanner<'a>,
    bytes: &'a [u8],
    source_offsets: bool,
    next_checkpoint: usize,
    warned_bare_cr: bool,
}

impl<'a> AsciiLines<'a> {
    fn new(text: &'a str, source_offsets: bool) -> Self {
        Self {
            scanner: TextScanner::new(text),
            bytes: text.as_bytes(),
            source_offsets,
            next_checkpoint: 0,
            warned_bare_cr: false,
        }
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
                    source_line(
                        ctx,
                        line.number,
                        self.source_offsets.then_some(offset..offset + 1),
                    ),
                ));
            }
            if let [b'\r', tail @ ..] = &self.bytes[end..]
                && !self.warned_bare_cr
                && !tail.starts_with(b"\n")
            {
                recover(
                    ctx,
                    "stl-bare-cr",
                    "bare CR line ending in ASCII STL",
                    source_line(
                        ctx,
                        line.number,
                        self.source_offsets.then_some(end..end + 1),
                    ),
                )?;
                self.warned_bare_cr = true;
            }
            if !line.text.trim_ascii().is_empty() {
                return Ok(Some(line));
            }
        }
        Ok(None)
    }

    fn line_location(&self, ctx: &ImportContext<'_>, line: TextLine<'_>) -> SourceLocation {
        source_line(
            ctx,
            line.number,
            self.source_offsets
                .then_some(line.byte_offset..line.byte_offset + line.text.len()),
        )
    }

    fn line_error(
        &self,
        ctx: &ImportContext<'_>,
        line: TextLine<'_>,
        message: impl Into<String>,
    ) -> ImportError {
        ImportError::invalid_at(message, self.line_location(ctx, line))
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
            Err(self.line_error(ctx, line, format!("expected {expected}")))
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
    let normal = read_ascii_vector(ctx, lines, line, "facet normal")?;
    lines.expect_words(ctx, "outer loop")?;
    let mut vertices = [[0.0; 3]; 3];
    for vertex in &mut vertices {
        let line = lines.expect(ctx)?;
        *vertex = read_ascii_vector(ctx, lines, line, "vertex")?;
    }
    lines.expect_words(ctx, "endloop")?;
    lines.expect_words(ctx, "endfacet")?;
    facets.reserve(ctx, 3, 1)?;
    facets.push(normal, vertices);
    Ok(())
}

fn read_ascii_vector(
    ctx: &ImportContext<'_>,
    lines: &AsciiLines<'_>,
    line: TextLine<'_>,
    expected: &str,
) -> Result<[f32; 3], ImportError> {
    let mut words = line.text.split_ascii_whitespace();
    let invalid = || {
        lines.line_error(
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
            .and_then(|text| parse_f32(text).ok())
            .filter(|value| value.is_finite())
            .ok_or_else(invalid)?;
    }
    if words.next().is_some() {
        return Err(invalid());
    }
    Ok(value)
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
    fn reserve(
        &mut self,
        ctx: &ImportContext<'_>,
        vertices: usize,
        faces: usize,
    ) -> Result<(), ImportError> {
        let vectors = vertices
            .checked_add(faces)
            .ok_or_else(|| ImportError::invalid_data("STL geometry count overflow"))?;
        let charge = ctx.reserve_bytes(DECODED_BYTES, array_bytes::<[f32; 3]>(vectors)?)?;
        try_reserve(&mut self.positions, vertices, "STL positions")?;
        try_reserve(&mut self.normals, faces, "STL normals")?;
        charge.commit();
        Ok(())
    }

    fn push(&mut self, normal: [f32; 3], vertices: [[f32; 3]; 3]) {
        self.positions.extend_from_slice(&vertices);
        self.normals.push(normal);
    }

    fn into_primitive(self) -> Primitive {
        let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F32(self.positions));
        primitive.normals = Some(TypedAttribute::new(AttributeDomain::Face, self.normals));
        primitive
    }
}

fn append_mesh(scene: &mut Scene, name: &str, primitive: Primitive) -> Result<(), ImportError> {
    let index = u32::try_from(scene.meshes.len())
        .map_err(|_| ImportError::invalid_data("STL mesh index overflow"))?;
    let node = NodeId(index);
    let instance = MeshInstanceId(index);
    try_reserve(&mut scene.roots, 1, "STL roots")?;
    try_reserve(&mut scene.nodes, 1, "STL nodes")?;
    try_reserve(&mut scene.meshes, 1, "STL meshes")?;
    try_reserve(&mut scene.mesh_instances, 1, "STL instances")?;

    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.name = owned_name(name)?;
    let mut root = Node::new();
    root.name = owned_name(name)?;
    root.mesh_instances = vec![instance];
    scene.roots.push(node);
    scene.nodes.push(root);
    scene.meshes.push(mesh);
    scene
        .mesh_instances
        .push(MeshInstance::new(MeshId(index), node));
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
    SourceLocation::default()
        .with_path(Some(ctx.source_path().clone()))
        .with_byte_span(Some(byte_span))
}

fn source_line(
    ctx: &ImportContext<'_>,
    line: usize,
    byte_span: Option<Range<usize>>,
) -> SourceLocation {
    SourceLocation::default()
        .with_path(Some(ctx.source_path().clone()))
        .with_byte_span(byte_span)
        .with_line(Some(line))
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
