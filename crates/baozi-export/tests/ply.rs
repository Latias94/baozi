use baozi_core::{
    Aabb, AttributeDomain, AuthoredTransform, ColorChannel, ColorInterpretation, CustomAttribute,
    CustomAttributeData, LogicalMesh, Mat4, Material, MaterialId, MeshId, MeshInstance,
    MeshInstanceId, Node, NodeId, Positions, Primitive, Scene, TexcoordChannel, TexcoordValues,
    TopologyKind, TypedAttribute, Vec3,
};
use baozi_export::formats::ply::PlyEncoding;
use baozi_export::{CancellationToken, ExportErrorKind, ExportMode, Exporter};
use std::sync::{Arc, Mutex};

fn mesh(primitive: Primitive) -> LogicalMesh {
    LogicalMesh::new(vec![primitive])
}

fn scene(primitive: Primitive) -> Scene {
    Scene {
        meshes: vec![mesh(primitive)],
        ..Default::default()
    }
}

fn uv(domain: AttributeDomain, values: Vec<[f32; 2]>) -> TexcoordChannel {
    TexcoordChannel {
        name: None,
        domain,
        values: TexcoordValues::Vec2(values),
    }
}

fn custom(name: &str, domain: AttributeDomain, data: CustomAttributeData) -> CustomAttribute {
    CustomAttribute {
        name: name.into(),
        domain,
        data,
        lanes: 1,
    }
}

fn split(bytes: &[u8]) -> (&str, &[u8]) {
    let marker = b"end_header\n";
    let start = bytes
        .windows(marker.len())
        .position(|window| window == marker)
        .unwrap()
        + marker.len();
    (
        std::str::from_utf8(&bytes[..start]).unwrap(),
        &bytes[start..],
    )
}

