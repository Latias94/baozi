use crate::detect::{BINARY_PREAMBLE_BYTES, FACET_BYTES, HEADER_BYTES};
use crate::error::{StlFailure, StlFailureCode};
use baozi_import::authoring::{Color, GeometryValueSource};
use baozi_import::{
    ImportWorkClass, MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS, ParseContext, ParseFailure, ParseResult,
};
use std::convert::Infallible;

const MATERIALISE_COLOR_TOKEN: &[u8] = b"COLOR=";
pub(crate) const MESH_NAME: &str = "<STL_BINARY>";

pub(crate) struct BinaryStl<'input> {
    pub(crate) positions: BinaryField<'input>,
    pub(crate) normals: BinaryField<'input>,
    pub(crate) colors: Option<BinaryField<'input>>,
    pub(crate) material_color: Option<Color>,
}

pub(crate) struct BinaryField<'input> {
    records: &'input [[u8; FACET_BYTES]],
    role: BinaryRole,
    logical_count: u32,
}

#[derive(Clone, Copy)]
enum BinaryRole {
    Position,
    Normal,
    Color { materialise: bool, fallback: Color },
}

impl BinaryField<'_> {
    pub(crate) fn logical_count(&self) -> u32 {
        self.logical_count
    }
}

impl GeometryValueSource<f32> for BinaryField<'_> {
    fn read(&self, scalar_offset: usize, destination: &mut [f32]) -> Result<usize, Infallible> {
        if destination.is_empty() {
            return Ok(0);
        }
        let (record_scalars, byte_offset) = match self.role {
            BinaryRole::Position => (9, 12),
            BinaryRole::Normal => (3, 0),
            BinaryRole::Color { .. } => (4, 0),
        };
        let Some(records) = self.records.get(scalar_offset / record_scalars..) else {
            return Ok(0);
        };
        let mut component_offset = scalar_offset % record_scalars;
        let mut written = 0;
        for record in records {
            let count = (record_scalars - component_offset).min(destination.len() - written);
            let output = &mut destination[written..written + count];
            match self.role {
                BinaryRole::Color {
                    materialise,
                    fallback,
                } => {
                    let attribute = u16::from_le_bytes([record[48], record[49]]);
                    let color =
                        color_components(facet_color(attribute, materialise).unwrap_or(fallback));
                    output.copy_from_slice(&color[component_offset..component_offset + count]);
                }
                BinaryRole::Position | BinaryRole::Normal => {
                    for (index, value) in output.iter_mut().enumerate() {
                        *value = f32_at(record, byte_offset + (component_offset + index) * 4);
                    }
                }
            }
            written += count;
            if written == destination.len() {
                break;
            }
            component_offset = 0;
        }
        #[cfg(test)]
        crate::control_tests::binary_values_read(
            match self.role {
                BinaryRole::Position => "positions",
                BinaryRole::Normal => "normals",
                BinaryRole::Color { .. } => "colors",
            },
            scalar_offset,
            &destination[..written],
        );
        Ok(written)
    }
}

