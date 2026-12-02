use baozi_format_gltf::GltfImporter;
use baozi_import::{FormatRegistry, ImportMode, Importer};
use serde_json::{Value, json};

const MESHOPT: &str = "EXT_meshopt_compression";
const ATTRIBUTES: &str = "oAAAAAABADwAAAD//wEAPAAAAH59AAAAAAEADwAAAP//AQAPAAAAfn0AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAQADAAAA/wEAAwAAAH0AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAACAPw==";
const TRIANGLES: &str = "4fAAdodWZ3iphmWJaJgBaQAA";

fn importer() -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats).with_mode(ImportMode::Strict)
}

fn compressed_document() -> Value {
    json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": [MESHOPT],
        "extensionsRequired": [MESHOPT],
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2}]}],
        "accessors": [
            {"bufferView": 0, "type": "VEC3", "componentType": 5126, "count": 3, "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 0, "byteOffset": 12, "type": "VEC3", "componentType": 5126, "count": 3},
            {"bufferView": 1, "type": "SCALAR", "componentType": 5123, "count": 3}
        ],
        "bufferViews": [
            {"buffer": 2, "byteLength": 3072, "byteStride": 24,
                "extensions": {(MESHOPT): {"buffer": 0, "byteLength": 115, "byteStride": 24, "count": 128, "mode": "ATTRIBUTES"}}},
            {"buffer": 2, "byteOffset": 3072, "byteLength": 6,
                "extensions": {(MESHOPT): {"buffer": 1, "byteLength": 18, "byteStride": 2, "count": 3, "mode": "TRIANGLES"}}}
        ],
        "buffers": [
            {"uri": format!("data:application/octet-stream;base64,{ATTRIBUTES}"), "byteLength": 115},
            {"uri": format!("data:application/octet-stream;base64,{TRIANGLES}"), "byteLength": 18},
            {"byteLength": 3078, "extensions": {(MESHOPT): {"fallback": true}}}
        ]
    })
}

#[cfg(feature = "meshopt")]
#[test]
fn compressed_interleaved_accessors_and_triangle_indices_import() {
    let mut document = compressed_document();
    document["buffers"][2]["uri"] = json!("not-read.bin");
    document
        .as_object_mut()
        .unwrap()
        .remove("extensionsRequired");
    let bytes = serde_json::to_vec(&document).unwrap();
    let report = importer().read_bytes("mesh.gltf", &bytes).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.positions,
        baozi_core::Positions::F32(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]])
    );
    assert_eq!(
        primitive.normals.as_ref().unwrap().values,
        [[0.0, 0.0, 1.0]; 3]
    );
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
    assert_eq!(report.loaded_assets().count(), 1);
}

