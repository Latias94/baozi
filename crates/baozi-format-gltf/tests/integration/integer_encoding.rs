use baozi_core::{
    AuthoredTransform, CustomAttributeData, MetadataValue, MorphDelta, NodeId, TopologyKind,
};
use baozi_format_gltf::GltfImporter;
use baozi_import::{
    FormatRegistry, ImportError, ImportErrorKind, ImportMode, ImportReport, Importer,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const DOCUMENT: &str = r#"{
    "asset":{"version":"2.0"},
    "scene":-0e+999,
    "scenes":[{"nodes":[0.00]}],
    "nodes":[{"children":[1E-0],"translation":[-0.0,0.125,2e-3]}, {"mesh":0e-20}],
    "meshes":[{"primitives":[{
        "attributes":{"POSITION":0.0}, "indices":1e+00, "mode":0e0,
        "targets":[{"POSITION":2e0}]
    }]}],
    "accessors":[
        {"count":100e-2,"type":"VEC3","componentType":5.126E3,"min":[0,1,0],"max":[0,1,0],
         "sparse":{"count":1.0,"indices":{"bufferView":0.0,"byteOffset":0E0,"componentType":5.121e3},
                   "values":{"bufferView":1.0}}},
        {"count":1.00E+0,"type":"SCALAR","componentType":5121.0},
        {"count":1.00,"type":"VEC3","componentType":5126.0,"min":[0,0,0],"max":[0,0,0]}
    ],
    "buffers":[{"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAIA/AAAAAA==","byteLength":16.0}],
    "bufferViews":[{"buffer":0.0,"byteLength":1E+0},{"buffer":0E0,"byteOffset":4.00,"byteLength":1.2e1}],
    "extras":{"count":1.00,"indices":1.25,"signedZero":-0.0}
}"#;

fn importer(mode: ImportMode) -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats).with_mode(mode)
}

fn read(importer: &Importer, document: &Value) -> Result<ImportReport, ImportError> {
    importer.read_bytes("accessors.gltf", &serde_json::to_vec(document).unwrap())
}

fn point_document(count: usize) -> Value {
    json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"mode":0}]}],
        "accessors":[{"count":count,"type":"VEC3","componentType":5126,"min":[0,0,0],"max":[0,0,0]}]
    })
}

fn inline_buffer(bytes: &[u8]) -> Value {
    json!({"byteLength":bytes.len(),"uri":format!("data:application/octet-stream;base64,{}", STANDARD.encode(bytes))})
}

fn custom_attribute_document(count: usize, accessor: Value, bytes: &[u8]) -> Value {
    let mut document = point_document(count);
    document["meshes"][0]["primitives"][0]["attributes"]["_VALUE"] = json!(1);
    document["accessors"].as_array_mut().unwrap().push(accessor);
    document["buffers"] = json!([inline_buffer(bytes)]);
    document["bufferViews"] = json!([{"buffer":0,"byteLength":bytes.len(),"target":34962}]);
    document
}

#[test]
fn accepts_exact_integers_in_scalars_arrays_and_maps() {
    let scene = importer(ImportMode::Strict)
        .read_bytes("integers.gltf", DOCUMENT.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(scene.roots, [NodeId(0)]);
    assert_eq!(scene.nodes[1].parent, Some(NodeId(0)));
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.topology, TopologyKind::Points);
    assert_eq!(primitive.positions.len(), 1);
    assert_eq!(primitive.positions.get_f32(0), [0.0, 1.0, 0.0]);
    assert_eq!(primitive.indices.as_deref(), Some([0].as_slice()));
    assert!(primitive.morph_deltas[0].positions.is_some());

    let AuthoredTransform::Trs { translation, .. } = scene.nodes[0].transform else {
        panic!("expected authored TRS");
    };
    assert_eq!(
        translation.to_array().map(f32::to_bits),
        [-0.0f32, 0.125, 0.002].map(f32::to_bits)
    );
    let MetadataValue::Map(extras) = &scene.metadata["extras"] else {
        panic!("expected extras object");
    };
    assert_eq!(extras["count"], MetadataValue::Float(1.0));
    assert_eq!(extras["indices"], MetadataValue::Float(1.25));
    assert!(
        matches!(extras["signedZero"], MetadataValue::Float(value) if value.is_sign_negative())
    );
}

