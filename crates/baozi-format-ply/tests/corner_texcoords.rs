mod common;

use baozi_core::{AttributeData, AttributeDomain};
use baozi_import::{ImportCause, ResourceLimits};
use common::{
    TestResult, assert_resource_limit, expected_error, import_bytes, import_bytes_result,
    ply_string_detail,
};

fn corner_uvs(format: &str, wide: bool, uv_first: bool, first_count: usize) -> Vec<u8> {
    let scalar = if wide { "double" } else { "float" };
    let uv_property = format!("property list uchar {scalar} texcoord\n");
    let indices_property = "property list uchar uint vertex_indices\n";
    let properties = if uv_first {
        format!("{uv_property}{indices_property}")
    } else {
        format!("{indices_property}{uv_property}")
    };
    let mut bytes = format!(
        "ply\nformat {format} 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\n\
         property float s\nproperty float t\nelement face 2\n{properties}end_header\n"
    ).into_bytes();
    if format == "ascii" {
        for _ in 0..4 {
            bytes.extend_from_slice(b"0 0 0 0.5 0.5\n");
        }
        for row in 0..2 {
            let count = if row == 0 { first_count } else { 6 };
            let indices = if row == 0 { "4 0 1 2 3" } else { "3 0 2 3" };
            let values = if row == 0 {
                if wide {
                    [-0.0_f64, 16_777_217.0, 1e100, 0.0, 1.0, 1.0, 0.0, 1.0]
                } else {
                    [-0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]
                }
            } else {
                [9.0, 8.0, 1.0, 1.0, 0.0, 1.0, 0.0, 0.0]
            };
            let values = (0..count)
                .map(|index| values[index % values.len()].to_string())
                .collect::<Vec<_>>()
                .join(" ");
            let uvs = format!("{count} {values}");
            let line = if uv_first {
                format!("{uvs} {indices}\n")
            } else {
                format!("{indices} {uvs}\n")
            };
            bytes.extend_from_slice(line.as_bytes());
        }
    } else {
        let little = format == "binary_little_endian";
        for _ in 0..4 {
            for value in [0.0_f32, 0.0, 0.0, 0.5, 0.5] {
                bytes.extend_from_slice(&if little {
                    value.to_le_bytes()
                } else {
                    value.to_be_bytes()
                });
            }
        }
        for row in 0..2 {
            let count = if row == 0 { first_count } else { 6 };
            let values = if row == 0 {
                if wide {
                    [-0.0_f64, 16_777_217.0, 1e100, 0.0, 1.0, 1.0, 0.0, 1.0]
                } else {
                    [-0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]
                }
            } else {
                [9.0, 8.0, 1.0, 1.0, 0.0, 1.0, 0.0, 0.0]
            };
            let mut uv_bytes = vec![count as u8];
            for index in 0..count {
                let value = values[index % values.len()];
                if wide {
                    uv_bytes.extend_from_slice(&if little {
                        value.to_le_bytes()
                    } else {
                        value.to_be_bytes()
                    });
                } else {
                    uv_bytes.extend_from_slice(&if little {
                        (value as f32).to_le_bytes()
                    } else {
                        (value as f32).to_be_bytes()
                    });
                }
            }
            let indices: &[u32] = if row == 0 { &[0, 1, 2, 3] } else { &[0, 2, 3] };
            let mut index_bytes = vec![indices.len() as u8];
            for index in indices {
                index_bytes.extend_from_slice(&if little {
                    index.to_le_bytes()
                } else {
                    index.to_be_bytes()
                });
            }
            if uv_first {
                bytes.extend_from_slice(&uv_bytes);
                bytes.extend_from_slice(&index_bytes);
            } else {
                bytes.extend_from_slice(&index_bytes);
                bytes.extend_from_slice(&uv_bytes);
            }
        }
    }
    bytes
}

