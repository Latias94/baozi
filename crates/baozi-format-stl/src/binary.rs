use crate::detect::{BINARY_PREAMBLE_BYTES, FACET_BYTES, HEADER_BYTES};
use crate::error::{StlFailure, StlFailureCode};
use crate::parser::{ParsedMesh, ParsedStl};
use baozi_import::authoring::Color;
use baozi_import::{
    ImportWorkClass, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, ParseContext, ParseFailure, ParseResult,
};

const MATERIALISE_COLOR_TOKEN: &[u8] = b"COLOR=";

pub(crate) fn parse<'session>(
    context: &mut ParseContext<'session, '_>,
    bytes: &[u8],
    facets: u32,
) -> ParseResult<ParsedStl<'session>> {
    let face_count =
        usize::try_from(facets).map_err(|_| context.allocation_failure("stl-binary-face-count"))?;
    let record_bytes = face_count
        .checked_mul(FACET_BYTES)
        .ok_or_else(|| context.allocation_failure("stl-binary-size"))?;
    let expected = BINARY_PREAMBLE_BYTES
        .checked_add(record_bytes)
        .ok_or_else(|| context.allocation_failure("stl-binary-size"))?;
    if expected != bytes.len() {
        let expected = usize_amount(context, expected, "stl-expected-size")?;
        let actual = usize_amount(context, bytes.len(), "stl-actual-size")?;
        return Err(context.format_failure(
            StlFailure::content(
                StlFailureCode::BinarySizeMismatch,
                "facet-count",
                "declared-count-does-not-match-size",
            )
            .with_counts(expected, actual),
        ));
    }
    if facets == 0 {
        return Err(context.format_failure(StlFailure::content(
            StlFailureCode::EmptyGeometry,
            "binary-facets",
            "zero-facets",
        )));
    }
    let vertex_count = face_count
        .checked_mul(3)
        .ok_or_else(|| context.allocation_failure("stl-binary-vertex-count"))?;
    let Some(header) = bytes.get(..HEADER_BYTES) else {
        return Err(context.format_failure(StlFailure::content(
            StlFailureCode::InvalidStructure,
            "binary-header",
            "truncated",
        )));
    };
    context.charge(
        ImportWorkClass::DecodeWork,
        usize_amount(context, BINARY_PREAMBLE_BYTES, "stl-binary-preamble")?,
    )?;
    let object_color = materialise_default_color(header);
    let materialise = object_color.is_some();
    let mut positions = context.vec("stl-binary-positions");
    let mut normals = context.vec("stl-binary-normals");
    let mut facet_colors = context.vec("stl-binary-facet-colors");
    let mut has_facet_colors = false;
    let mut has_fallback_facets = false;
    // Exact input size establishes complete 50-byte records; each batch is admitted before growth.
    for batch in
        bytes[BINARY_PREAMBLE_BYTES..].chunks(FACET_BYTES * MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS)
    {
        let faces = batch.len() / FACET_BYTES;
        let vertices = faces * 3;
        context.charge_batch([
            (
                ImportWorkClass::DecodeWork,
                usize_amount(context, batch.len(), "stl-binary-decode")?,
            ),
            (
                ImportWorkClass::Faces,
                usize_amount(context, faces, "stl-binary-faces")?,
            ),
            (
                ImportWorkClass::Vertices,
                usize_amount(context, vertices, "stl-binary-vertices")?,
            ),
            (
                ImportWorkClass::AttributeCells,
                usize_amount(context, vertices + faces, "stl-binary-attribute-cells")?,
            ),
            (
                ImportWorkClass::Records,
                usize_amount(context, faces, "stl-binary-records")?,
            ),
        ])?;
        context.reserve(&mut positions, vertices)?;
        context.reserve(&mut normals, faces)?;
        context.reserve(&mut facet_colors, faces)?;
        for record in batch.chunks_exact(FACET_BYTES) {
            let record: &[u8; FACET_BYTES] =
                record.try_into().expect("exact binary STL record size");
            let facet = decode_facet(record, materialise);
            positions.try_extend_from_slice_reserved(&facet.positions)?;
            normals.try_push_reserved(facet.normal)?;
            has_facet_colors |= facet.color.is_some();
            has_fallback_facets |= facet.color.is_none();
            facet_colors.try_push_reserved(facet.color)?;
            #[cfg(test)]
            crate::control_tests::facet_written(
                crate::control_tests::WriteSite::BinaryFacet,
                facet_colors.len(),
                positions.as_slice(),
                normals.as_slice(),
            );
        }
    }
    context.poll()?;
    debug_assert_eq!(positions.len(), vertex_count);
    let colors = if has_facet_colors {
        let fallback = object_color.unwrap_or(Color::WHITE);
        let mut colors = context.vec("stl-binary-colors");
        for batch in facet_colors
            .as_slice()
            .chunks(MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS)
        {
            let faces = usize_amount(context, batch.len(), "stl-binary-color-composition")?;
            context.charge_batch([
                (ImportWorkClass::AttributeCells, faces),
                (ImportWorkClass::WorkUnits, faces),
            ])?;
            context.reserve(&mut colors, batch.len())?;
            for color in batch.iter().copied() {
                colors.try_push_reserved(color_components(color.unwrap_or(fallback)))?;
                #[cfg(test)]
                crate::control_tests::color_row_written(colors.as_slice());
            }
        }
        context.poll()?;
        Some(colors)
    } else {
        None
    };
    let name_value = "<STL_BINARY>";
    context.charge_batch([
        (ImportWorkClass::Meshes, 1),
        (
            ImportWorkClass::StringBytes,
            usize_amount(context, name_value.len(), "stl-binary-name")?,
        ),
    ])?;
    let mut name = context.string("stl-binary-name");
    context.append(&mut name, name_value)?;
    let mut meshes = context.vec("stl-binary-meshes");
    context.push(
        &mut meshes,
        ParsedMesh {
            source_ordinal: 0,
            name: Some(name),
            positions,
            normals,
            colors,
        },
    )?;
    Ok(ParsedStl {
        material_color: object_color.filter(|_| has_fallback_facets),
        meshes,
    })
}

