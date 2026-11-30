use baozi::formats::ply::PlyOptions;
use baozi::import::ImportErrorKind;
use baozi::scene::{
    AttributeDomain, ColorInterpretation, CustomAttributeData, MetadataValue, Positions,
    TexcoordValues, TopologyKind,
};
use baozi::{CancellationToken, ImportLimits, ImportMode, Importer};

const POINT_DECLARATION: &str =
    "element vertex 1\nproperty uchar x\nproperty uchar y\nproperty uchar z\n";

#[test]
fn header_metadata_preserves_utf8_without_loosening_ascii_syntax() {
    let comment = format!(" {}资产", "x".repeat(4094));
    let input = format!(
        "ply\nformat ascii 1.0\ncomment {comment}\nobj_info\t模型 🫖\n\
         {POINT_DECLARATION}end_header\n1 2 3\n"
    );
    let mut invalid_utf8 = input.as_bytes().to_vec();
    invalid_utf8[input.find("资产").unwrap()] = 0xff;
    let unicode_property = input.replacen("uchar x", "uchar 坐标", 1);
    let unicode_body = input.replacen("1 2 3", "1 2 三", 1);

    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let importer = Importer::default().with_mode(mode);
        let report = importer.read_bytes("point.ply", input.as_bytes()).unwrap();
        let metadata = &report.scene.meshes[0].metadata;
        assert_eq!(
            metadata["ply:comments"],
            MetadataValue::Array(vec![MetadataValue::String(comment.clone())])
        );
        assert_eq!(
            metadata["ply:obj_info"],
            MetadataValue::Array(vec![MetadataValue::String("模型 🫖".into())])
        );
        assert!(report.diagnostics.is_empty());
        for invalid in [
            invalid_utf8.as_slice(),
            unicode_property.as_bytes(),
            unicode_body.as_bytes(),
        ] {
            let error = importer.read_bytes("point.ply", invalid).unwrap_err();
            assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        }
    }
}

#[test]
fn lenient_recovers_bom_and_bare_cr_with_source_locations() {
    let bom = format!("\u{feff}ply\nformat ascii 1.0\n{POINT_DECLARATION}end_header\n1 2 3\n");
    let mixed = format!("ply\rformat ascii 1.0\r\n{POINT_DECLARATION}end_header\n1 2 3\r");
    let body_cr = format!("ply\nformat ascii 1.0\n{POINT_DECLARATION}end_header\n1 2 3\r");
    let strict = Importer::default().with_mode(ImportMode::Strict);
    for (input, code, span, line) in [
        (&bom, "ply.bom", 0..3, 1),
        (&mixed, "ply.bare_cr", 3..4, 1),
        (&body_cr, "ply.bare_cr", body_cr.len() - 1..body_cr.len(), 8),
    ] {
        let error = strict.read_bytes("point", input.as_bytes()).unwrap_err();
        let ImportErrorKind::InvalidData {
            location: Some(location),
            ..
        } = error.kind()
        else {
            panic!("expected a located PLY error, got {error}");
        };
        assert_eq!(location.byte_span.as_ref().unwrap(), &span);
        assert_eq!(location.line, Some(line));
        let report = baozi::load_bytes("point", input.as_bytes()).unwrap();
        assert_eq!(
            report.scene.meshes[0].primitives[0].positions.get_f32(0),
            [1.0, 2.0, 3.0]
        );
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, code);
        let location = report.diagnostics[0].location.as_ref().unwrap();
        assert_eq!(location.byte_span.as_ref().unwrap(), &span);
        assert_eq!(location.line, Some(line));
    }

    let binary_header =
        format!("\u{feff}ply\nformat binary_big_endian 1.0\n{POINT_DECLARATION}end_header\n")
            .replace('\n', "\r")
            .into_bytes();
    for &first in b"\r\n" {
        let binary = [binary_header.as_slice(), &[first, 2, 3]].concat();
        let report = baozi::load_bytes("point", &binary).unwrap();
        assert_eq!(
            report.scene.meshes[0].primitives[0].positions.get_f32(0),
            [f32::from(first), 2.0, 3.0]
        );
        assert_eq!(
            report
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code)
                .collect::<Vec<_>>(),
            ["ply.bom", "ply.bare_cr"]
        );
    }
}