#[test]
fn adjacent_faces_preserve_corner_uv_seams_and_vertex_uvs_in_all_encodings() -> TestResult<()> {
    for format in ["ascii", "binary_little_endian", "binary_big_endian"] {
        for wide in [false, true] {
            for uv_first in [false, true] {
                let report =
                    import_bytes("corner-seam.ply", &corner_uvs(format, wide, uv_first, 8))?;
                assert!(report.diagnostics().is_empty());
                assert!(report.loss_evidence().is_empty());
                let primitive = report
                    .scene()
                    .meshes()
                    .next()
                    .unwrap()
                    .primitives()
                    .next()
                    .unwrap();
                assert_eq!(primitive.indices(), Some(&[0, 1, 2, 3, 0, 2, 3][..]));
                let vertex_uv = primitive.texcoords(0, AttributeDomain::Vertex).unwrap();
                assert_eq!(
                    vertex_uv.data(),
                    AttributeData::DenseF32 {
                        lanes: 2,
                        values: &[0.5; 8]
                    }
                );
                let corner_uv = primitive
                    .texcoords(0, AttributeDomain::Corner)
                    .expect("retained Corner UV");
                assert_eq!(corner_uv.len(), 7);
                let expected = [
                    -0.0_f64, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 9.0, 8.0, 1.0, 1.0, 0.0, 1.0,
                ];
                if wide {
                    let AttributeData::DenseF64 { lanes: 2, values } = corner_uv.data() else {
                        panic!("Corner double UV narrowed");
                    };
                    assert_eq!(
                        values
                            .iter()
                            .map(|value| value.to_bits())
                            .collect::<Vec<_>>(),
                        [
                            -0.0_f64,
                            16_777_217.0,
                            1e100,
                            0.0,
                            1.0,
                            1.0,
                            0.0,
                            1.0,
                            9.0,
                            8.0,
                            1.0,
                            1.0,
                            0.0,
                            1.0
                        ]
                        .map(f64::to_bits)
                    );
                } else {
                    let AttributeData::DenseF32 { lanes: 2, values } = corner_uv.data() else {
                        panic!("Corner float UV widened");
                    };
                    assert_eq!(
                        values
                            .iter()
                            .map(|value| value.to_bits())
                            .collect::<Vec<_>>(),
                        expected.map(|value| (value as f32).to_bits())
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn malformed_uv_cardinality_is_named_and_never_publishes_a_scene() -> TestResult<()> {
    for format in ["ascii", "binary_little_endian", "binary_big_endian"] {
        for uv_first in [false, true] {
            for count in [6, 7, 10] {
                let failure = expected_error(import_bytes_result(
                    "bad-face-uv.ply",
                    &corner_uvs(format, true, uv_first, count),
                    ResourceLimits::default(),
                )?)?;
                let ImportCause::Format(envelope) = failure.cause() else {
                    panic!(
                        "expected named UV cardinality error, got {:?}",
                        failure.cause()
                    );
                };
                assert_eq!(envelope.code(), "ply.invalid_texcoord_cardinality");
                assert_eq!(
                    ply_string_detail(envelope, "context"),
                    Some("face.texcoord")
                );
                assert_eq!(failure.ledger().committed_scene_publications(), 0);
                assert_eq!(failure.ledger().current_live_bytes(), 0);
            }
        }
    }
    Ok(())
}

#[test]
fn corner_uv_cells_are_admitted_before_growth_and_numeric_decode() -> TestResult<()> {
    for format in ["ascii", "binary_little_endian", "binary_big_endian"] {
        for uv_first in [false, true] {
            let mut bytes = corner_uvs(format, true, uv_first, 8);
            if format == "ascii" {
                let start = bytes
                    .windows(4)
                    .position(|window| window == b"8 -0")
                    .unwrap()
                    + 2;
                bytes.splice(start..start + 2, b"NaN".iter().copied());
            } else {
                let header_end = bytes
                    .windows(11)
                    .position(|window| window == b"end_header\n")
                    .unwrap()
                    + 11;
                let value_start = header_end + 4 * 5 * 4 + if uv_first { 1 } else { 1 + 4 * 4 + 1 };
                bytes[value_start..value_start + 8].copy_from_slice(&if format
                    == "binary_little_endian"
                {
                    f64::NAN.to_le_bytes()
                } else {
                    f64::NAN.to_be_bytes()
                });
            }
            let mut limits = ResourceLimits::default();
            limits.max_total_vertex_attribute_cells = 11;
            let failure =
                expected_error(import_bytes_result("corner-uv-limit.ply", &bytes, limits)?)?;
            assert_resource_limit(&failure, "max_total_vertex_attribute_cells");
            assert_eq!(failure.ledger().committed_scene_publications(), 0);
            assert_eq!(failure.ledger().current_live_bytes(), 0);
            let failure = expected_error(import_bytes_result(
                "corner-uv-nan.ply",
                &bytes,
                ResourceLimits::default(),
            )?)?;
            let ImportCause::Format(envelope) = failure.cause() else {
                panic!("nonfinite Corner UV must be a format failure");
            };
            assert_eq!(envelope.code(), "ply.invalid_scalar");
        }
    }
    Ok(())
}

#[test]
fn face_texcoord_profile_rejects_duplicate_lists_and_nonfloating_items() -> TestResult<()> {
    for format in ["ascii", "binary_little_endian", "binary_big_endian"] {
        for replacement in [
            "property list uchar uint texcoord\n",
            "property list float double texcoord\n",
            "property list uchar double texcoord\nproperty list uchar double texcoord\n",
        ] {
            let source = corner_uvs(format, true, false, 8);
            let header_end = source
                .windows(11)
                .position(|window| window == b"end_header\n")
                .unwrap()
                + 11;
            let mut bytes = std::str::from_utf8(&source[..header_end])
                .unwrap()
                .replace("property list uchar double texcoord\n", replacement)
                .into_bytes();
            bytes.extend_from_slice(&source[header_end..]);
            let failure = expected_error(import_bytes_result(
                "face-uv-schema.ply",
                &bytes,
                ResourceLimits::default(),
            )?)?;
            let ImportCause::Format(envelope) = failure.cause() else {
                panic!("UV schema failure");
            };
            assert_eq!(envelope.code(), "ply.invalid_schema");
            assert_eq!(
                ply_string_detail(envelope, "context"),
                Some("face.texcoord")
            );
            assert_eq!(failure.ledger().committed_scene_publications(), 0);
        }
    }
    Ok(())
}
