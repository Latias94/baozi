mod common;

use baozi_core::{AttributeData, AttributeDomain, AttributeSemanticRef, MaterialAssignment};
use baozi_import::{ImportLossDisposition, ImportLossKind, LossPolicy, ResourceLimits};
use common::{
    TestResult, assert_resource_limit, expected_error, expected_report, import_bytes,
    import_bytes_result, import_bytes_result_with_loss_policy,
};

fn face_fields(format: &str, wide_normals: bool) -> Vec<u8> {
    let scalar = if wide_normals { "double" } else { "float" };
    let mut bytes = format!(
        "ply\nformat {format} 1.0\nelement vertex 4\n\
         property float x\nproperty float y\nproperty float z\nproperty double Temperature\n\
         element face 2\nproperty list uchar uint vertex_indices\n\
         property {scalar} nx\nproperty {scalar} ny\nproperty {scalar} nz\n\
         property uchar red\nproperty uchar green\nproperty uchar blue\nproperty uchar alpha\n\
         property double Temperature\nproperty double temperature\nproperty float sample.ID\n\
         property int material_id\nproperty uint flags\nend_header\n"
    )
    .into_bytes();
    let vertex_values = [16_777_217.0_f64, -0.0, 1e100, -1e-100];
    let face_values = [16_777_217.0_f64, -0.0];
    let signed_values = [7_i32, i32::MIN];
    let unsigned_values = [u32::MAX, 16_777_217];
    let normal_values = if wide_normals {
        [-0.0_f64, 16_777_217.0, 1e100]
    } else {
        [-0.0, 0.0, 2.0]
    };
    if format == "ascii" {
        for value in vertex_values {
            bytes.extend_from_slice(format!("0 0 0 {value}\n").as_bytes());
        }
        for row in 0..2 {
            let indices = if row == 0 { "4 0 1 2 3" } else { "3 0 2 3" };
            bytes.extend_from_slice(
                format!(
                    "{indices} {} {} {} 255 0 128 64 {} {} -0 {} {}\n",
                    normal_values[0],
                    normal_values[1],
                    normal_values[2],
                    face_values[row],
                    [-1e100_f64, 1e-100][row],
                    signed_values[row],
                    unsigned_values[row],
                )
                .as_bytes(),
            );
        }
    } else {
        let little = format == "binary_little_endian";
        for value in vertex_values {
            bytes.extend_from_slice(&[0; 12]);
            bytes.extend_from_slice(&if little {
                value.to_le_bytes()
            } else {
                value.to_be_bytes()
            });
        }
        for row in 0..2 {
            let indices: &[u32] = if row == 0 { &[0, 1, 2, 3] } else { &[0, 2, 3] };
            bytes.push(indices.len() as u8);
            for index in indices {
                bytes.extend_from_slice(&if little {
                    index.to_le_bytes()
                } else {
                    index.to_be_bytes()
                });
            }
            for value in normal_values {
                if wide_normals {
                    bytes.extend_from_slice(&if little {
                        value.to_le_bytes()
                    } else {
                        value.to_be_bytes()
                    });
                } else {
                    bytes.extend_from_slice(&if little {
                        (value as f32).to_le_bytes()
                    } else {
                        (value as f32).to_be_bytes()
                    });
                }
            }
            bytes.extend_from_slice(&[255, 0, 128, 64]);
            for value in [face_values[row], [-1e100_f64, 1e-100][row]] {
                bytes.extend_from_slice(&if little {
                    value.to_le_bytes()
                } else {
                    value.to_be_bytes()
                });
            }
            bytes.extend_from_slice(&if little {
                (-0.0_f32).to_le_bytes()
            } else {
                (-0.0_f32).to_be_bytes()
            });
            bytes.extend_from_slice(&if little {
                signed_values[row].to_le_bytes()
            } else {
                signed_values[row].to_be_bytes()
            });
            bytes.extend_from_slice(&if little {
                unsigned_values[row].to_le_bytes()
            } else {
                unsigned_values[row].to_be_bytes()
            });
        }
    }
    bytes
}