#[test]
fn binary_header_keeps_body_bytes_and_scalar_widths() {
    for (encoding, byte_order) in [("binary_little_endian", 0), ("binary_big_endian", 1)] {
        for newline in ["\n", "\r\n"] {
            for first in [b'\t', b'\n', b'\r', b' ', 0, 255] {
                let mut bytes = format!(
                    "ply\nformat {encoding} 1.0\nelement vertex 1\nproperty uchar z\nproperty double x\nproperty float y\nproperty short sample.ID\nend_header \t\n"
                )
                .replace('\n', newline)
                .into_bytes();
                let x = 1.0e100_f64;
                let y = -0.0_f32;
                let id = -123_i16;
                bytes.push(first);
                bytes.extend_from_slice(&[x.to_le_bytes(), x.to_be_bytes()][byte_order]);
                bytes.extend_from_slice(&[y.to_le_bytes(), y.to_be_bytes()][byte_order]);
                bytes.extend_from_slice(&[id.to_le_bytes(), id.to_be_bytes()][byte_order]);
                let report = baozi::load_bytes("unknown.ext", &bytes).unwrap();
                let primitive = &report.scene.meshes[0].primitives[0];
                assert_eq!(primitive.topology, TopologyKind::Points);
                let position = primitive.positions.as_f64().unwrap()[0];
                assert_eq!(
                    position.map(f64::to_bits),
                    [x, f64::from(y), f64::from(first)].map(f64::to_bits)
                );
                assert_eq!(primitive.custom_attributes[0].name, "sample.ID");
                assert_eq!(
                    primitive.custom_attributes[0].data,
                    CustomAttributeData::I32(vec![i32::from(id)])
                );
            }
        }
    }
}

#[test]
fn trailing_data_is_rejected_or_reported_after_declared_records() {
    let ascii =
        format!("ply\nformat ascii 1.0\n{POINT_DECLARATION}end_header\n1 2 3\n").into_bytes();
    let mut binary =
        format!("ply\nformat binary_little_endian 1.0\n{POINT_DECLARATION}end_header\n")
            .into_bytes();
    binary.extend_from_slice(&[1, 2, 3]);
    let strict = Importer::default().with_mode(ImportMode::Strict);
    for (prefix, trailing, line) in [
        (ascii.as_slice(), &b"4 5 6\n"[..], Some(9)),
        (ascii.as_slice(), &b" \t\n"[..], Some(9)),
        (binary.as_slice(), &b"\0\n"[..], None),
    ] {
        assert!(strict.read_bytes("point.ply", prefix).is_ok());
        let input = [prefix, trailing].concat();
        let error = strict.read_bytes("point.ply", &input).unwrap_err();
        let ImportErrorKind::InvalidData {
            location: Some(location),
            ..
        } = error.kind()
        else {
            panic!("expected a located PLY error, got {error}");
        };
        let span = prefix.len()..input.len();
        assert_eq!(location.byte_span.as_ref().unwrap(), &span);
        assert_eq!(location.line, line);
        let report = baozi::load_bytes("point.ply", &input).unwrap();
        assert_eq!(
            report.scene.meshes[0].primitives[0].positions.get_f32(0),
            [1.0, 2.0, 3.0]
        );
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "ply.trailing_data");
        let location = report.diagnostics[0].location.as_ref().unwrap();
        assert_eq!(location.byte_span.as_ref().unwrap(), &span);
        assert_eq!(location.line, line);
    }
}

#[test]
fn lenient_skips_blank_ascii_lines_without_counting_them_as_data() {
    let declaration = POINT_DECLARATION.replace("vertex 1", "vertex 2");
    let prefix = format!("ply\nformat ascii 1.0\n{declaration}end_header\n \t\n1 2 3\n\n");
    let input = format!("{prefix}4 5 6");
    let strict = Importer::default().with_mode(ImportMode::Strict);
    assert!(strict.read_bytes("point.ply", input.as_bytes()).is_err());
    let report = baozi::load_bytes("point.ply", input.as_bytes()).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(
        report.scene.meshes[0].primitives[0].positions.as_f32(),
        Some(&[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]][..])
    );
    assert!(baozi::load_bytes("point.ply", prefix.as_bytes()).is_err());

    let empty_records = format!(
        "ply\nformat ascii 1.0\nelement metadata 2\n{POINT_DECLARATION}end_header\n\n\n1 2 3\n"
    );
    let report = baozi::load_bytes("point.ply", empty_records.as_bytes()).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "ply.element_ignored");
}

