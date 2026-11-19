mod common;

use baozi_core::{AttributeData, AttributeDomain, AttributeSemanticRef, PrimitiveRef};
use baozi_format_ply::PlyFailureCode;
use baozi_import::{ImportLossKind, ImportReport, LossPolicy, ResourceLimits};
use common::{
    TestResult, assert_resource_limit, expected_error, expected_ply_failure, expected_report,
    import_bytes, import_bytes_result, import_bytes_result_with_loss_policy, ply_string_detail,
    ply_unsigned_detail,
};

const FORMATS: [&str; 3] = ["ascii", "binary_little_endian", "binary_big_endian"];
const F64_COLORS: [[f64; 4]; 3] = [
    [-0.0, 0.1, f64::from_bits(0.1_f64.to_bits() + 1), 1.0],
    [
        f64::from_bits(1),
        f64::from_bits(0.1_f64.to_bits() - 1),
        0.0,
        -0.0,
    ],
    [1.0, 0.5, 1e-100, 1.0],
];

fn fixture(
    format: &str,
    domain: AttributeDomain,
    scalars: [&str; 4],
    colors: [[f64; 4]; 3],
    alpha: bool,
) -> Vec<u8> {
    let names = ["red", "green", "blue", "alpha"];
    let columns: [_; 4] = std::array::from_fn(|lane| (names[lane], scalars[lane]));
    let lanes = if alpha { 4 } else { 3 };
    color_fixture(format, domain, &columns[..lanes], colors)
}

fn color_fixture<const N: usize>(
    format: &str,
    domain: AttributeDomain,
    columns: &[(&str, &str)],
    rows: [[f64; N]; 3],
) -> Vec<u8> {
    let face = domain == AttributeDomain::Face;
    let mut bytes = format!(
        "ply\nformat {format} 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\n"
    ).into_bytes();
    if face {
        bytes.extend_from_slice(b"element face 3\nproperty list uchar uint vertex_indices\n");
    }
    for &(name, scalar) in columns {
        bytes.extend_from_slice(format!("property {scalar} {name}\n").as_bytes());
    }
    bytes.extend_from_slice(b"end_header\n");
    if face {
        if format == "ascii" {
            bytes.extend_from_slice(b"0 0 0\n0 0 0\n0 0 0\n");
        } else {
            bytes.resize(bytes.len() + 36, 0);
        }
    }
    for row in rows {
        if format == "ascii" {
            bytes.extend_from_slice(if face { b"3 0 1 2 " } else { b"0 0 0 " });
        } else if face {
            bytes.push(3);
            for index in [0_u32, 1, 2] {
                bytes.extend_from_slice(&if format == "binary_little_endian" {
                    index.to_le_bytes()
                } else {
                    index.to_be_bytes()
                });
            }
        } else {
            bytes.resize(bytes.len() + 12, 0);
        }
        for (value, &(_, scalar)) in row.into_iter().zip(columns) {
            if format == "ascii" {
                bytes.extend_from_slice(format!("{value} ").as_bytes());
                continue;
            }
            macro_rules! append {
                ($value:expr) => {
                    bytes.extend_from_slice(&if format == "binary_little_endian" {
                        ($value).to_le_bytes()
                    } else {
                        ($value).to_be_bytes()
                    })
                };
            }
            match scalar {
                "float" | "float32" => append!(value as f32),
                "double" | "float64" => append!(value),
                "uchar" => append!(value as u8),
                "ushort" => append!(value as u16),
                "uint" => append!(value as u32),
                "int" => append!(value as i32),
                _ => panic!("unsupported color fixture type"),
            }
        }
        if format == "ascii" {
            bytes.push(b'\n');
        }
    }
    bytes
}

fn primitive(report: &ImportReport) -> PrimitiveRef<'_> {
    report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
}

