use baozi::import::ImportErrorKind;
use baozi::scene::{
    AttributeDomain, ColorInterpretation, CustomAttributeData, Positions, TexcoordValues,
    TopologyKind,
};
use baozi::{CancellationToken, ImportLimits, ImportMode, Importer};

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
fn skipped_binary_lists_check_count_width_and_item_width() {
    let header = b"ply\nformat binary_big_endian 1.0\nelement camera 1\n\
                   property list char short table\nelement vertex 1\nproperty uchar x\n\
                   property uchar y\nproperty uchar z\nend_header\n";
    let mut bytes = header.to_vec();
    bytes.extend_from_slice(&[1, 0xff, 0x00, 1, 2, 3]);
    let report = baozi::load_bytes("binary.ply", &bytes).unwrap();
    assert_eq!(
        report.scene.meshes[0].primitives[0].positions.get_f32(0),
        [1.0, 2.0, 3.0]
    );
    for count in [0xff, 3] {
        bytes[header.len()] = count;
        assert!(baozi::load_bytes("binary.ply", &bytes).is_err());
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