#[test]
fn zero_diagnostic_budget_still_reports_loss() {
    let mut scene = scene(Primitive::new(
        TopologyKind::Points,
        vec![[0.0_f32; 3]].into(),
    ));
    scene.add_material(Material::default());
    let (_, report) = Exporter::default()
        .with_max_diagnostics(0)
        .export_to_bytes("material.ply", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert!(report.loss_occurred());
    assert!(report.diagnostics_truncated());
    assert!(report.has_losses());
    assert!(!report.is_lossless());
}

#[test]
fn encode_progress_is_throttled_and_cancellation_stops_before_publication() {
    let scene = scene(Primitive::new(
        TopologyKind::Points,
        vec![[0.0_f32; 3]; 65_536].into(),
    ));
    for cancel in [false, true] {
        let entries = Arc::new(Mutex::new(Vec::new()));
        let events = entries.clone();
        let token = CancellationToken::new();
        let exporter = Exporter::default()
            .with_cancellation(token.clone())
            .with_progress(move |event| {
                events
                    .lock()
                    .unwrap()
                    .push((event.stage.to_owned(), event.fraction));
                if cancel
                    && event.stage == "encode"
                    && event.fraction.is_some_and(|value| value < 1.0)
                {
                    token.cancel();
                }
            });
        let mut published = false;
        let result = exporter.export_to_sink("points.ply", &scene, |_: &str, bytes: &[u8]| {
            assert!(bytes.len() > 750_000);
            published = true;
            Ok(())
        });
        let events = entries.lock().unwrap();
        assert_eq!(events[0], ("validate".into(), Some(0.0)));
        assert_eq!(events[1], ("encode".into(), None));
        let fractions: Vec<_> = events
            .iter()
            .filter(|(stage, _)| stage == "encode")
            .filter_map(|(_, value)| *value)
            .collect();
        assert_eq!(fractions.first(), Some(&0.0625));
        if cancel {
            assert!(matches!(
                result.unwrap_err().kind(),
                ExportErrorKind::Cancelled
            ));
            assert!(!published);
            assert_eq!(events.len(), 3);
        } else {
            result.unwrap();
            assert!(published);
            assert_eq!(fractions.len(), 16);
            assert!(fractions.windows(2).all(|pair| pair[0] < pair[1]));
            assert_eq!(fractions.last(), Some(&1.0));
            assert_eq!(
                &events[events.len() - 2..],
                &[("publish".into(), None), ("complete".into(), Some(1.0))]
            );
        }
    }
}

#[test]
fn f64_coordinates_round_trip_through_binary_and_ascii_scalars() {
    let point = [16_777_217.0_f64, 1.0_f64.next_up(), -0.0_f64];
    let scene = scene(Primitive::new(
        TopologyKind::Points,
        Positions::F64(vec![point]),
    ));
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let (binary, report) = exporter.export_to_bytes("precision.ply", &scene).unwrap();
    assert_eq!(report.format.id, "ply");
    assert!(report.diagnostics.is_empty());
    assert!(report.written_sidecars.is_empty());
    let declarations =
        "element vertex 1\nproperty double x\nproperty double y\nproperty double z\nend_header\n";
    let (header, payload) = split(&binary);
    assert_eq!(
        header,
        format!("ply\nformat binary_little_endian 1.0\n{declarations}")
    );
    assert_eq!(
        payload,
        point
            .into_iter()
            .flat_map(f64::to_le_bytes)
            .collect::<Vec<_>>()
    );

    let (ascii, _) = exporter
        .with_option(PlyEncoding::Ascii)
        .export_to_bytes("precision.ply", &scene)
        .unwrap();
    let (header, payload) = split(&ascii);
    assert_eq!(header, format!("ply\nformat ascii 1.0\n{declarations}"));
    let actual: Vec<_> = std::str::from_utf8(payload)
        .unwrap()
        .split_ascii_whitespace()
        .map(|value| value.parse::<f64>().unwrap().to_bits())
        .collect();
    assert_eq!(actual, point.map(f64::to_bits));
}

#[test]
fn ascii_mixed_faces_keep_vertex_and_face_properties() {
    use AttributeDomain::{Corner, Face, Vertex};

    let mut primitive = Primitive::new(
        TopologyKind::Polygons,
        Positions::F32(vec![
            [0.0_f32, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]),
    );
    primitive.indices = Some(vec![0, 1, 2, 3, 0, 2, 3]);
    primitive.polygon_face_sizes = Some(vec![4, 3]);
    primitive.normals = Some(TypedAttribute {
        domain: Vertex,
        values: vec![[0.0, 0.0, 2.0]; 4],
    });
    primitive.texcoords = vec![
        uv(Vertex, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
        uv(
            Corner,
            vec![
                [0.0, 0.0],
                [1.0, 0.0],
                [1.0, 1.0],
                [0.0, 1.0],
                [2.0, 2.0],
                [1.0, 1.0],
                [0.0, 1.0],
            ],
        ),
    ];
    primitive.colors = vec![
        ColorChannel {
            name: None,
            domain: Vertex,
            color_space: ColorInterpretation::SrgbColor,
            values: vec![[1.0, 128.0 / 255.0, 0.0, 64.0 / 255.0]; 4],
        },
        ColorChannel {
            name: None,
            domain: Face,
            color_space: ColorInterpretation::LinearColor,
            values: vec![[0.25, 0.5, 0.75, 1.0], [1.0, 0.0, 0.5, 0.25]],
        },
    ];
    primitive.custom_attributes = vec![
        custom(
            "t",
            Vertex,
            CustomAttributeData::F32(vec![2.5, 3.5, 4.5, 5.5]),
        ),
        custom(
            "vertex_id",
            Vertex,
            CustomAttributeData::U32(vec![u32::MAX, 1, 2, 3]),
        ),
        custom(
            "weight",
            Face,
            CustomAttributeData::F64(vec![16_777_217.0, 0.125]),
        ),
        custom("region", Face, CustomAttributeData::I32(vec![-7, 20])),
    ];

    let (bytes, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .with_option(PlyEncoding::Ascii)
        .export_to_bytes("channels.ply", &scene(primitive))
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let (header, payload) = split(&bytes);
    assert_eq!(
        header,
        "ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\n\
         property float nx\nproperty float ny\nproperty float nz\nproperty float u\nproperty float v\n\
         property uchar red\nproperty uchar green\nproperty uchar blue\nproperty uchar alpha\n\
         property float t\nproperty uint vertex_id\nelement face 2\nproperty list uchar uint vertex_indices\n\
         property list uchar float texcoord\nproperty float red\nproperty float green\nproperty float blue\n\
         property float alpha\nproperty double weight\nproperty int region\nend_header\n"
    );
    assert_eq!(
        payload,
        b"0 0 0 0 0 2 0 0 255 128 0 64 2.5 4294967295\n\
          1 0 0 0 0 2 1 0 255 128 0 64 3.5 1\n\
          1 1 0 0 0 2 1 1 255 128 0 64 4.5 2\n\
          0 1 0 0 0 2 0 1 255 128 0 64 5.5 3\n\
          4 0 1 2 3 8 0 0 1 0 1 1 0 1 0.25 0.5 0.75 1 16777217 -7\n\
          3 0 2 3 6 2 2 1 1 0 1 1 0 0.5 0.25 0.125 20\n"
    );
}

#[test]
fn binary_lists_fit_wide_faces_and_their_corner_uvs() {
    let mut primitive = Primitive::new(
        TopologyKind::Polygons,
        Positions::F32((0..256).map(|vertex| [vertex as f32, 0.0, 0.0]).collect()),
    );
    primitive.polygon_face_sizes = Some(vec![256]);
    primitive.texcoords = vec![uv(AttributeDomain::Corner, vec![[0.25, 0.75]; 256])];
    let (bytes, _) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("large-face.ply", &scene(primitive))
        .unwrap();

    let (header, payload) = split(&bytes);
    assert!(header.contains("property list ushort uint vertex_indices\n"));
    assert!(header.contains("property list ushort float texcoord\n"));
    let mut expected_face = 256_u16.to_le_bytes().to_vec();
    expected_face.extend((0..256_u32).flat_map(u32::to_le_bytes));
    expected_face.extend(512_u16.to_le_bytes());
    for _ in 0..256 {
        expected_face.extend(0.25_f32.to_le_bytes());
        expected_face.extend(0.75_f32.to_le_bytes());
    }
    assert_eq!(&payload[256 * 3 * 4..], expected_face);
}

#[test]
fn srgb_colors_keep_wide_samples_and_do_not_capture_scalar_aliases() {
    let mut primitive = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.0; 3]]));
    let alpha = f32::MIN_POSITIVE;
    primitive.colors.push(ColorChannel {
        name: None,
        domain: AttributeDomain::Vertex,
        color_space: ColorInterpretation::SrgbColor,
        values: vec![[32_768.0 / 65_535.0, 1.0, 0.0, alpha]],
    });
    primitive.custom_attributes.push(custom(
        "red",
        AttributeDomain::Vertex,
        CustomAttributeData::I32(vec![-7]),
    ));
    let (bytes, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .with_option(PlyEncoding::Ascii)
        .export_to_bytes("srgb.ply", &scene(primitive))
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let (header, payload) = split(&bytes);
    assert!(header.contains("property ushort r\nproperty ushort g\nproperty ushort b\nproperty float a\nproperty int red\n"));
    let fields: Vec<_> = std::str::from_utf8(payload)
        .unwrap()
        .split_ascii_whitespace()
        .collect();
    assert_eq!(fields.len(), 8);
    assert_eq!(&fields[..6], ["0", "0", "0", "32768", "65535", "0"]);
    assert_eq!(fields[6].parse::<f32>().unwrap().to_bits(), alpha.to_bits());
    assert_eq!(fields[7], "-7");
}

#[test]
fn placed_meshes_offset_indices_and_reverse_reflected_corner_data() {
    let mut triangle = Primitive::new(
        TopologyKind::Triangles,
        Positions::F32(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
    );
    triangle.texcoords = vec![uv(
        AttributeDomain::Corner,
        vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
    )];
    triangle.normals = Some(TypedAttribute {
        domain: AttributeDomain::Face,
        values: vec![[1.0, 1.0, 0.0]],
    });
    let mut scene = scene(triangle.clone());
    scene.meshes.push(mesh(triangle));
    scene.roots = vec![NodeId(0)];
    scene.nodes = vec![{
        let mut node = Node::new();
        node.transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
            [-2.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [4.0, 0.0, 0.0, 1.0],
        ]));
        node.mesh_instances = vec![MeshInstanceId(0)];
        node
    }];
    scene
        .mesh_instances
        .push(MeshInstance::new(MeshId(0), NodeId(0)));

    let (bytes, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .with_option(PlyEncoding::Ascii)
        .export_to_bytes("placed.ply", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let (header, payload) = split(&bytes);
    assert!(header.contains("element vertex 6\n"));
    assert!(header.contains("element face 2\n"));
    let rows: Vec<_> = std::str::from_utf8(payload).unwrap().lines().collect();
    assert_eq!(
        &rows[..6],
        ["4 0 0", "2 0 0", "4 1 0", "0 0 0", "1 0 0", "0 1 0"]
    );
    let faces: Vec<Vec<f32>> = rows[6..]
        .iter()
        .map(|row| {
            row.split_ascii_whitespace()
                .map(|value| value.parse().unwrap())
                .collect()
        })
        .collect();
    assert_eq!(
        faces[0],
        [
            3.0,
            0.0,
            2.0,
            1.0,
            6.0,
            0.0,
            0.0,
            0.0,
            1.0,
            1.0,
            0.0,
            -0.447_213_6,
            0.894_427_2,
            0.0
        ]
    );
    assert_eq!(
        faces[1],
        [
            3.0, 3.0, 4.0, 5.0, 6.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0
        ]
    );
}

#[test]
fn heterogeneous_vertex_layout_keeps_shared_scalar_columns() {
    let mut first = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.0; 3]]));
    first.custom_attributes = vec![
        custom(
            "shared",
            AttributeDomain::Vertex,
            CustomAttributeData::I32(vec![6]),
        ),
        custom(
            "local",
            AttributeDomain::Vertex,
            CustomAttributeData::F32(vec![2.0]),
        ),
    ];
    let mut second = Primitive::new(TopologyKind::Points, Positions::F32(vec![[1.0; 3]]));
    second.custom_attributes.push(custom(
        "shared",
        AttributeDomain::Vertex,
        CustomAttributeData::I32(vec![9]),
    ));
    let mut scene = scene(first);
    scene.meshes.push(mesh(second));
    let exporter = Exporter::default().with_option(PlyEncoding::Ascii);
    let (bytes, report) = exporter.export_to_bytes("columns.ply", &scene).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "ply.attribute_layout");
    let (header, payload) = split(&bytes);
    assert!(header.contains("property int shared\n"));
    assert!(!header.contains("local"));
    assert_eq!(payload, b"0 0 0 6\n1 1 1 9\n");

    let error = exporter
        .with_mode(ExportMode::Strict)
        .export_to_bytes("columns.ply", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "ply.attribute_layout",
            ..
        }
    ));
}