#[test]
fn polygon_retains_vertex_and_corner_uvs_and_face_scalars() {
    let header = "ply\nformat ascii 1.0\nelement vertex 4\n\
                  property float32 x\nproperty float32 y\nproperty float32 z\n\
                  property float nx\nproperty float ny\nproperty float nz\n\
                  property float t\nproperty float v\nproperty float u\n\
                  property uchar red\nproperty ushort green\nproperty uchar blue\n\
                  element face 2\nproperty list uchar double texcoord\nproperty int material_id\n\
                  property list ushort uint vertex_indices\nend_header\n";
    let vertices = "0 0 0 0 0 1 99 0 0 255 32768 0\n1 0 0 0 0 1 99 0 1 0 0 255\n\
                    1 1 0 0 0 1 99 1 1 0 0 0\n0 1 0 0 0 1 99 1 0 0 0 0\n";
    let faces = "8 0 0 1 0 1 1 0 1 7 4 0 1 2 3\n6 2 2 1 1 0 1 -9 3 0 2 3\n";
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let input = format!("{header}{vertices}{faces}");
    let report = importer.read_bytes("seams.ply", input.as_bytes()).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert!(matches!(primitive.positions, Positions::F32(_)));
    assert_eq!(primitive.topology, TopologyKind::Polygons);
    assert_eq!(primitive.polygon_face_sizes.as_deref(), Some(&[4, 3][..]));
    assert_eq!(
        primitive.indices.as_deref(),
        Some(&[0, 1, 2, 3, 0, 2, 3][..])
    );
    assert_eq!(
        primitive.normals.as_ref().unwrap().values,
        vec![[0.0, 0.0, 1.0]; 4]
    );
    assert_eq!(
        primitive.colors[0].color_space,
        ColorInterpretation::SrgbColor
    );
    assert_eq!(
        primitive.colors[0].values[0],
        [1.0, (32768.0_f64 / 65535.0) as f32, 0.0, 1.0]
    );
    assert_eq!(primitive.texcoords[0].domain, AttributeDomain::Vertex);
    assert_eq!(primitive.texcoords[1].domain, AttributeDomain::Corner);
    assert_eq!(
        primitive.texcoords[0].values,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])
    );
    let TexcoordValues::Vec2(corner) = &primitive.texcoords[1].values else {
        panic!("expected UV pairs")
    };
    assert_eq!(corner[0], [0.0, 0.0]);
    assert_eq!(corner[4], [2.0, 2.0]);
    assert_eq!(primitive.custom_attributes[0].name, "t");
    assert_eq!(primitive.custom_attributes[1].name, "material_id");
    assert_eq!(primitive.custom_attributes[1].domain, AttributeDomain::Face);
    assert_eq!(
        primitive.custom_attributes[1].data,
        CustomAttributeData::I32(vec![7, -9])
    );
    assert!(primitive.material.is_none());

    let mismatch = input.replacen("8 0 0 1 0 1 1 0 1 7", "6 0 0 1 0 1 1 7", 1);
    let error = importer
        .read_bytes("seams.ply", mismatch.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("face.texcoord"));
}

#[test]
fn points_do_not_consume_the_explicit_index_budget() {
    let header = "ply\nformat ascii 1.0\nelement vertex 3\n\
                  property uchar x\nproperty uchar y\nproperty uchar z\n";
    let vertices = "end_header\n0 0 0\n1 0 0\n0 1 0\n";
    let points = format!("{header}{vertices}");
    let faces = format!(
        "{header}element face 1\nproperty list uchar uchar vertex_indices\n{vertices}3 0 1 2\n"
    );
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let importer = Importer::default()
            .with_mode(mode)
            .with_limits(ImportLimits {
                max_vertices: 100,
                max_indices: 0,
                ..Default::default()
            });
        let report = importer
            .read_bytes("points.ply", points.as_bytes())
            .unwrap();
        let primitive = &report.scene.meshes[0].primitives[0];
        assert_eq!(primitive.topology, TopologyKind::Points);
        assert_eq!(primitive.positions.len(), 3);
        assert!(primitive.indices.is_none());
        let error = importer
            .read_bytes("faces.ply", faces.as_bytes())
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "indices",
                maximum: 0,
                ..
            }
        ));
    }
}

