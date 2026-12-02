mod fixtures;

use baozi_core::TopologyKind;
use baozi_draco::DracoMeshDecoder;
use baozi_format_gltf::{
    DracoAccessorFormat, DracoAccessorRequest, DracoAccessorShape as Shape, DracoAttributeRequest,
    DracoComponentType as Component, DracoDecodeRequest, DracoDecoder, GltfImporter, GltfOptions,
};
use baozi_import::{FormatRegistry, ImportErrorKind, ImportMode, Importer};
use serde_json::{Value, json};

use self::fixtures::{
    EDGE_FACES, EDGE_POINTS, EDGE_STRIP, POSITIONS, SEQUENTIAL_FACES, SEQUENTIAL_POINTS,
    SEQUENTIAL_STRIP,
};

fn accessor(
    shape: Shape,
    component_type: Component,
    normalized: bool,
    count: usize,
    stride: usize,
) -> DracoAccessorRequest {
    DracoAccessorRequest::new(
        DracoAccessorFormat {
            shape,
            component_type,
            normalized,
        },
        count,
        count * stride,
    )
}

fn attr(semantic: &str, id: u32, accessor: DracoAccessorRequest) -> DracoAttributeRequest<'_> {
    DracoAttributeRequest::new(semantic, id, accessor)
}

fn position(count: usize) -> DracoAttributeRequest<'static> {
    attr(
        "POSITION",
        17,
        accessor(Shape::Vec3, Component::F32, false, count, 12),
    )
}

fn request<'a>(
    compressed: &'a [u8],
    attributes: &'a [DracoAttributeRequest<'a>],
    points: usize,
    indices: Option<DracoAccessorRequest>,
) -> DracoDecodeRequest<'a> {
    DracoDecodeRequest::new(
        compressed,
        TopologyKind::Triangles,
        points,
        attributes,
        indices,
        attributes
            .iter()
            .map(|a| a.accessor.byte_len)
            .sum::<usize>()
            + indices.map_or(0, |i| i.byte_len),
    )
}

fn f32s(bytes: &[u8]) -> impl Iterator<Item = f32> + '_ {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&word| f32::from_le_bytes(word))
}

#[test]
fn matches_google_point_and_triangle_order() {
    for (compressed, point_order, face_order, quantized) in [
        (fixtures::raw(), SEQUENTIAL_POINTS, SEQUENTIAL_FACES, false),
        (
            fixtures::sequential(),
            SEQUENTIAL_POINTS,
            SEQUENTIAL_FACES,
            true,
        ),
        (fixtures::standard(), EDGE_POINTS, EDGE_FACES, true),
        (fixtures::valence(), EDGE_POINTS, EDGE_FACES, true),
    ]
    .into_iter()
    .chain(
        fixtures::single_connectivity()
            .into_iter()
            .map(|compressed| (compressed, EDGE_POINTS, EDGE_FACES, true)),
    ) {
        let uv = accessor(Shape::Vec2, Component::F32, false, 9, 8);
        let attributes = [
            attr(
                "COLOR_0",
                66,
                accessor(Shape::Vec4, Component::U8, true, 9, 4),
            ),
            attr(
                "NORMAL",
                33,
                accessor(Shape::Vec3, Component::F32, false, 9, 12),
            ),
            position(9),
            attr("TEXCOORD_0", 42, uv),
            attr("TEXCOORD_1", 42, uv),
        ];
        let indices = accessor(Shape::Scalar, Component::U16, false, 15, 2);
        let output = DracoMeshDecoder::default()
            .decode(request(&compressed, &attributes, 9, Some(indices)))
            .unwrap();
        assert_eq!(output.attributes.len(), attributes.len());
        for attribute in attributes {
            let data = &output.attributes[attribute.semantic];
            assert_eq!(data.format, attribute.accessor.format);
            assert_eq!(data.bytes.len(), attribute.accessor.byte_len);
        }
        assert_eq!(
            output.indices.unwrap().bytes,
            face_order
                .into_iter()
                .flat_map(|v| [v, 0])
                .collect::<Vec<_>>()
        );
        assert_eq!(
            output.attributes["COLOR_0"].bytes,
            point_order
                .into_iter()
                .flat_map(|v| [v as u8, 128, 255, 0])
                .collect::<Vec<_>>()
        );
        let quantize = |value: f32, range: f32| {
            if quantized {
                (value * (255. / range)).round() * (range / 255.)
            } else {
                value
            }
        };
        let expected = point_order
            .into_iter()
            .flat_map(|p| POSITIONS[p].map(|v| quantize(v, 4.)));
        for (actual, expected) in f32s(&output.attributes["POSITION"].bytes).zip(expected) {
            assert!((actual - expected).abs() <= 3e-7, "{actual} vs {expected}");
        }
        let expected_uvs = point_order
            .into_iter()
            .flat_map(|p| [quantize(POSITIONS[p][0] / 4., 1.), POSITIONS[p][1]]);
        for (actual, expected) in f32s(&output.attributes["TEXCOORD_0"].bytes).zip(expected_uvs) {
            assert!((actual - expected).abs() <= 6e-8, "{actual} vs {expected}");
        }
        assert_eq!(
            output.attributes["TEXCOORD_0"].bytes,
            output.attributes["TEXCOORD_1"].bytes
        );
        for (actual, expected) in
            f32s(&output.attributes["NORMAL"].bytes).zip([0., 0., 1.].into_iter().cycle())
        {
            assert!((actual - expected).abs() <= 1e-7, "{actual} vs {expected}");
        }
    }
}