#[cfg(feature = "meshopt")]
#[test]
fn a_compressed_view_in_an_unselected_scene_does_not_open_its_sidecar() {
    let mut document = compressed_document();
    document["scenes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"nodes": [1]}));
    document["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"mesh": 1}));
    document["buffers"].as_array_mut().unwrap().push(json!({
        "byteLength": 115, "uri": "unselected.bin"
    }));
    let mut view = document["bufferViews"][0].clone();
    view["extensions"][MESHOPT]["buffer"] = json!(3);
    document["bufferViews"].as_array_mut().unwrap().push(view);
    let mut positions = document["accessors"][0].clone();
    positions["bufferView"] = json!(2);
    document["accessors"]
        .as_array_mut()
        .unwrap()
        .push(positions);
    document["meshes"].as_array_mut().unwrap().push(json!({
        "primitives": [{"attributes": {"POSITION": 3}}]
    }));
    let read = |doc: &Value| importer().read_bytes("mesh.gltf", &serde_json::to_vec(doc).unwrap());
    let report = read(&document).unwrap();
    assert_eq!(report.scene.meshes.len(), 1);
    assert_eq!(report.loaded_assets().count(), 1);

    document["scene"] = json!(1);
    let error = read(&document).unwrap_err();
    assert!(error.io_error().is_some(), "{error}");
}

#[cfg(feature = "meshopt")]
fn filtered_document() -> Value {
    const INSTANCING: &str = "EXT_mesh_gpu_instancing";
    const QUANTIZATION: &str = "KHR_mesh_quantization";
    // meshoptimizer v0 attribute streams with exponential, octahedral, and quaternion filters.
    let compressed = "oAABPAAAAEB/AAEgAAAAAAEMAAAAgAABIAAAAAAAAAEgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAQADxAAAA8QAAAPGgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB/f38AoAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA/38AAAAA/n/RCAYEAAAAAA==";
    let views = [
        (0, 0, 68, 3, 12, "ATTRIBUTES", "EXPONENTIAL"),
        (36, 68, 37, 3, 4, "ATTRIBUTES", "OCTAHEDRAL"),
        (48, 105, 41, 1, 8, "ATTRIBUTES", "QUATERNION"),
        (56, 146, 8, 3, 2, "INDICES", "NONE"),
    ]
    .map(|(raw, source, length, count, stride, mode, filter)| {
        let mut view = json!({
            "buffer": 1, "byteOffset": raw, "byteLength": count * stride,
            "extensions": {(MESHOPT): {
                "buffer": 0, "byteOffset": source, "byteLength": length,
                "byteStride": stride, "count": count, "mode": mode, "filter": filter
            }}
        });
        if stride == 4 {
            view["byteStride"] = json!(stride);
        }
        view
    });
    json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": [MESHOPT, INSTANCING, QUANTIZATION],
        "extensionsRequired": [MESHOPT, INSTANCING, QUANTIZATION],
        "nodes": [{"mesh": 0, "extensions": {(INSTANCING): {"attributes": {"ROTATION": 2}}}}],
        "meshes": [{"primitives": [{"mode": 5, "attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 3}]}],
        "accessors": [
            {"bufferView": 0, "type": "VEC3", "componentType": 5126, "count": 3, "min": [0.5, 0, 0], "max": [1.5, 1, 0]},
            {"bufferView": 1, "type": "VEC3", "componentType": 5120, "count": 3, "normalized": true},
            {"bufferView": 2, "type": "VEC4", "componentType": 5122, "count": 1, "normalized": true},
            {"bufferView": 3, "type": "SCALAR", "componentType": 5123, "count": 3}
        ],
        "buffers": [
            {"uri": format!("data:application/octet-stream;base64,{compressed}"), "byteLength": 154},
            {"byteLength": 62}
        ],
        "bufferViews": views
    })
}

#[cfg(feature = "meshopt")]
#[test]
fn decodes_filtered_positions_normals_and_instance_rotations_with_an_index_sequence() {
    use baozi_core::AuthoredTransform;

    let doc = filtered_document();
    let scene = importer()
        .read_bytes("filtered.gltf", &serde_json::to_vec(&doc).unwrap())
        .unwrap()
        .scene;
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(
        primitive.positions.as_f32().unwrap(),
        [[0.5, 0.0, 0.0], [1.5, 0.0, 0.0], [0.5, 1.0, 0.0]]
    );
    assert_eq!(
        primitive.normals.as_ref().unwrap().values,
        [[0.0, 0.0, -1.0]; 3]
    );
    assert_eq!(primitive.indices.as_deref(), Some(&[2, 0, 1][..]));
    let [AuthoredTransform::Trs { rotation, .. }] = scene.mesh_instances[0]
        .instance_transforms
        .as_deref()
        .unwrap()
    else {
        panic!("expected one authored TRS placement");
    };
    let [x, y, z, w] = rotation.to_array();
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    assert_eq!([x, y], [0.0, 0.0]);
    assert!((z - diagonal).abs() < 1e-4 && (w - diagonal).abs() < 1e-4);
}

#[cfg(feature = "meshopt")]
#[test]
fn only_quaternion_filtered_bounds_allow_one_signed_short_step() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    let read =
        |doc: &Value| importer().read_bytes("filtered.gltf", &serde_json::to_vec(doc).unwrap());
    let assert_bounds_error = |doc: &Value, index| {
        let error = read(doc).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("accessor {index} min/max disagrees")),
            "{error}"
        );
    };
    let mut document = filtered_document();
    // Both nonzero lanes of the decoded rotation are 23170 before normalization.
    document["accessors"][2]["min"] = json!([0, 0, 23169, 23170]);
    document["accessors"][2]["max"] = json!([0, 0, 23170, 23171]);
    assert!(read(&document).unwrap().diagnostics.is_empty());

    let mut two_steps = document.clone();
    two_steps["accessors"][2]["min"][2] = json!(23168);
    assert_bounds_error(&two_steps, 2);

    let mut octahedral = document.clone();
    octahedral["accessors"][1]["min"] = json!([0, 0, -128]);
    assert_bounds_error(&octahedral, 1);

    let mut unfiltered = document.clone();
    unfiltered["bufferViews"][2]["extensions"][MESHOPT]["filter"] = json!("NONE");
    let raw_rotation = [0i16, 0, 23170, 23170].map(i16::to_le_bytes).concat();
    let uri = unfiltered["buffers"][0]["uri"].as_str().unwrap();
    let mut source = STANDARD.decode(uri.split_once(',').unwrap().1).unwrap();
    source[138..146].copy_from_slice(&raw_rotation);
    unfiltered["buffers"][0]["uri"] = json!(format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(source)
    ));
    assert_bounds_error(&unfiltered, 2);

    // A raw sparse patch replaces the only filtered row and must match exactly.
    let mut patch = vec![0, 0];
    patch.extend(raw_rotation);
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(&patch)
    );
    document["buffers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"byteLength": patch.len(), "uri": uri}));
    document["bufferViews"].as_array_mut().unwrap().extend([
        json!({"buffer": 2, "byteLength": 1}),
        json!({"buffer": 2, "byteOffset": 2, "byteLength": 8}),
    ]);
    document["accessors"][2]["sparse"] = json!({"count": 1,
        "indices": {"bufferView": 4, "componentType": 5121}, "values": {"bufferView": 5}});
    assert_bounds_error(&document, 2);
}