pub(crate) fn parse<'input>(
    context: &mut ParseContext<'_, '_>,
    bytes: &'input [u8],
    facets: u32,
) -> ParseResult<BinaryStl<'input>> {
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
    let vertex_count = facets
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
        ImportWorkClass::WorkUnits,
        usize_amount(context, BINARY_PREAMBLE_BYTES, "stl-binary-preamble")?,
    )?;
    let object_color = materialise_default_color(header);
    let materialise = object_color.is_some();
    let records = bytes[BINARY_PREAMBLE_BYTES..].as_chunks::<FACET_BYTES>().0;
    let mut has_facet_colors = false;
    let mut has_fallback_facets = false;
    for batch in records.chunks(MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS) {
        let faces = batch.len();
        let vertices = faces * 3;
        context.charge_batch([
            (
                ImportWorkClass::WorkUnits,
                usize_amount(context, faces * FACET_BYTES, "stl-binary-decode")?,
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
        for record in batch {
            let has_color = u16::from_le_bytes([record[48], record[49]]) & 0x8000 != 0;
            has_facet_colors |= has_color;
            has_fallback_facets |= !has_color;
        }
        #[cfg(test)]
        crate::control_tests::facet_scan_completed(faces);
    }
    context.poll()?;
    let colors = if has_facet_colors {
        context.charge(ImportWorkClass::AttributeCells, u64::from(facets))?;
        Some(BinaryField {
            records,
            role: BinaryRole::Color {
                materialise,
                fallback: object_color.unwrap_or(Color::WHITE),
            },
            logical_count: facets,
        })
    } else {
        None
    };
    context.enforce_resource_limit(
        "string-bytes",
        usize_amount(context, MESH_NAME.len(), "stl-binary-name")?,
        usize_amount(context, context.limits().max_string_bytes, "string-bytes")?,
    )?;
    context.charge(ImportWorkClass::Meshes, 1)?;
    context.poll()?;
    Ok(BinaryStl {
        positions: BinaryField {
            records,
            role: BinaryRole::Position,
            logical_count: vertex_count,
        },
        normals: BinaryField {
            records,
            role: BinaryRole::Normal,
            logical_count: facets,
        },
        colors,
        material_color: object_color.filter(|_| has_fallback_facets),
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_preserve_literal_float_bits_across_records() {
        let mut records = [[0; FACET_BYTES]; 2];
        records[0][8..12].copy_from_slice(&[0x01, 0x00, 0x80, 0x7f]);
        records[1][0..4].copy_from_slice(&[0x00, 0x00, 0x00, 0x80]);
        records[1][4..8].copy_from_slice(&[0x01, 0x00, 0x00, 0x00]);
        records[0][44..48].copy_from_slice(&[0x00, 0x00, 0x80, 0xff]);
        records[1][12..16].copy_from_slice(&[0x45, 0x23, 0xc1, 0x7f]);
        records[1][16..20].copy_from_slice(&[0x01, 0x00, 0x00, 0x00]);
        let positions = BinaryField {
            records: &records,
            role: BinaryRole::Position,
            logical_count: 6,
        };
        let normals = BinaryField {
            records: &records,
            role: BinaryRole::Normal,
            logical_count: 2,
        };
        let mut output = [0.0; 3];
        assert_eq!(positions.logical_count(), 6);
        assert_eq!(positions.read(8, &mut output), Ok(3));
        assert_eq!(output.map(f32::to_bits), [0xff80_0000, 0x7fc1_2345, 1]);
        assert_eq!(normals.logical_count(), 2);
        assert_eq!(normals.read(2, &mut output), Ok(3));
        assert_eq!(output.map(f32::to_bits), [0x7f80_0001, 0x8000_0000, 1]);
    }

    #[test]
    fn sources_return_short_counts_without_writing_past_the_end() {
        let records = [[0; FACET_BYTES]; 1];
        for (role, logical_count, scalar_count) in [
            (BinaryRole::Position, 3, 9),
            (BinaryRole::Normal, 1, 3),
            (
                BinaryRole::Color {
                    materialise: false,
                    fallback: Color::WHITE,
                },
                1,
                4,
            ),
        ] {
            let source = BinaryField {
                records: &records,
                role,
                logical_count,
            };
            let mut output = [42.0; 3];
            assert_eq!(source.read(scalar_count - 1, &mut output), Ok(1));
            assert_eq!(output[1..], [42.0; 2]);
            for offset in [scalar_count, scalar_count + 1, usize::MAX] {
                output.fill(42.0);
                assert_eq!(source.read(offset, &mut output), Ok(0));
                assert_eq!(output, [42.0; 3]);
            }
            assert_eq!(source.read(usize::MAX, &mut []), Ok(0));
        }
    }

    #[test]
    fn color_source_reads_partial_rows_and_fallback_alpha() {
        let mut records = [[0; FACET_BYTES]; 2];
        records[0][48..50].copy_from_slice(&[0x1f, 0x80]);
        records[1][48..50].copy_from_slice(&[0xff, 0x7f]);
        for (materialise, blue) in [(false, 1.0), (true, 0.0)] {
            let source = BinaryField {
                records: &records,
                role: BinaryRole::Color {
                    materialise,
                    fallback: Color::linear_rgba(0.25, 0.5, 0.75, 0.125),
                },
                logical_count: 2,
            };
            let mut output = [0.0; 6];
            assert_eq!(source.logical_count(), 2);
            assert_eq!(source.read(2, &mut output), Ok(6));
            assert_eq!(output, [blue, 1.0, 0.25, 0.5, 0.75, 0.125]);
        }
    }
}