#[test]
fn face_fields_preserve_domains_exact_names_and_scalar_bits_in_all_encodings() -> TestResult<()> {
    for format in ["ascii", "binary_little_endian", "binary_big_endian"] {
        for wide_normals in [false, true] {
            let bytes = face_fields(format, wide_normals);
            let report = import_bytes("face-fields.ply", &bytes)?;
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
            assert_eq!(
                (
                    primitive.vertex_count(),
                    primitive.corner_count(),
                    primitive.face_count()
                ),
                (4, 7, 2)
            );
            assert!(matches!(
                primitive.material_assignment(),
                MaterialAssignment::Unspecified
            ));
            let normal = primitive
                .normals(AttributeDomain::Face)
                .expect("retained Face normal");
            if wide_normals {
                let AttributeData::DenseF64 { lanes: 3, values } = normal.data() else {
                    panic!("Face double normal narrowed");
                };
                assert_eq!(
                    values
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>(),
                    [-0.0_f64, 16_777_217.0, 1e100, -0.0, 16_777_217.0, 1e100].map(f64::to_bits)
                );
            } else {
                let AttributeData::DenseF32 { lanes: 3, values } = normal.data() else {
                    panic!("Face float normal widened");
                };
                assert_eq!(
                    values
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>(),
                    [-0.0_f32, 0.0, 2.0, -0.0, 0.0, 2.0].map(f32::to_bits)
                );
            }
            let color = primitive
                .attribute(AttributeSemanticRef::Color(0), AttributeDomain::Face)
                .unwrap();
            let AttributeData::DenseF32 { lanes: 4, values } = color.data() else {
                panic!("expected Face RGBA");
            };
            let rgba = [
                1.0_f32,
                0.0,
                (128.0_f64 / 255.0) as f32,
                (64.0_f64 / 255.0) as f32,
            ];
            assert_eq!(values, [rgba, rgba].as_flattened());
            for (name, domain, expected) in [
                (
                    "ply:Temperature",
                    AttributeDomain::Vertex,
                    &[16_777_217.0_f64, -0.0, 1e100, -1e-100][..],
                ),
                (
                    "ply:Temperature",
                    AttributeDomain::Face,
                    &[16_777_217.0_f64, -0.0][..],
                ),
                (
                    "ply:temperature",
                    AttributeDomain::Face,
                    &[-1e100_f64, 1e-100][..],
                ),
            ] {
                let attribute = primitive
                    .attribute(AttributeSemanticRef::Custom(name), domain)
                    .expect("exact custom name and domain");
                let AttributeData::DenseF64 { lanes: 1, values } = attribute.data() else {
                    panic!("custom double narrowed");
                };
                assert_eq!(
                    values
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>(),
                    expected
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>()
                );
            }
            let sample = primitive
                .attribute(
                    AttributeSemanticRef::Custom("ply:sample.ID"),
                    AttributeDomain::Face,
                )
                .unwrap();
            let AttributeData::DenseF32 { lanes: 1, values } = sample.data() else {
                panic!("custom float changed width");
            };
            assert_eq!(
                values
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>(),
                [(-0.0_f32).to_bits(); 2]
            );
            for (name, expected) in [
                (
                    "ply:material_id",
                    AttributeData::DenseI32 {
                        lanes: 1,
                        values: &[7, i32::MIN],
                    },
                ),
                (
                    "ply:flags",
                    AttributeData::DenseU32 {
                        lanes: 1,
                        values: &[u32::MAX, 16_777_217],
                    },
                ),
            ] {
                assert_eq!(
                    primitive
                        .attribute(AttributeSemanticRef::Custom(name), AttributeDomain::Face)
                        .unwrap()
                        .data(),
                    expected
                );
            }
        }
    }
    Ok(())
}

#[test]
fn unrepresented_face_lists_require_source_semantic_loss_once_per_schema() -> TestResult<()> {
    for format in ["ascii", "binary_little_endian", "binary_big_endian"] {
        let mut bytes = format!("ply\nformat {format} 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 2\nproperty list uchar uint vertex_indices\nproperty list uchar uchar neighbors\nend_header\n").into_bytes();
        if format == "ascii" {
            bytes.extend_from_slice(b"0 0 0\n0 0 0\n0 0 0\n3 0 1 2 1 7\n3 0 2 1 1 8\n");
        } else {
            bytes.resize(bytes.len() + 36, 0);
            for value in [7, 8] {
                bytes.push(3);
                for index in [0_u32, 1, 2] {
                    bytes.extend_from_slice(&if format == "binary_little_endian" {
                        index.to_le_bytes()
                    } else {
                        index.to_be_bytes()
                    });
                }
                bytes.extend_from_slice(&[1, value]);
            }
        }
        for policy in [
            LossPolicy::preserve_or_fail(),
            LossPolicy::preserve_or_fail().allow(ImportLossKind::FormatRecovery),
        ] {
            let failure = expected_error(import_bytes_result_with_loss_policy(
                "face-neighbors.ply",
                &bytes,
                ResourceLimits::default(),
                policy,
            )?)?;
            assert_eq!(failure.loss_evidence().len(), 1);
            assert_eq!(
                failure.loss_evidence()[0].code().as_str(),
                "ply.face_list_property_ignored"
            );
            assert_eq!(
                failure.loss_evidence()[0].disposition(),
                ImportLossDisposition::RejectedByLossPolicy
            );
            assert_eq!(failure.ledger().committed_scene_publications(), 0);
        }
        let report = expected_report(import_bytes_result_with_loss_policy(
            "face-neighbors.ply",
            &bytes,
            ResourceLimits::default(),
            LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss),
        )?)?;
        assert_eq!(report.loss_evidence().len(), 1);
        assert_eq!(
            report.loss_evidence()[0].disposition(),
            ImportLossDisposition::Applied
        );
        assert_eq!(report.diagnostics().len(), 1);
    }
    Ok(())
}

#[test]
fn face_stream_and_cell_limits_cover_all_domains_before_body_reads() -> TestResult<()> {
    let bytes = face_fields("ascii", true);
    for (limit, resource) in [
        (true, "max_vertex_attribute_streams_per_mesh"),
        (false, "max_total_vertex_attribute_cells"),
    ] {
        let mut limits = ResourceLimits::default();
        if limit {
            limits.max_vertex_attribute_streams_per_mesh = 8;
        } else {
            limits.max_total_vertex_attribute_cells = 21;
        }
        let failure = expected_error(import_bytes_result("face-limits.ply", &bytes, limits)?)?;
        assert_resource_limit(&failure, resource);
        assert_eq!(failure.ledger().committed_scene_publications(), 0);
        assert_eq!(failure.ledger().current_live_bytes(), 0);
    }
    Ok(())
}