#[test]
fn unrepresentable_properties_warn_or_fail_before_writing() {
    let mut primitive = Primitive::new(TopologyKind::Points, Positions::F32(vec![[0.0; 3]]));
    primitive.material = Some(MaterialId(0));
    primitive.custom_attributes = vec![
        custom(
            "x",
            AttributeDomain::Vertex,
            CustomAttributeData::F32(vec![1.0]),
        ),
        CustomAttribute {
            lanes: 2,
            ..custom(
                "pair",
                AttributeDomain::Vertex,
                CustomAttributeData::U32(vec![1, 2]),
            )
        },
        custom(
            "line\nproperty",
            AttributeDomain::Vertex,
            CustomAttributeData::I32(vec![3]),
        ),
    ];
    let mut scene = scene(primitive);
    scene.materials.push(Material::default());

    let (bytes, report) = Exporter::default()
        .export_to_bytes("loss.ply", &scene)
        .unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|entry| entry.code)
            .collect::<Vec<_>>(),
        [
            "ply.materials",
            "ply.custom_attributes",
            "ply.property_collision"
        ]
    );
    let (header, payload) = split(&bytes);
    assert_eq!(header.matches("property float x\n").count(), 1);
    assert!(!header.contains("pair"));
    assert!(!header.contains("line"));
    assert_eq!(payload.len(), 3 * size_of::<f32>());

    let mut writer = Vec::new();
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_writer("loss.ply", &scene, &mut writer)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "ply.materials",
            ..
        }
    ));
    assert!(writer.is_empty());
}