struct DecodedFacet {
    normal: [f32; 3],
    positions: [[f32; 3]; 3],
    color: Option<Color>,
}

fn decode_facet(record: &[u8; FACET_BYTES], materialise: bool) -> DecodedFacet {
    DecodedFacet {
        normal: vec3_at(record, 0),
        positions: [
            vec3_at(record, 12),
            vec3_at(record, 24),
            vec3_at(record, 36),
        ],
        color: facet_color(u16::from_le_bytes([record[48], record[49]]), materialise),
    }
}
fn vec3_at(record: &[u8; FACET_BYTES], offset: usize) -> [f32; 3] {
    [
        f32_at(record, offset),
        f32_at(record, offset + 4),
        f32_at(record, offset + 8),
    ]
}
fn f32_at(record: &[u8; FACET_BYTES], offset: usize) -> f32 {
    let mut bytes = [0; 4];
    bytes.copy_from_slice(&record[offset..offset + 4]);
    f32::from_le_bytes(bytes)
}
fn usize_amount(
    context: &ParseContext<'_, '_>,
    value: usize,
    resource: &'static str,
) -> Result<u64, ParseFailure> {
    u64::try_from(value).map_err(|_| context.allocation_failure(resource))
}

fn materialise_default_color(header: &[u8]) -> Option<Color> {
    header
        .windows(MATERIALISE_COLOR_TOKEN.len() + 4)
        .find(|window| window.starts_with(MATERIALISE_COLOR_TOKEN))
        .map(|window| {
            let mut rgba = [0; 4];
            rgba.copy_from_slice(
                &window[MATERIALISE_COLOR_TOKEN.len()..MATERIALISE_COLOR_TOKEN.len() + 4],
            );
            let [r, g, b, a] = rgba;
            Color::linear_rgba(byte_color(r), byte_color(g), byte_color(b), byte_color(a))
        })
}

fn facet_color(attribute: u16, materialise: bool) -> Option<Color> {
    if attribute & 0x8000 == 0 {
        return None;
    }
    let scale = 1.0 / 31.0;
    let low = (attribute & 0x1f) as f32 * scale;
    let mid = ((attribute >> 5) & 0x1f) as f32 * scale;
    let high = ((attribute >> 10) & 0x1f) as f32 * scale;
    if materialise {
        Some(Color::linear_rgba(low, mid, high, 1.0))
    } else {
        Some(Color::linear_rgba(high, mid, low, 1.0))
    }
}

fn byte_color(value: u8) -> f32 {
    value as f32 / 255.0
}

const fn color_components(value: Color) -> [f32; 4] {
    [value.r, value.g, value.b, value.a]
}