#[test]
fn rejects_fractions_non_numbers_and_overflow_before_importing() {
    for (valid, invalid) in [
        ("100e-2", "1.000000000000000000000000000001"),
        ("100e-2", "100000000000000000001e-20"),
        ("100e-2", "-1.0"),
        ("100e-2", r#""1.0""#),
        ("100e-2", "18446744073709551616.0"),
        ("100e-2", "1e999999999999999999999"),
        ("-0e+999", "1e-400"),
        (r#""mode":0e0"#, r#""mode":4294967296.0"#),
        ("5.126E3", "65536e0"),
        ("5.126E3", "5124.0"),
    ] {
        let document = DOCUMENT.replacen(valid, invalid, 1);
        let error = importer(ImportMode::Strict)
            .read_bytes("integers.gltf", document.as_bytes())
            .unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::InvalidData {
                    location: Some(_),
                    ..
                }
            ),
            "{invalid}: {error}"
        );
    }
}

#[test]
#[cfg(target_pointer_width = "64")]
fn exact_maximum_count_still_hits_the_existing_budget() {
    let document = DOCUMENT.replace("100e-2", "184467440737095516150e-1");
    let error = importer(ImportMode::Strict)
        .with_limits(baozi_import::ImportLimits::default().with_max_vertices(1))
        .read_bytes("integers.gltf", document.as_bytes())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "vertices",
            maximum: 1,
            actual: u64::MAX,
        }
    ));
}

#[test]
fn preserves_container_shapes_and_accessor_span_checks() {
    let importer = importer(ImportMode::Strict);
    for (valid, invalid) in [
        (r#""nodes":[0.00]"#, r#""nodes":{"0":0.00}"#),
        (r#"{"POSITION":0.0}"#, "[0.0]"),
        (
            r#"{"bufferView":0.0,"byteOffset":0E0,"componentType":5.121e3}"#,
            "[0.0,0E0,5.121e3]",
        ),
    ] {
        let document = DOCUMENT.replacen(valid, invalid, 1);
        assert!(
            importer
                .read_bytes("integers.gltf", document.as_bytes())
                .is_err(),
            "{invalid}"
        );
    }

    let document = DOCUMENT.replace("1.2e1", "1.1e1");
    let error = importer
        .read_bytes("integers.gltf", document.as_bytes())
        .unwrap_err();
    assert!(
        error.to_string().contains("span exceeds its buffer view"),
        "{error}"
    );
}

#[test]
fn implicit_zero_accessor_bounds_must_match_zero() {
    let mut document = point_document(1);
    document["accessors"][0]["min"][2] = json!(-0.0);
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let importer = importer(mode);
        let report = read(&importer, &document).unwrap();
        assert_eq!(
            report.scene.meshes[0].primitives[0].positions.get_f32(0),
            [0.0; 3]
        );
        for (bound, value) in [("min", -1.0), ("max", 1.0), ("min", -1e-7), ("max", 1e-7)] {
            let mut invalid = document.clone();
            invalid["accessors"][0][bound][1] = json!(value);
            let error = read(&importer, &invalid).unwrap_err();
            assert!(
                error.to_string().contains("accessor 0 min/max disagrees"),
                "{mode:?} {bound} {value}: {error}"
            );
        }
    }
}

#[test]
fn zero_based_sparse_bounds_include_only_unpatched_zero_rows() {
    let importer = importer(ImportMode::Strict);
    let bytes = [0.0f32, 2.0, -3.0, 5.0].map(f32::to_le_bytes).concat();
    let patched = [2, -3, 5];
    let zero_min = [0, -3, 0];
    let zero_max = [2, 0, 5];
    for (count, min, max, wrong_min, wrong_max) in [
        (1, patched, patched, zero_min, zero_max),
        (2, zero_min, zero_max, patched, patched),
    ] {
        let mut document = point_document(count);
        document["buffers"] = json!([inline_buffer(&bytes)]);
        document["bufferViews"] = json!([
            {"buffer":0,"byteLength":1},
            {"buffer":0,"byteOffset":4,"byteLength":12}
        ]);
        let accessor = json!({"count":count,"type":"VEC3","componentType":5126,"min":min,"max":max,
            "sparse":{"count":1,"indices":{"bufferView":0,"componentType":5121},"values":{"bufferView":1}}});
        document["accessors"] = json!([accessor, accessor]);
        document["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION":1}]);

        let report = read(&importer, &document).unwrap();
        let primitive = &report.scene.meshes[0].primitives[0];
        assert_eq!(primitive.positions.get_f32(0), [2.0, -3.0, 5.0]);
        if count == 2 {
            assert_eq!(primitive.positions.get_f32(1), [0.0; 3]);
        }
        assert_eq!(
            primitive.morph_deltas[0].positions,
            Some(MorphDelta::Sparse {
                indices: vec![0],
                values: vec![[2.0, -3.0, 5.0]],
            })
        );
        for index in [0, 1] {
            for (bound, value) in [("min", wrong_min), ("max", wrong_max)] {
                let mut invalid = document.clone();
                invalid["accessors"][index][bound] = json!(value);
                let error = read(&importer, &invalid).unwrap_err();
                assert!(
                    error
                        .to_string()
                        .contains(&format!("accessor {index} min/max disagrees")),
                    "count {count}, {bound}: {error}"
                );
            }
        }
    }
}

