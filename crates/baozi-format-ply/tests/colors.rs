mod common;

use baozi_core::{AttributeData, AttributeDomain, AttributeSemanticRef};
use common::{TestResult, import_bytes};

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
    let face = domain == AttributeDomain::Face;
    let mut bytes = format!(
        "ply\nformat {format} 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\n"
    ).into_bytes();
    if face {
        bytes.extend_from_slice(b"element face 3\nproperty list uchar uint vertex_indices\n");
    }
    let lanes = if alpha { 4 } else { 3 };
    for (name, scalar) in ["red", "green", "blue", "alpha"]
        .into_iter()
        .zip(scalars)
        .take(lanes)
    {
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
    for color in colors {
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
        for (value, scalar) in color.into_iter().zip(scalars).take(lanes) {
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
                _ => panic!("unsupported color fixture type"),
            }
        }
        if format == "ascii" {
            bytes.push(b'\n');
        }
    }
    bytes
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