#[test]
fn lenient_drops_two_vertex_faces_without_spending_the_kept_face_index_budget() {
    let header = "ply\nformat ascii 1.0\nelement vertex 3\nproperty uchar x\n\
                  property uchar y\nproperty uchar z\nelement face 2\nproperty int id\n";
    let index_list = "property list uchar uchar vertex_indices\n";
    let uv_list = "property list uchar float texcoord\n";
    let vertices = "end_header\n0 0 0\n1 0 0\n0 1 0\n";
    let strict = Importer::default().with_mode(ImportMode::Strict);
    let lenient = Importer::default().with_limits(ImportLimits {
        max_indices: 3,
        ..Default::default()
    });
    for (first, second, dropped, retained) in [
        (
            index_list,
            uv_list,
            "99 2 0 1 4 0 0 1 0",
            "7 3 0 1 2 6 0 0 1 0 0 1",
        ),
        (
            uv_list,
            index_list,
            "99 4 0 0 1 0 2 0 1",
            "7 6 0 0 1 0 0 1 3 0 1 2",
        ),
    ] {
        let input = format!("{header}{first}{second}{vertices}{dropped}\n{retained}\n");
        assert!(strict.read_bytes("faces.ply", input.as_bytes()).is_err());
        let report = lenient.read_bytes("faces.ply", input.as_bytes()).unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "ply.degenerate_face");
        assert_eq!(
            report.diagnostics[0].location.as_ref().unwrap().line,
            Some(15)
        );
        let primitive = &report.scene.meshes[0].primitives[0];
        assert_eq!(primitive.topology, TopologyKind::Triangles);
        assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
        assert_eq!(
            primitive.texcoords[0].values,
            TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]])
        );
        assert_eq!(
            primitive.custom_attributes[0].data,
            CustomAttributeData::I32(vec![7])
        );
        report.scene.validate().unwrap();
    }
}

#[test]
fn two_vertex_binary_faces_are_skipped_but_bad_indices_still_fail() {
    let header = b"ply\nformat binary_little_endian 1.0\nelement vertex 2\n\
                   property uchar x\nproperty uchar y\nproperty uchar z\nelement face 1\n\
                   property list uchar uchar vertex_indices\nend_header\n";
    let mut input = header.to_vec();
    input.extend_from_slice(&[0, 0, 0, 1, 0, 0, 2, 0, 1]);
    let report = baozi::load_bytes("edge.ply", &input).unwrap();
    assert_eq!(
        report.scene.meshes[0].primitives[0].topology,
        TopologyKind::Points
    );
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "ply.degenerate_face");
    assert_eq!(
        report.diagnostics[0].location.as_ref().unwrap().byte_span,
        Some(header.len() + 6..header.len() + 7)
    );
    assert!(baozi::load_bytes("edge.ply", &input[..input.len() - 1]).is_err());
    let last = input.last_mut().unwrap();
    *last = 2;
    assert!(baozi::load_bytes("edge.ply", &input).is_err());
}

#[test]
fn only_multiple_components_trigger_partial_channel_diagnostics() {
    for property in ["t", "r", "a", "u", "v"] {
        let input = format!(
            "ply\nformat ascii 1.0\n{POINT_DECLARATION}property uchar {property}\n\
             end_header\n1 2 3 42\n"
        );
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            let report = Importer::default()
                .with_mode(mode)
                .read_bytes("point.ply", input.as_bytes())
                .unwrap();
            let primitive = &report.scene.meshes[0].primitives[0];
            assert!(report.diagnostics.is_empty(), "{mode:?}: {property}");
            assert!(primitive.texcoords.is_empty());
            assert!(primitive.colors.is_empty());
            assert_eq!(primitive.custom_attributes.len(), 1);
            assert_eq!(primitive.custom_attributes[0].name, property);
            assert_eq!(
                primitive.custom_attributes[0].data,
                CustomAttributeData::U32(vec![42])
            );
        }
    }

    let input = format!(
        "ply\nformat ascii 1.0\n{POINT_DECLARATION}property float nx\nproperty float nz\n\
         property uchar r\nproperty uchar a\nend_header\n1 2 3 0 1 9 42\n"
    );
    let error = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("point.ply", input.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("incomplete PLY normals"));
    let report = baozi::load_bytes("point.ply", input.as_bytes()).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert!(primitive.normals.is_none());
    assert!(primitive.colors.is_empty());
    assert_eq!(
        primitive
            .custom_attributes
            .iter()
            .map(|attribute| attribute.name.as_str())
            .collect::<Vec<_>>(),
        ["nx", "nz", "r", "a"]
    );
    assert_eq!(report.diagnostics.len(), 2);
    assert!(
        report
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code == "ply.partial_channel")
    );
}