#[test]
fn authored_bounds_are_reported_before_output() {
    let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0f32; 3]].into());
    primitive.bounds = Some(Aabb::new(Vec3::ZERO, Vec3::ONE));
    let scene = scene(primitive);
    let mut bytes = Vec::new();
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_writer("bounds.ply", &scene, &mut bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "ply.bounds",
            ..
        }
    ));
    assert!(bytes.is_empty());

    let (bytes, report) = Exporter::default()
        .export_to_bytes("bounds.ply", &scene)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "ply.bounds");
    assert_eq!(split(&bytes).1, [0; 12]);
}

#[test]
fn explicitly_empty_triangle_indices_do_not_create_visible_points() {
    let mut surface = Primitive::new(
        TopologyKind::Triangles,
        vec![[1.0f32, 0.0, 0.0], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0]].into(),
    );
    surface.indices = Some(Vec::new());
    let mut scene = scene(surface);
    scene.meshes[0].primitives.push(Primitive::new(
        TopologyKind::Points,
        vec![[0.0f32; 3]].into(),
    ));

    let mut bytes = Vec::new();
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .with_option(PlyEncoding::Ascii)
        .export_to_writer("empty-indices.ply", &scene, &mut bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "ply.empty_surface",
            ..
        }
    ));
    assert!(bytes.is_empty());

    let (bytes, report) = Exporter::default()
        .with_option(PlyEncoding::Ascii)
        .export_to_bytes("empty-indices.ply", &scene)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "ply.empty_surface");
    let (header, body) = split(&bytes);
    assert!(header.contains("element vertex 1\n"));
    assert!(!header.contains("element face"));
    assert_eq!(body, b"0 0 0\n");
}