#[cfg(feature = "meshopt")]
#[test]
fn compression_and_output_share_one_budget_and_each_view_is_charged_once() {
    use baozi_core::Primitive;
    use baozi_import::{ImportErrorKind, ImportLimits};

    let mut document = compressed_document();
    let decoded = (std::mem::size_of::<Primitive>() + 3078 + 84) as u64;
    let input_bytes = serde_json::to_vec(&document).unwrap().len() as u64;
    let total = input_bytes + 115 + 18 + decoded;
    let run = |doc: &Value, maximum| {
        importer()
            .with_limits(ImportLimits::default().with_max_total_bytes(maximum))
            .read_bytes("mesh.gltf", &serde_json::to_vec(doc).unwrap())
    };
    run(&document, total).unwrap();
    let error = run(&document, total - 1).unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { resource: "glTF decoded bytes", maximum, actual }
                if *maximum == total - 1 && *actual == total
        ),
        "{error}"
    );

    document["buffers"][0]["uri"] = json!("not-read.bin");
    let error = run(&document, 2048).unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "glTF decoded bytes",
                maximum: 2048,
                ..
            }
        ),
        "{error}"
    );
}

#[cfg(feature = "meshopt")]
#[test]
fn malformed_compressed_layouts_and_fallback_roles_are_rejected() {
    let run = |doc: &Value| {
        importer()
            .read_bytes("mesh.gltf", &serde_json::to_vec(doc).unwrap())
            .unwrap_err()
    };
    let mut bad_stride = compressed_document();
    bad_stride["bufferViews"][0]["extensions"][MESHOPT]["byteStride"] = json!(12);
    assert!(run(&bad_stride).to_string().contains("layout"));

    let mut bad_source = compressed_document();
    bad_source["bufferViews"][0]["extensions"][MESHOPT]["buffer"] = json!(2);
    assert!(run(&bad_source).to_string().contains("fallback buffer"));

    let mut bad_fallback = compressed_document();
    bad_fallback["bufferViews"][0]
        .as_object_mut()
        .unwrap()
        .remove("extensions");
    assert!(run(&bad_fallback).to_string().contains("fallback buffer"));

    let mut truncated = compressed_document();
    truncated["bufferViews"][1]["extensions"][MESHOPT]["byteLength"] = json!(17);
    assert!(run(&truncated).to_string().contains(MESHOPT));
}

#[cfg(not(feature = "meshopt"))]
#[test]
fn an_optional_meshopt_view_uses_only_the_raw_fallback_when_disabled() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut document = compressed_document();
    let source = [
        0.0_f32, 0., 0., 0., 0., 1., 1., 0., 0., 0., 0., 1., 0., 1., 0., 0., 0., 1.,
    ];
    let mut raw: Vec<_> = source.into_iter().flat_map(f32::to_le_bytes).collect();
    raw.resize(3072, 0);
    raw.extend([0, 0, 1, 0, 2, 0]);
    document["buffers"][0]["uri"] = json!("not-read.bin");
    document["buffers"][2]["uri"] = json!(format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(raw)
    ));
    let read = |doc: &Value| importer().read_bytes("mesh.gltf", &serde_json::to_vec(doc).unwrap());
    let required = read(&document).unwrap_err();
    assert!(required.to_string().contains("meshopt Cargo feature"));
    document
        .as_object_mut()
        .unwrap()
        .remove("extensionsRequired");
    let scene = read(&document).unwrap().scene;
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
    assert_eq!(
        primitive.normals.as_ref().unwrap().values,
        [[0.0, 0.0, 1.0]; 3]
    );
}