#[test]
fn color_aliases_use_the_first_complete_group_without_borrowing_alpha() {
    let input = format!(
        "ply\nformat ascii 1.0\n{POINT_DECLARATION}property uchar r\nproperty uchar g\n\
         property uchar b\nproperty uchar a\nproperty uchar red\nproperty uchar green\n\
         property uchar blue\nend_header\n1 2 3 0 255 0 128 255 0 0\n"
    );
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = Importer::default()
            .with_mode(mode)
            .read_bytes("colors.ply", input.as_bytes())
            .unwrap();
        let primitive = &report.scene.meshes[0].primitives[0];
        assert_eq!(primitive.colors[0].values, [[1.0, 0.0, 0.0, 1.0]]);
        assert_eq!(
            primitive
                .custom_attributes
                .iter()
                .map(|attribute| attribute.name.as_str())
                .collect::<Vec<_>>(),
            ["r", "g", "b", "a"]
        );
        assert!(report.diagnostics.is_empty());
    }
}

#[test]
fn unpaired_texcoord_aliases_stay_custom_fields() {
    assert_unpaired_aliases_are_custom_fields("u", "t");
}

#[test]
fn unpaired_color_aliases_stay_custom_fields() {
    assert_unpaired_aliases_are_custom_fields("red", "a");
}

fn assert_unpaired_aliases_are_custom_fields(first: &str, second: &str) {
    let input = format!(
        "ply\nformat ascii 1.0\n{POINT_DECLARATION}property uchar {first}\n\
         property uchar {second}\nend_header\n1 2 3 21 42\n"
    );
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = Importer::default()
            .with_mode(mode)
            .read_bytes("point.ply", input.as_bytes())
            .unwrap_or_else(|error| panic!("{first}+{second} in {mode:?}: {error}"));
        let primitive = &report.scene.meshes[0].primitives[0];
        assert!(primitive.texcoords.is_empty(), "{first}+{second}");
        assert!(primitive.colors.is_empty());
        assert_eq!(primitive.custom_attributes.len(), 2);
        for (attribute, (name, value)) in primitive
            .custom_attributes
            .iter()
            .zip([(first, 21), (second, 42)])
        {
            assert_eq!(attribute.name, name);
            assert_eq!(attribute.data, CustomAttributeData::U32(vec![value]));
        }
        assert!(report.diagnostics.is_empty());
    }
}

#[test]
fn diffuse_color_aliases_produce_rgba_channels_in_both_modes() {
    let input = format!(
        "ply\nformat ascii 1.0\n{POINT_DECLARATION}property uchar diffuse_red\n\
         property uchar diffuse_green\nproperty uchar diffuse_blue\nproperty uchar diffuse_alpha\n\
         end_header\n1 2 3 255 64 0 128\n"
    );
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = Importer::default()
            .with_mode(mode)
            .read_bytes("colors.ply", input.as_bytes())
            .unwrap();
        let primitive = &report.scene.meshes[0].primitives[0];
        assert!(report.diagnostics.is_empty());
        assert!(primitive.custom_attributes.is_empty());
        assert_eq!(primitive.colors.len(), 1);
        assert_eq!(primitive.colors[0].domain, AttributeDomain::Vertex);
        assert_eq!(
            primitive.colors[0].color_space,
            ColorInterpretation::SrgbColor
        );
        assert_eq!(
            primitive.colors[0].values,
            [[1.0, 64.0 / 255.0, 0.0, 128.0 / 255.0]]
        );
    }
}

#[test]
fn lenient_normalizes_signed_color_components_by_their_declared_width() {
    let input = format!(
        "ply\nformat ascii 1.0\n{POINT_DECLARATION}property char red\nproperty short green\n\
         property int blue\nproperty char alpha\nend_header\n1 2 3 -128 32767 0 0\n"
    );
    let strict = Importer::default().with_mode(ImportMode::Strict);
    assert!(strict.read_bytes("colors.ply", input.as_bytes()).is_err());
    let report = baozi::load_bytes("colors.ply", input.as_bytes()).unwrap();
    let color = &report.scene.meshes[0].primitives[0].colors[0];
    assert_eq!(color.color_space, ColorInterpretation::SrgbColor);
    assert_eq!(color.values, [[0.0, 1.0, 0.5, 128.0 / 255.0]]);
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "ply.signed_color");
}

