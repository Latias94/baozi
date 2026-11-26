use baozi_core::{AuthoredTransform, MetadataValue, NodeId, TopologyKind};
use baozi_format_gltf::GltfImporter;
use baozi_import::{FormatRegistry, ImportErrorKind, ImportMode, Importer};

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
    formats.register(GltfImporter).unwrap();
    Importer::new(formats).with_mode(mode)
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
        .with_limits(baozi_import::ImportLimits {
            max_vertices: 1,
            ..Default::default()
        })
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