#[test]
fn non_canonical_octahedral_prediction_in_a_version_22_stream() {
    let compressed = fixtures::octahedral_2();
    let attributes = [attr(
        "NORMAL",
        33,
        accessor(Shape::Vec3, Component::F32, false, 9, 12),
    )];
    let request = request(
        &compressed,
        &attributes,
        9,
        Some(accessor(Shape::Scalar, Component::U8, false, 15, 1)),
    );
    let decoded = DracoMeshDecoder::default().decode(request).unwrap();
    assert_eq!(decoded.indices.unwrap().bytes, SEQUENTIAL_FACES);
    let expected = [0., 0., 1., 0., 0., -1.].into_iter().cycle();
    for (actual, expected) in f32s(&decoded.attributes["NORMAL"].bytes).zip(expected) {
        assert!((actual - expected).abs() <= 1e-7, "{actual} vs {expected}");
    }
}

#[test]
fn legacy_multi_parallelogram_prediction_in_a_version_22_stream() {
    let compressed = fixtures::multi();
    let attributes = [position(9)];
    let request = request(
        &compressed,
        &attributes,
        9,
        Some(accessor(Shape::Scalar, Component::U8, false, 15, 1)),
    );
    let output = DracoMeshDecoder::default().decode(request).unwrap();
    assert_eq!(output.indices.unwrap().bytes, EDGE_FACES);
    let expected = EDGE_POINTS
        .into_iter()
        .flat_map(|i| POSITIONS[i].map(|value| (value * (255. / 4.)).round() * (4. / 255.)));
    for (actual, expected) in f32s(&output.attributes["POSITION"].bytes).zip(expected) {
        assert!((actual - expected).abs() <= 3e-7);
    }
}

#[test]
fn sequential_varint_indices_keep_their_full_width() {
    let points = 65_536;
    let mut compressed = b"DRACO\x02\x02\x01\x00\x00\x00".to_vec();
    compressed.extend_from_slice(&[
        1, 0x80, 0x80, 4, 1, 0, 0xff, 0xff, 3, 1, 1, 1, 0, 9, 3, 0, 17, 0,
    ]);
    compressed.resize(compressed.len() + points * 12, 0);
    let attributes = [position(points)];
    let index = accessor(Shape::Scalar, Component::U32, false, 3, 4);
    let request = request(&compressed, &attributes, points, Some(index));
    let decoded = DracoMeshDecoder::default().decode(request).unwrap();
    let expected = [0u32, 65_535, 1]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    assert_eq!(decoded.indices.unwrap().bytes, expected);
}