#[test]
fn lenient_clamps_finite_float_colors_but_rejects_non_finite_values() {
    let declaration = POINT_DECLARATION.replace("vertex 1", "vertex 2");
    let header = format!(
        "ply\nformat ascii 1.0\n{declaration}property float red\nproperty double green\n\
         property float blue\nproperty float alpha\nend_header\n"
    );
    let input = format!("{header}1 2 3 -0.125 1.25 0.25 1\n4 5 6 1.25 -0.125 0.75 -0.5\n");
    let strict = Importer::default().with_mode(ImportMode::Strict);
    assert!(strict.read_bytes("colors.ply", input.as_bytes()).is_err());
    let in_range = format!("{header}1 2 3 0 1 0.25 1\n4 5 6 1 0 0.75 0\n");
    assert!(strict.read_bytes("colors.ply", in_range.as_bytes()).is_ok());
    let report = baozi::load_bytes("colors.ply", input.as_bytes()).unwrap();
    let color = &report.scene.meshes[0].primitives[0].colors[0];
    assert_eq!(color.color_space, ColorInterpretation::LinearColor);
    assert_eq!(color.values, [[0.0, 1.0, 0.25, 1.0], [1.0, 0.0, 0.75, 0.0]]);
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "ply.color_clamped");
    for token in ["NaN", "inf", "-inf"] {
        let malformed = input.replacen("-0.125", token, 1);
        assert!(baozi::load_bytes("colors.ply", malformed.as_bytes()).is_err());
    }
}

#[test]
fn lenient_validates_skipped_ascii_rows_and_strict_rejects_the_declaration() {
    let header = "ply\nformat ascii 1.0\nelement camera 1\nproperty uchar flags\n\
                  property list char short data\nelement vertex 1\nproperty float x\n\
                  property float y\nproperty float z\nend_header\n";
    let input = format!("{header}255 1 -32768\n1 2 3\n");
    let report = baozi::load_bytes("camera.ply", input.as_bytes()).unwrap();
    assert_eq!(
        report.scene.meshes[0].primitives[0].positions.get_f32(0),
        [1.0, 2.0, 3.0]
    );
    assert_eq!(report.diagnostics.len(), 1);
    let location = report.diagnostics[0].location.as_ref().unwrap();
    assert_eq!(location.line, Some(3));
    assert_eq!(location.path.as_ref().unwrap().as_str(), "camera.ply");
    assert!(
        Importer::default()
            .with_mode(ImportMode::Strict)
            .read_bytes("camera.ply", input.as_bytes())
            .is_err()
    );

    for bad_row in [
        "256 1 -32768",
        "255 1 -32769",
        "255 -1",
        "255 128 0",
        "255 2 0",
        "255 0 4",
    ] {
        let input = format!("{header}{bad_row}\n1 2 3\n");
        assert!(
            baozi::load_bytes("camera.ply", input.as_bytes()).is_err(),
            "{bad_row}"
        );
    }
}

#[test]
fn strict_can_skip_declared_extra_elements_and_list_properties() {
    let vertices = POINT_DECLARATION.replace("vertex 1", "vertex 2");
    let header = format!(
        "ply\nformat ascii 1.0\nelement edge 1\nproperty uchar vertex1\nproperty uchar vertex2\n\
         {vertices}property uchar confidence\nproperty list uchar short samples\nend_header\n"
    );
    let input = format!("{header}0 1\n1 2 3 42 1 -32768\n4 5 6 43 0\n");
    let path = "edge.ply";
    let strict = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(PlyOptions {
            allow_unknown_elements: true,
            ..Default::default()
        });
    let error = strict.read_bytes(path, input.as_bytes()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unsupported PLY list vertex.samples")
    );

    let strict = strict.with_option(PlyOptions {
        allow_unknown_elements: true,
        allow_unknown_list_properties: true,
    });
    let report = strict.read_bytes(path, input.as_bytes()).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.positions.as_f32().unwrap(),
        [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]
    );
    let [confidence] = primitive.custom_attributes.as_slice() else {
        panic!("expected the custom confidence scalar");
    };
    assert_eq!(confidence.name, "confidence");
    assert_eq!(confidence.data, CustomAttributeData::U32(vec![42, 43]));
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.code, diagnostic.location.as_ref().unwrap().line))
            .collect::<Vec<_>>(),
        [
            ("ply.element_ignored", Some(3)),
            ("ply.list_ignored", Some(11))
        ]
    );

    for (malformed, message, line) in [
        (
            input.replacen("0 1\n", "0 256\n", 1),
            "invalid PLY scalar",
            13,
        ),
        (input.replace("-32768", "-32769"), "invalid PLY scalar", 14),
        (
            format!("{input}\n"),
            "trailing data after declared PLY elements",
            16,
        ),
    ] {
        let error = strict.read_bytes(path, malformed.as_bytes()).unwrap_err();
        let ImportErrorKind::InvalidData {
            message: actual,
            location: Some(location),
        } = error.kind()
        else {
            panic!("expected a located PLY error, got {error}");
        };
        assert_eq!(actual, message);
        assert_eq!(location.line, Some(line));
    }
}