fn strided_vertex_document() -> Value {
    let mut document = point_document(1);
    let bytes = [99.0f32, 2.0, -3.0, 5.0].map(f32::to_le_bytes).concat();
    document["buffers"] = json!([inline_buffer(&bytes)]);
    document["bufferViews"] = json!([{"buffer":0,"byteLength":16,"byteStride":20,"target":34962}]);
    document["accessors"][0] = json!({"bufferView":0,"byteOffset":4,"count":1,"type":"VEC3",
        "componentType":5126,"min":[2,-3,5],"max":[2,-3,5]});
    document
}

#[test]
fn one_vertex_can_fit_in_a_view_shorter_than_its_stride() {
    let document = strided_vertex_document();
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = read(&importer(mode), &document).unwrap();
        assert_eq!(
            report.scene.meshes[0].primitives[0].positions.get_f32(0),
            [2.0, -3.0, 5.0]
        );
    }
}

#[test]
fn normalized_byte_vertex_accessors_allow_a_two_byte_offset_with_four_byte_stride() {
    let importer = importer(ImportMode::Strict);
    let bytes = [0, 0, 0x80, 0x81, 0, 0x7f, 1, 3, 0xff, 0x7f];
    for (component, expected) in [
        (
            5120,
            vec![
                -1.0,
                -1.0,
                0.0,
                1.0,
                1.0 / 127.0,
                3.0 / 127.0,
                -1.0 / 127.0,
                1.0,
            ],
        ),
        (
            5121,
            bytes[2..]
                .iter()
                .map(|&byte| f32::from(byte) / 255.0)
                .collect(),
        ),
    ] {
        let accessor = json!({"bufferView":0,"byteOffset":0,
            "type":"VEC4","componentType":component,"count":2,"normalized":true});
        let mut document = custom_attribute_document(2, accessor, &bytes);
        document["bufferViews"][0]["byteOffset"] = json!(2);
        document["bufferViews"][0]["byteLength"] = json!(bytes.len() - 2);
        document["bufferViews"][0]["byteStride"] = json!(4);
        let report = read(&importer, &document).unwrap();
        assert_eq!(
            report.scene.meshes[0].primitives[0].custom_attributes[0].data,
            CustomAttributeData::F32(expected.clone())
        );

        let misaligned_accessor = json!({"bufferView":0,"byteOffset":2,
            "type":"VEC4","componentType":component,"count":2,"normalized":true});
        let mut invalid = custom_attribute_document(2, misaligned_accessor, &bytes);
        invalid["bufferViews"][0]["byteOffset"] = json!(0);
        invalid["bufferViews"][0]["byteLength"] = json!(bytes.len());
        invalid["bufferViews"][0]["byteStride"] = json!(4);
        let error = read(&importer, &invalid).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("invalid accessor alignment or byte stride"),
            "component {component}: {error}"
        );
    }
}