#[test]
fn competing_color_aliases_keep_long_rgba_and_exact_custom_fields() -> TestResult<()> {
    let columns = [
        ("red", "uchar"),
        ("green", "uchar"),
        ("blue", "uchar"),
        ("alpha", "uchar"),
        ("r", "double"),
        ("g", "uint"),
        ("b", "float"),
        ("a", "uchar"),
    ];
    let rows = [
        [255.0, 0.0, 0.0, 255.0, -0.0, 16_777_217.0, 1.0, 64.0],
        [0.0, 255.0, 0.0, 64.0, 0.1, 4_294_967_295.0, 0.25, 255.0],
        [0.0, 0.0, 255.0, 0.0, 0.10000000000000002, 0.0, -0.0, 128.0],
    ];
    for format in FORMATS {
        for domain in [AttributeDomain::Vertex, AttributeDomain::Face] {
            for order in [[0, 1, 2, 3, 4, 5, 6, 7], [7, 6, 5, 4, 3, 2, 1, 0]] {
                let bytes = color_fixture(
                    format,
                    domain,
                    &order.map(|index| columns[index]),
                    rows.map(|row| order.map(|index| row[index])),
                );
                let mut limits = ResourceLimits::default();
                limits.max_vertex_attribute_streams_per_mesh = 6;
                limits.max_total_vertex_attribute_cells = 18;
                let report = expected_report(import_bytes_result(
                    "competing-colors.ply",
                    &bytes,
                    limits.clone(),
                )?)?;
                assert!(report.diagnostics().is_empty());
                assert!(report.loss_evidence().is_empty());
                let primitive = primitive(&report);
                let color = primitive
                    .attribute(AttributeSemanticRef::Color(0), domain)
                    .unwrap();
                let AttributeData::DenseF32 { lanes: 4, values } = color.data() else {
                    panic!("selected uchar RGBA must keep F32 in {format}, {domain:?}, {order:?}");
                };
                let alpha = f32::from_bits(0x3e80_8081);
                assert_eq!(
                    values,
                    &[1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, alpha, 0.0, 0.0, 1.0, 0.0]
                );
                assert_eq!(primitive.attributes().len(), 6);
                let custom = |name| {
                    primitive
                        .attribute(AttributeSemanticRef::Custom(name), domain)
                        .unwrap()
                        .data()
                };
                let AttributeData::DenseF64 { lanes: 1, values } = custom("ply:r") else {
                    panic!("custom r must keep F64");
                };
                assert_eq!(
                    values
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>(),
                    [
                        0x8000_0000_0000_0000,
                        0x3fb9_9999_9999_999a,
                        0x3fb9_9999_9999_999b,
                    ]
                );
                let AttributeData::DenseF32 { lanes: 1, values } = custom("ply:b") else {
                    panic!("custom b must keep F32");
                };
                assert_eq!(
                    values
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>(),
                    [0x3f80_0000, 0x3e80_0000, 0x8000_0000]
                );
                for (name, values) in [
                    ("ply:g", &[16_777_217, u32::MAX, 0]),
                    ("ply:a", &[64, 255, 128]),
                ] {
                    assert_eq!(custom(name), AttributeData::DenseU32 { lanes: 1, values });
                }

                for (stream_limit, cell_limit, resource) in [
                    (5, 18, "max_vertex_attribute_streams_per_mesh"),
                    (6, 17, "max_total_vertex_attribute_cells"),
                ] {
                    let mut limits = limits.clone();
                    limits.max_vertex_attribute_streams_per_mesh = stream_limit;
                    limits.max_total_vertex_attribute_cells = cell_limit;
                    let failure = expected_error(import_bytes_result(
                        "competing-colors.ply",
                        &bytes,
                        limits,
                    )?)?;
                    assert_resource_limit(&failure, resource);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn complete_short_rgb_prefers_short_alpha_and_falls_back_to_long_alpha() -> TestResult<()> {
    let columns = [
        ("red", "int"),
        ("r", "float"),
        ("g", "uchar"),
        ("b", "uchar"),
        ("alpha", "double"),
        ("a", "float"),
    ];
    let row = [-16_777_217.0, 0.25, 0.0, 255.0, 0.1, 0.5];
    for format in FORMATS {
        for domain in [AttributeDomain::Vertex, AttributeDomain::Face] {
            for short_alpha in [false, true] {
                let columns = &columns[..5 + usize::from(short_alpha)];
                let bytes = color_fixture(format, domain, columns, [row; 3]);
                let report = import_bytes("complete-short-rgb.ply", &bytes)?;
                assert!(report.diagnostics().is_empty());
                assert!(report.loss_evidence().is_empty());
                let primitive = primitive(&report);
                let color = primitive
                    .attribute(AttributeSemanticRef::Color(0), domain)
                    .unwrap();
                let long_alpha =
                    primitive.attribute(AttributeSemanticRef::Custom("ply:alpha"), domain);
                if short_alpha {
                    assert_eq!(
                        color.data(),
                        AttributeData::DenseF32 {
                            lanes: 4,
                            values: [[0.25, 0.0, 1.0, 0.5]; 3].as_flattened(),
                        }
                    );
                    assert_eq!(
                        long_alpha.unwrap().data(),
                        AttributeData::DenseF64 {
                            lanes: 1,
                            values: &[0.1; 3],
                        }
                    );
                } else {
                    assert_eq!(
                        color.data(),
                        AttributeData::DenseF64 {
                            lanes: 4,
                            values: [[0.25, 0.0, 1.0, 0.1]; 3].as_flattened(),
                        }
                    );
                    assert!(long_alpha.is_none());
                }
                assert_eq!(
                    primitive
                        .attribute(AttributeSemanticRef::Custom("ply:red"), domain)
                        .unwrap()
                        .data(),
                    AttributeData::DenseI32 {
                        lanes: 1,
                        values: &[-16_777_217; 3],
                    }
                );
            }
        }
    }
    Ok(())
}

#[test]
fn incomplete_spellings_combine_rgb_and_default_missing_alpha() -> TestResult<()> {
    let columns = [
        ("r", "double"),
        ("red", "uchar"),
        ("green", "uchar"),
        ("b", "float"),
    ];
    let row = [-2.5, 255.0, 0.0, 0.25];
    for format in FORMATS {
        for domain in [AttributeDomain::Vertex, AttributeDomain::Face] {
            let bytes = color_fixture(format, domain, &columns, [row; 3]);
            let report = import_bytes("mixed-rgb.ply", &bytes)?;
            assert!(report.diagnostics().is_empty());
            assert!(report.loss_evidence().is_empty());
            let primitive = primitive(&report);
            assert_eq!(primitive.attributes().len(), 3);
            assert_eq!(
                primitive
                    .attribute(AttributeSemanticRef::Color(0), domain)
                    .unwrap()
                    .data(),
                AttributeData::DenseF32 {
                    lanes: 4,
                    values: [[1.0, 0.0, 0.25, 1.0]; 3].as_flattened(),
                }
            );
            assert_eq!(
                primitive
                    .attribute(AttributeSemanticRef::Custom("ply:r"), domain)
                    .unwrap()
                    .data(),
                AttributeData::DenseF64 {
                    lanes: 1,
                    values: &[-2.5; 3],
                }
            );
        }
    }
    Ok(())
}

#[test]
fn partial_color_keeps_unselected_aliases_with_loss_authority() -> TestResult<()> {
    let columns = [("red", "uchar"), ("r", "uint"), ("a", "uchar")];
    for format in FORMATS {
        for domain in [AttributeDomain::Vertex, AttributeDomain::Face] {
            let bytes = color_fixture(format, domain, &columns, [[255.0, 16_777_217.0, 64.0]; 3]);
            let source = "partial-color-aliases.ply";
            let failure = expected_error(import_bytes_result(
                source,
                &bytes,
                ResourceLimits::default(),
            )?)?;
            assert_eq!(failure.loss_evidence().len(), 1);
            assert_eq!(
                failure.loss_evidence()[0].code().as_str(),
                "ply.partial_colors_ignored"
            );

            let report = expected_report(import_bytes_result_with_loss_policy(
                source,
                &bytes,
                ResourceLimits::default(),
                LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss),
            )?)?;
            assert_eq!(report.loss_evidence().len(), 1);
            assert_eq!(
                report.loss_evidence()[0].code().as_str(),
                "ply.partial_colors_ignored"
            );
            assert_eq!(report.diagnostics().len(), 1);
            let primitive = primitive(&report);
            assert!(
                primitive
                    .attribute(AttributeSemanticRef::Color(0), domain)
                    .is_none()
            );
            assert_eq!(
                primitive
                    .attribute(AttributeSemanticRef::Custom("ply:r"), domain)
                    .unwrap()
                    .data(),
                AttributeData::DenseU32 {
                    lanes: 1,
                    values: &[16_777_217; 3],
                }
            );
        }
    }
    Ok(())
}

#[test]
fn repeated_color_name_reports_the_second_declaration() -> TestResult<()> {
    let columns = [
        ("red", "uchar"),
        ("green", "uchar"),
        ("blue", "uchar"),
        ("red", "double"),
    ];
    let declaration = b"property double red\n";
    for format in FORMATS {
        for (domain, context) in [
            (AttributeDomain::Vertex, "vertex.color"),
            (AttributeDomain::Face, "face.color"),
        ] {
            let bytes = color_fixture(format, domain, &columns, [[255.0, 0.0, 0.0, 0.5]; 3]);
            let offset = bytes
                .windows(declaration.len())
                .position(|line| line == declaration)
                .unwrap();
            let failure = expected_error(import_bytes_result(
                "duplicate-color.ply",
                &bytes,
                ResourceLimits::default(),
            )?)?;
            let envelope = expected_ply_failure(&failure, PlyFailureCode::InvalidSchema);
            assert_eq!(ply_string_detail(envelope, "context"), Some(context));
            assert_eq!(
                ply_unsigned_detail(envelope, "byte_offset"),
                Some(offset as u64)
            );
        }
    }
    Ok(())
}

#[test]
fn f64_vertex_and_face_colors_preserve_adjacent_values_subnormals_and_signed_zero() -> TestResult<()>
{
    for format in FORMATS {
        for domain in [AttributeDomain::Vertex, AttributeDomain::Face] {
            for alpha in [false, true] {
                let bytes = fixture(
                    format,
                    domain,
                    ["double", "float64", "double", "float64"],
                    F64_COLORS,
                    alpha,
                );
                let report = import_bytes("color-f64.ply", &bytes)?;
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
                let color = primitive
                    .attribute(AttributeSemanticRef::Color(0), domain)
                    .unwrap();
                let AttributeData::DenseF64 { lanes: 4, values } = color.data() else {
                    panic!("double colors must retain F64 RGBA");
                };
                let mut expected = F64_COLORS;
                if !alpha {
                    for row in &mut expected {
                        row[3] = 1.0;
                    }
                }
                assert_eq!(
                    values
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>(),
                    expected
                        .as_flattened()
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>()
                );
            }
        }
    }
    Ok(())
}

#[test]
fn f32_colors_keep_declared_rounding_and_any_double_component_selects_f64() -> TestResult<()> {
    for format in FORMATS {
        for domain in [AttributeDomain::Vertex, AttributeDomain::Face] {
            for double_lane in [None, Some(0), Some(1), Some(2), Some(3)] {
                let mut scalars = ["float"; 4];
                if let Some(lane) = double_lane {
                    scalars[lane] = "double";
                }
                let report = import_bytes(
                    "color-mixed.ply",
                    &fixture(format, domain, scalars, F64_COLORS, true),
                )?;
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
                let color = primitive
                    .attribute(AttributeSemanticRef::Color(0), domain)
                    .unwrap();
                if let Some(double_lane) = double_lane {
                    let AttributeData::DenseF64 { lanes: 4, values } = color.data() else {
                        panic!("one double channel must select F64");
                    };
                    let expected = F64_COLORS
                        .iter()
                        .flat_map(|row| {
                            row.iter().enumerate().map(|(lane, &value)| {
                                if lane == double_lane {
                                    value
                                } else {
                                    f64::from(value as f32)
                                }
                            })
                        })
                        .map(f64::to_bits)
                        .collect::<Vec<_>>();
                    assert_eq!(
                        values
                            .iter()
                            .map(|value| value.to_bits())
                            .collect::<Vec<_>>(),
                        expected
                    );
                } else {
                    let AttributeData::DenseF32 { lanes: 4, values } = color.data() else {
                        panic!("all-float color must keep F32");
                    };
                    assert_eq!(
                        values
                            .iter()
                            .map(|value| value.to_bits())
                            .collect::<Vec<_>>(),
                        F64_COLORS
                            .as_flattened()
                            .iter()
                            .map(|&value| (value as f32).to_bits())
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn integer_colors_keep_the_normalized_profile_when_sharing_a_double_stream() -> TestResult<()> {
    let integer_rgba = [128.0, 32768.0, f64::from(u32::MAX - 1), 64.0];
    let normalized = [
        (128.0_f64 / 255.0) as f32,
        (32768.0_f64 / 65535.0) as f32,
        (f64::from(u32::MAX - 1) / f64::from(u32::MAX)) as f32,
        (64.0_f64 / 255.0) as f32,
    ];
    for format in FORMATS {
        for domain in [AttributeDomain::Vertex, AttributeDomain::Face] {
            for double_alpha in [false, true] {
                let mut scalars = ["uchar", "ushort", "uint", "uchar"];
                let mut rgba = integer_rgba;
                if double_alpha {
                    scalars[3] = "double";
                    rgba[3] = 0.1;
                }
                let report = import_bytes(
                    "color-integer.ply",
                    &fixture(format, domain, scalars, [rgba; 3], true),
                )?;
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
                let color = primitive
                    .attribute(AttributeSemanticRef::Color(0), domain)
                    .unwrap();
                if double_alpha {
                    let AttributeData::DenseF64 { lanes: 4, values } = color.data() else {
                        panic!("double alpha must select F64");
                    };
                    let expected = [
                        f64::from(normalized[0]),
                        f64::from(normalized[1]),
                        f64::from(normalized[2]),
                        0.1,
                    ];
                    assert_eq!(
                        values
                            .iter()
                            .map(|value| value.to_bits())
                            .collect::<Vec<_>>(),
                        [expected; 3]
                            .as_flattened()
                            .iter()
                            .map(|value| value.to_bits())
                            .collect::<Vec<_>>()
                    );
                } else {
                    let AttributeData::DenseF32 { lanes: 4, values } = color.data() else {
                        panic!("integer-only colors keep normalized F32");
                    };
                    assert_eq!(values, [normalized; 3].as_flattened());
                }
            }
        }
    }
    Ok(())
}