#[test]
fn skipped_binary_lists_check_count_width_and_item_width() {
    let header = b"ply\nformat binary_big_endian 1.0\nelement camera 1\n\
                   property list char short table\nelement vertex 1\nproperty uchar x\n\
                   property uchar y\nproperty uchar z\nend_header\n";
    let strict = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_option(PlyOptions {
            allow_unknown_elements: true,
            ..Default::default()
        });
    for importer in [Importer::default(), strict] {
        let mut bytes = [header.as_slice(), &[1, 0xff, 0x00, 1, 2, 3]].concat();
        let report = importer.read_bytes("binary.ply", &bytes).unwrap();
        assert_eq!(
            report.scene.meshes[0].primitives[0].positions.get_f32(0),
            [1.0, 2.0, 3.0]
        );
        for count in [0xff, 3] {
            bytes[header.len()] = count;
            assert!(importer.read_bytes("binary.ply", &bytes).is_err());
        }
    }
    let impossible = format!(
        "ply\nformat binary_little_endian 1.0\nelement camera {}\nproperty double value\nelement vertex 0\nproperty float x\nproperty float y\nproperty float z\nend_header\n",
        usize::MAX
    );
    assert!(baozi::load_bytes("binary.ply", impossible.as_bytes()).is_err());
}

const STRIPS: &[u8] = b"ply\nformat ascii 1.0\nelement vertex 5\nproperty float x\n\
    property float y\nproperty float z\nproperty uint id\nelement face 1\n\
    property list uchar int vertex_indices\nelement tristrips 1\nproperty uchar quality\n\
    property list ushort int vertex_index\nend_header\n0 0 0 10\n1 0 0 11\n0 1 0 12\n\
    1 1 0 13\n0 2 0 14\n3 0 2 4\n7 8 0 1 2 3 -1 3 1 4\n";

#[test]
fn strip_restarts_preserve_winding_and_repeat_source_face_data() {
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("strips.ply", STRIPS)
        .unwrap();
    let primitives = &report.scene.meshes[0].primitives;
    assert_eq!(primitives.len(), 2);
    assert_eq!(primitives[0].indices.as_deref(), Some(&[0, 2, 4][..]));
    let strip = &primitives[1];
    assert_eq!(strip.topology, TopologyKind::Triangles);
    assert_eq!(
        strip.indices.as_deref(),
        Some(&[0, 1, 2, 2, 1, 3, 3, 1, 4][..])
    );
    assert_eq!(strip.positions, primitives[0].positions);
    assert_eq!(
        strip.custom_attributes[0],
        primitives[0].custom_attributes[0]
    );
    assert_eq!(strip.custom_attributes[1].domain, AttributeDomain::Face);
    assert_eq!(
        strip.custom_attributes[1].data,
        CustomAttributeData::U32(vec![7; 3])
    );

    let error = Importer::default()
        .with_limits(ImportLimits {
            max_indices: 11,
            ..Default::default()
        })
        .read_bytes("strips.ply", STRIPS)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "indices",
            ..
        }
    ));
}

#[test]
fn cancellation_at_payload_boundary_stops_without_a_scene() {
    let cancellation = CancellationToken::default();
    let cancel = cancellation.clone();
    let importer = Importer::default()
        .with_cancellation(cancellation)
        .with_progress(move |event| {
            if event.stage == "ply-body" {
                cancel.cancel();
            }
        });
    let error = importer.read_bytes("strips.ply", STRIPS).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}