#[test]
fn short_vertex_views_still_require_valid_strides_and_spans() {
    let importer = importer(ImportMode::Strict);
    let document = strided_vertex_document();
    for (section, field, value) in [
        ("bufferViews", "byteStride", 8),
        ("bufferViews", "byteStride", 18),
        ("bufferViews", "byteStride", 256),
        ("bufferViews", "byteOffset", 2),
        ("accessors", "byteOffset", 2),
    ] {
        let mut invalid = document.clone();
        invalid[section][0][field] = json!(value);
        let error = read(&importer, &invalid).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("invalid accessor alignment or byte stride"),
            "{section}.{field} = {value}: {error}"
        );
    }
    for (section, field, value) in [("bufferViews", "byteLength", 15), ("accessors", "count", 2)] {
        let mut invalid = document.clone();
        invalid[section][0][field] = json!(value);
        let error = read(&importer, &invalid).unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::InvalidData { location: None, .. }
            ),
            "{section}.{field} = {value}: {error}"
        );
    }

    let invalid = DOCUMENT.replacen(
        r#""byteLength":1E+0"#,
        r#""byteLength":4,"byteStride":4"#,
        1,
    );
    let error = importer
        .read_bytes("sparse.gltf", invalid.as_bytes())
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("invalid accessor alignment or byte stride"),
        "{error}"
    );
}

#[test]
fn matrix_columns_align_to_four_bytes_without_final_padding() {
    let importer = importer(ImportMode::Strict);
    let mat2_bytes = [1, 2, 255, 255, 3, 4, 255, 255, 5, 6, 255, 255, 7, 8];
    let mat3_bytes = [
        1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255, 13, 14, 15, 255, 16, 17, 18,
    ];
    let mat3_words = [
        257u16, 258, 259, 65535, 260, 261, 262, 65535, 263, 264, 265, 65535, 266, 267, 268, 65535,
        269, 270, 271, 65535, 272, 273, 274,
    ]
    .map(u16::to_le_bytes)
    .concat();
    for (shape, component, lanes, bytes, expected) in [
        ("MAT2", 5121, 4, mat2_bytes.as_slice(), 1..=8),
        ("MAT3", 5121, 9, mat3_bytes.as_slice(), 1..=18),
        ("MAT3", 5123, 9, mat3_words.as_slice(), 257..=274),
    ] {
        let accessor = json!({"bufferView":0,"count":2,"type":shape,"componentType":component});
        let document = custom_attribute_document(2, accessor, bytes);
        let report = read(&importer, &document).unwrap();
        let attribute = &report.scene.meshes[0].primitives[0].custom_attributes[0];
        assert_eq!(attribute.lanes, lanes);
        assert_eq!(
            attribute.data,
            CustomAttributeData::U32(expected.collect()),
            "{shape} {component}"
        );
    }
}

#[test]
fn normalized_signed_minima_clamp_to_negative_one() {
    let importer = importer(ImportMode::Strict);
    for (component, bytes, bounds) in [
        (5120, [0x80, 0x81, 0, 0x7f].as_slice(), [-128, -127, 0, 127]),
        (
            5122,
            [0, 0x80, 1, 0x80, 0, 0, 0xff, 0x7f].as_slice(),
            [-32768, -32767, 0, 32767],
        ),
    ] {
        let accessor = json!({"bufferView":0,"count":1,"type":"VEC4","componentType":component,
            "normalized":true,"min":bounds,"max":bounds});
        let document = custom_attribute_document(1, accessor, bytes);
        let report = read(&importer, &document).unwrap();
        let attribute = &report.scene.meshes[0].primitives[0].custom_attributes[0];
        assert_eq!(
            attribute.data,
            CustomAttributeData::F32(vec![-1.0, -1.0, 0.0, 1.0]),
            "component {component}"
        );
    }
}

#[test]
fn preserves_unrecognized_extension_text_verbatim() {
    let raw = r#"{ "count" : 1.00, "indices" : [ -0.0, 2E-1 ] }"#;
    let document =
        format!(r#"{{"asset":{{"version":"2.0"}},"extensions":{{"VENDOR_raw":{raw}}}}}"#);
    let scene = importer(ImportMode::Lenient)
        .read_bytes("extension.gltf", document.as_bytes())
        .unwrap()
        .scene;
    assert_eq!(
        scene.metadata["VENDOR_raw"],
        MetadataValue::String(raw.to_owned())
    );
}