#[test]
fn unindexed_triangles_can_ignore_unused_source_points() {
    let mut compressed = b"DRACO\x02\x02\x01\x00\x00\x00".to_vec();
    compressed.extend([1, 4, 1, 0, 2, 3, 1, 1, 0, 9, 3, 0, 17, 0]);
    compressed.extend(
        [
            [0.0_f32, 0.0, 0.0],
            [9.0, 9.0, 9.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        ]
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes),
    );
    let output = DracoMeshDecoder::default()
        .decode(request(&compressed, &[position(3)], 3, None))
        .unwrap();
    assert!(output.indices.is_none());
    assert_eq!(
        f32s(&output.attributes["POSITION"].bytes).collect::<Vec<_>>(),
        [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
    );
}

#[test]
fn octahedral_symbols_are_bounded_by_the_normal_precision() {
    let attributes = [attr(
        "NORMAL",
        33,
        accessor(Shape::Vec3, Component::F32, false, 3, 12),
    )];
    for encoding in [
        NormalSymbols::Direct,
        NormalSymbols::Raw,
        NormalSymbols::Tagged,
    ] {
        let compressed = normal_triangle(encoding, true, 3, 4);
        let error = DracoMeshDecoder::default()
            .decode(request(&compressed, &attributes, 3, None))
            .expect_err("prediction and attribute precision must agree");
        assert!(
            error
                .to_string()
                .contains("does not match the normal precision")
        );

        for (predicted, symbol, valid) in [
            (true, 3, true),
            (true, 8, false),
            (false, 12, true),
            (false, 13, false),
            (false, 14, false),
        ] {
            let compressed = normal_triangle(encoding, predicted, symbol, 3);
            let output =
                DracoMeshDecoder::default().decode(request(&compressed, &attributes, 3, None));
            if valid {
                let bytes = &output.unwrap().attributes["NORMAL"].bytes;
                for normal in f32s(bytes).collect::<Vec<_>>().as_chunks::<3>().0 {
                    assert!(
                        (normal.iter().map(|lane| lane * lane).sum::<f32>() - 1.0).abs() < 1e-6
                    );
                }
            } else {
                let error = output.expect_err("invalid octahedral symbol");
                assert!(
                    error
                        .to_string()
                        .contains("octahedral normal symbol outside"),
                    "{encoding:?}, predicted={predicted}: {error}"
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum NormalSymbols {
    Direct,
    Raw,
    Tagged,
}

fn normal_triangle(
    encoding: NormalSymbols,
    predicted: bool,
    symbol: u8,
    quant_bits: u8,
) -> Vec<u8> {
    let mut stream = b"DRACO\x02\x02\x01\x00\x00\x00".to_vec();
    stream.extend([1, 3, 1, 0, 1, 2, 1, 1, 1, 9, 3, 0, 33, 3]);
    stream.extend(if predicted { &[0, 3][..] } else { &[0xff] });
    let width = 8 - symbol.leading_zeros() as u8;
    match encoding {
        NormalSymbols::Direct => {
            stream.extend([0, 1, symbol, symbol, symbol, symbol, symbol, symbol])
        }
        NormalSymbols::Raw => {
            stream.extend([
                1,
                1,
                width,
                symbol + 1,
                ((symbol - 1) << 2) | 3,
                1,
                64,
                1,
                0,
            ]);
        }
        NormalSymbols::Tagged => {
            stream.extend([1, 0, width + 1, ((width - 1) << 2) | 3, 1, 64, 1, 0]);
            let packed = (0..6).fold(0u64, |packed, lane| {
                packed | (u64::from(symbol) << (lane * width))
            });
            stream.extend_from_slice(&packed.to_le_bytes()[..usize::from(6 * width).div_ceil(8)]);
        }
    }
    if predicted {
        stream.extend(7i32.to_le_bytes());
        stream.extend(3i32.to_le_bytes());
    }
    stream.push(quant_bits);
    stream
}

#[test]
fn indexed_and_unindexed_strips_follow_google_draw_order() {
    for (compressed, expected) in [
        (fixtures::raw(), SEQUENTIAL_STRIP),
        (fixtures::valence(), EDGE_STRIP),
    ] {
        let attributes = [position(9)];
        let indices = accessor(Shape::Scalar, Component::U8, false, expected.len(), 1);
        let indexed = request(&compressed, &attributes, 9, Some(indices));
        let decoded = DracoMeshDecoder::default()
            .decode(indexed.with_topology(TopologyKind::TriangleStrip))
            .unwrap();
        assert_eq!(decoded.indices.unwrap().bytes, expected);
        let attrs = [position(expected.len())];
        let unindexed = request(&compressed, &attrs, expected.len(), None);
        let unindexed = DracoMeshDecoder::default()
            .decode(unindexed.with_topology(TopologyKind::TriangleStrip))
            .unwrap();
        assert!(unindexed.indices.is_none());
        let indexed_rows = &decoded.attributes["POSITION"].bytes;
        let expected = expected
            .into_iter()
            .flat_map(|i| &indexed_rows[usize::from(i) * 12..][..12])
            .copied()
            .collect::<Vec<_>>();
        assert_eq!(unindexed.attributes["POSITION"].bytes, expected);
    }
}

#[test]
fn unindexed_triangles_expand_without_losing_signed_matrix_values() {
    let compressed = fixtures::raw();
    let attributes = [
        position(15),
        attr(
            "_MATRIX",
            77,
            accessor(Shape::Mat3, Component::I8, true, 15, 12),
        ),
    ];
    let decoded = DracoMeshDecoder::default()
        .decode(request(&compressed, &attributes, 15, None))
        .unwrap();
    assert!(decoded.indices.is_none());
    let expected = SEQUENTIAL_FACES
        .into_iter()
        .flat_map(|i| POSITIONS[usize::from(i)])
        .collect::<Vec<_>>();
    assert_eq!(
        f32s(&decoded.attributes["POSITION"].bytes).collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        decoded.attributes["_MATRIX"].format,
        attributes[1].accessor.format
    );
    assert_eq!(
        decoded.attributes["_MATRIX"].bytes,
        [128, 255, 2, 0, 3, 4, 5, 0, 6, 7, 8, 0].repeat(15)
    );
}

#[test]
fn integer_position_in_a_shared_group_predicts_in_point_order() {
    let decoder = DracoMeshDecoder::default();
    let mut attributes = [
        attr(
            "NORMAL",
            33,
            accessor(Shape::Vec3, Component::F32, false, 9, 12),
        ),
        position(9),
        attr(
            "TEXCOORD_0",
            42,
            accessor(Shape::Vec2, Component::F32, false, 9, 8),
        ),
    ];
    let indices = Some(accessor(Shape::Scalar, Component::U8, false, 15, 1));
    let [quantized, ..] = fixtures::single_connectivity();
    let reference = decoder
        .decode(request(&quantized, &attributes, 9, indices))
        .unwrap();
    attributes[1].accessor = accessor(Shape::Vec3, Component::I16, false, 9, 6);
    let expected_positions = EDGE_POINTS
        .into_iter()
        .flat_map(|point| POSITIONS[point].map(|value| (value * (255. / 4.)).round() as i16))
        .flat_map(i16::to_le_bytes)
        .collect::<Vec<_>>();

    for raw in [false, true] {
        let stream = fixtures::integer_position_shared_group(raw);
        let actual = decoder
            .decode(request(&stream, &attributes, 9, indices))
            .unwrap();
        assert_eq!(actual.indices.unwrap().bytes, EDGE_FACES, "raw={raw}");
        assert_eq!(
            actual.attributes["POSITION"].bytes, expected_positions,
            "raw={raw}"
        );
        for semantic in ["NORMAL", "TEXCOORD_0"] {
            assert_eq!(
                actual.attributes[semantic].bytes, reference.attributes[semantic].bytes,
                "{semantic}, raw={raw}"
            );
        }
    }
}

#[test]
fn boolean_attributes_are_rejected_in_raw_and_integer_streams() {
    let attributes = [
        position(3),
        attr(
            "_BOOL",
            66,
            accessor(Shape::Scalar, Component::U8, false, 3, 1),
        ),
    ];
    for integer in [false, true] {
        let stream = fixtures::boolean_triangle(integer);
        for requested in [&attributes[..], &attributes[..1]] {
            let error = DracoMeshDecoder::default()
                .decode(request(&stream, requested, 3, None))
                .expect_err("a Boolean descriptor is not supported");
            assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
            assert!(error.to_string().contains("boolean"), "{error}");
        }
    }
}

#[test]
fn output_work_storage_and_work_units_have_independent_limits() {
    let compressed = fixtures::valence();
    let attributes = [position(9)];
    let indices = accessor(Shape::Scalar, Component::U8, false, 15, 1);
    let request = request(&compressed, &attributes, 9, Some(indices));
    assert_eq!(request.max_output_bytes, 123);
    assert!(DracoMeshDecoder::default().decode(request).is_ok());
    let output = DracoMeshDecoder::default()
        .decode(request.with_max_output_bytes(122))
        .unwrap_err();
    assert!(matches!(
        output.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "Draco output bytes",
            actual: 123,
            maximum: 122
        }
    ));
    let memory = DracoMeshDecoder::with_work_limits(4096, u64::MAX)
        .decode(request)
        .unwrap_err();
    assert!(matches!(
        memory.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "Draco working bytes",
            maximum: 4096,
            ..
        }
    ));
    let work = DracoMeshDecoder::with_work_limits(u64::MAX, 4096)
        .decode(request)
        .unwrap_err();
    assert!(matches!(
        work.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "Draco work units",
            maximum: 4096,
            ..
        }
    ));
}

#[test]
fn rejects_mismatched_headers_layouts_truncation_and_entropy_tables() {
    let indices = accessor(Shape::Scalar, Component::U8, false, 15, 1);
    let attributes = [position(9)];
    let decoder = DracoMeshDecoder::default();
    for compressed in [
        fixtures::raw(),
        fixtures::sequential(),
        fixtures::standard(),
        fixtures::valence(),
    ] {
        for len in 0..compressed.len() {
            assert!(
                decoder
                    .decode(request(&compressed[..len], &attributes, 9, Some(indices)))
                    .is_err(),
                "accepted {len} of {} bytes",
                compressed.len()
            );
        }
    }
    let mut oversized_alphabet = fixtures::sequential();
    oversized_alphabet.splice(16..17, [0x81, 0x80, 0x10]);
    let mut oversized_faces = fixtures::standard();
    oversized_faces.splice(13..14, [0xff, 0xff, 0xff, 0xff, 0x0f]);
    for (compressed, diagnostic) in [
        (oversized_alphabet, "rANS alphabet size"),
        (oversized_faces, "corner-index range"),
    ] {
        let error = decoder
            .decode(request(&compressed, &attributes, 9, Some(indices)))
            .unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        assert!(error.to_string().contains(diagnostic), "{error}");
    }
    let compressed = fixtures::standard();
    let mut wrong = position(9);
    wrong.id = 16;
    let error = decoder
        .decode(request(&compressed, &[wrong], 9, Some(indices)))
        .unwrap_err();
    assert!(
        error.to_string().contains("missing attribute ID 16"),
        "{error}"
    );
    wrong.accessor.byte_len -= 1;
    let error = decoder
        .decode(request(&compressed, &[wrong], 9, Some(indices)))
        .unwrap_err();
    assert!(
        error.to_string().contains("packed accessor size"),
        "{error}"
    );
}

#[test]
fn real_draco_glb_matches_plain_glb_with_an_uncompressed_attribute() {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    let importer = Importer::new(formats)
        .with_mode(ImportMode::Strict)
        .with_option(GltfOptions::default().with_draco_decoder(DracoMeshDecoder::default()));
    let mut compressed = fixtures::raw();
    let draco_len = compressed.len();
    let draco_offset = compressed.len().next_multiple_of(4);
    compressed.resize(draco_offset, 0);
    compressed.extend_from_slice(&plain_uvs());
    let mut plain = POSITIONS
        .into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    plain.extend_from_slice(&SEQUENTIAL_FACES);
    plain.resize(plain.len().next_multiple_of(4), 0);
    let uv_offset = plain.len();
    plain.extend_from_slice(&plain_uvs());

    let mut doc = json!({
        "asset": {"version": "2.0"}, "scenes": [{"nodes": [0]}], "scene": 0,
        "nodes": [{"mesh": 0}], "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 2}, "indices": 1}]}],
        "accessors": [
            {"componentType": 5126, "type": "VEC3", "count": 9, "min": [0., 0., 0.], "max": [4., 1., 0.]},
            {"componentType": 5121, "type": "SCALAR", "count": 15},
            {"componentType": 5126, "type": "VEC2", "count": 9}
        ]
    });
    let mut compressed_doc = doc.clone();
    let extension = "KHR_draco_mesh_compression";
    compressed_doc["extensionsUsed"] = json!([extension]);
    compressed_doc["extensionsRequired"] = json!([extension]);
    compressed_doc["meshes"][0]["primitives"][0]["extensions"] =
        json!({(extension): {"bufferView": 0, "attributes": {"POSITION": 17}}});
    compressed_doc["accessors"][2]["bufferView"] = json!(1);
    compressed_doc["bufferViews"] = json!([
        {"buffer": 0, "byteLength": draco_len},
        {"buffer": 0, "byteOffset": draco_offset, "byteLength": 72}
    ]);
    for i in 0..3 {
        doc["accessors"][i]["bufferView"] = json!(i);
    }
    doc["bufferViews"] = json!([
        {"buffer": 0, "byteLength": 108},
        {"buffer": 0, "byteOffset": 108, "byteLength": 15},
        {"buffer": 0, "byteOffset": uv_offset, "byteLength": 72}
    ]);
    let compressed = importer
        .read_bytes("compressed.glb", &glb(compressed_doc, compressed))
        .unwrap();
    let plain = importer.read_bytes("plain.glb", &glb(doc, plain)).unwrap();
    assert_eq!(
        compressed.scene.meshes[0].primitives,
        plain.scene.meshes[0].primitives
    );
}

fn plain_uvs() -> Vec<u8> {
    POSITIONS
        .into_iter()
        .flat_map(|[x, y, _]| [x / 4., y])
        .flat_map(f32::to_le_bytes)
        .collect()
}

fn glb(mut doc: Value, mut bin: Vec<u8>) -> Vec<u8> {
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    bin.resize(bin.len().next_multiple_of(4), 0);
    let mut json = serde_json::to_vec(&doc).unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    let mut output = b"glTF\x02\x00\x00\x00".to_vec();
    output.extend_from_slice(&((28 + json.len() + bin.len()) as u32).to_le_bytes());
    for (tag, data) in [(b"JSON", json), (b"BIN\0", bin)] {
        output.extend_from_slice(&(data.len() as u32).to_le_bytes());
        output.extend_from_slice(tag);
        output.extend_from_slice(&data);
    }
    output
}
