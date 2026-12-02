use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi_core::{Positions, TexcoordValues, TopologyKind};
use baozi_format_gltf::{
    DracoAccessorShape, DracoComponentType, DracoDecodeRequest, DracoDecodedAccessor,
    DracoDecodedPrimitive, DracoDecoder, GltfExtensionContext, GltfExtensionHost,
    GltfExtensionSite, GltfImportExtension, GltfImporter, GltfOptions, GltfSceneSelection,
};
use baozi_import::{
    FormatRegistry, ImportError, ImportErrorKind, ImportLimits, ImportMode, ImportReport, Importer,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

const DRACO: &str = "KHR_draco_mesh_compression";
const COMPRESSED: &[u8] = b"mock";
const POSITIONS: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
const TEXCOORDS: [[f32; 2]; 3] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
const COLORS: [[u8; 4]; 3] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];

fn data_uri(bytes: &[u8]) -> String {
    format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(bytes)
    )
}

fn floats<const LANES: usize>(rows: [[f32; LANES]; 3]) -> Vec<u8> {
    rows.into_iter()
        .flatten()
        .flat_map(f32::to_le_bytes)
        .collect()
}

fn document(required: bool) -> Value {
    let mut document = json!({
        "asset": {"version": "2.0"}, "extensionsUsed": [DRACO],
        "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "buffers": [
            {"uri": data_uri(COMPRESSED), "byteLength": COMPRESSED.len()},
            {"uri": data_uri(&floats(TEXCOORDS)), "byteLength": 24}
        ],
        "bufferViews": [{"buffer": 0, "byteLength": COMPRESSED.len()}, {"buffer": 1, "byteLength": 24}],
        "accessors": [
            {"type": "VEC3", "componentType": 5126, "count": 3, "min": [0, 0, 0], "max": [1, 1, 0]},
            {"type": "SCALAR", "componentType": 5121, "count": 3},
            {"type": "VEC2", "componentType": 5126, "count": 3, "bufferView": 1},
            {"type": "VEC4", "componentType": 5121, "normalized": true, "count": 3}
        ],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0, "TEXCOORD_0": 2, "COLOR_0": 3},
            "indices": 1,
            "extensions": {(DRACO): {"bufferView": 0, "attributes": {"POSITION": 17, "COLOR_0": 42}}}
        }]}]
    });
    if required {
        document["extensionsRequired"] = json!([DRACO]);
    }
    document
}

fn add_view(document: &mut Value, bytes: &[u8]) -> usize {
    let buffers = document["buffers"].as_array_mut().unwrap();
    let buffer = buffers.len();
    buffers.push(json!({"uri": data_uri(bytes), "byteLength": bytes.len()}));
    let views = document["bufferViews"].as_array_mut().unwrap();
    let view = views.len();
    views.push(json!({"buffer": buffer, "byteLength": bytes.len()}));
    view
}

fn add_fallback(document: &mut Value) {
    for (accessor, bytes) in [
        (0, floats(POSITIONS)),
        (1, vec![0, 1, 2]),
        (3, COLORS.into_iter().flatten().collect()),
    ] {
        let view = add_view(document, &bytes);
        document["accessors"][accessor]["bufferView"] = json!(view);
    }
}

fn importer() -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats).with_mode(ImportMode::Strict)
}

fn read(importer: &Importer, document: &Value) -> Result<ImportReport, ImportError> {
    importer.read_bytes("draco.gltf", &serde_json::to_vec(document).unwrap())
}

struct Decoder<F>(F);

impl<F> DracoDecoder for Decoder<F>
where
    F: Fn(DracoDecodeRequest<'_>) -> Result<DracoDecodedPrimitive, ImportError> + Send + Sync,
{
    fn decode(
        &self,
        request: DracoDecodeRequest<'_>,
    ) -> Result<DracoDecodedPrimitive, ImportError> {
        (self.0)(request)
    }
}

fn with_decoder(
    decode: impl Fn(DracoDecodeRequest<'_>) -> Result<DracoDecodedPrimitive, ImportError>
    + Send
    + Sync
    + 'static,
) -> Importer {
    importer().with_option(GltfOptions::default().with_draco_decoder(Decoder(decode)))
}

fn decoded(request: DracoDecodeRequest<'_>) -> DracoDecodedPrimitive {
    DracoDecodedPrimitive::new(
        request
            .attributes
            .iter()
            .map(|attribute| {
                let bytes = match attribute.semantic {
                    "COLOR_0" => COLORS.into_iter().flatten().collect(),
                    "POSITION" => floats(POSITIONS),
                    "TEXCOORD_0" | "TEXCOORD_1" => floats(TEXCOORDS),
                    name => panic!("unexpected requested attribute {name}"),
                };
                (
                    attribute.semantic.to_owned(),
                    DracoDecodedAccessor::new(attribute.accessor.format, bytes),
                )
            })
            .collect(),
        request
            .indices
            .map(|accessor| DracoDecodedAccessor::new(accessor.format, vec![0, 1, 2])),
    )
}

#[test]
fn extension_accessors_distinguish_draco_data_from_plain_accessors() {
    struct Extension(usize);
    impl GltfImportExtension for Extension {
        fn name(&self) -> &'static str {
            "VENDOR_accessor"
        }
        fn hosts(&self) -> &'static [GltfExtensionHost] {
            &[GltfExtensionHost::Document]
        }
        fn read(
            &self,
            _: GltfExtensionSite,
            _: &str,
            ctx: &mut GltfExtensionContext<'_, '_>,
        ) -> Result<Option<baozi_core::MetadataValue>, ImportError> {
            assert_eq!(
                ctx.read_accessor::<2>(2, 3)?,
                TEXCOORDS.map(|row| row.map(f64::from))
            );
            if let Some(mesh) = ctx.mesh_id(0) {
                assert_eq!(
                    ctx.scene()[mesh].primitives[0].positions,
                    Positions::F32(POSITIONS.into())
                );
            }
            match self.0 {
                0 => {
                    ctx.read_accessor::<3>(0, 3)?;
                }
                1 => {
                    ctx.read_accessor::<1>(1, 3)?;
                }
                _ => unreachable!(),
            }
            Ok(None)
        }
    }
    let mut source = document(true);
    add_fallback(&mut source);
    source["extensionsUsed"] = json!([DRACO, "VENDOR_accessor"]);
    source["extensions"] = json!({"VENDOR_accessor": {}});
    source["scenes"] = json!([{"nodes":[0]}, {"nodes":[1]}]);
    source["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"plain"}));
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        for (scene, accessor) in [(0, 0), (1, 0), (1, 1)] {
            let importer = importer().with_mode(mode).with_option(
                GltfOptions::default()
                    .with_scene_selection(GltfSceneSelection::Index(scene))
                    .with_draco_decoder(Decoder(move |request: DracoDecodeRequest<'_>| {
                        assert_eq!(scene, 0, "the unselected mesh must never be decoded");
                        Ok(decoded(request))
                    }))
                    .with_extension(Extension(accessor)),
            );
            let error = read(&importer, &source).unwrap_err();
            assert!(
                error.to_string().contains("Draco-mapped accessors"),
                "{error}"
            );
        }
    }
}

#[test]
fn required_decoder_receives_exact_accessor_layouts_and_merges_plain_attributes() {
    let importer = with_decoder(|request| {
        assert_eq!(request.compressed, COMPRESSED);
        assert_eq!(request.topology, TopologyKind::Triangles);
        assert_eq!(request.vertex_count, 3);
        assert_eq!(request.max_output_bytes, 51);
        let [color, position] = request.attributes else {
            panic!("expected just the two compressed attributes");
        };
        assert_eq!((color.semantic, color.id), ("COLOR_0", 42));
        assert_eq!(color.accessor.format.component_type, DracoComponentType::U8);
        assert_eq!(color.accessor.format.shape, DracoAccessorShape::Vec4);
        assert!(color.accessor.format.normalized);
        assert_eq!((color.accessor.count, color.accessor.byte_len), (3, 12));
        assert_eq!((position.semantic, position.id), ("POSITION", 17));
        assert_eq!(
            position.accessor.format.component_type,
            DracoComponentType::F32
        );
        assert_eq!(
            (position.accessor.count, position.accessor.byte_len),
            (3, 36)
        );
        assert_eq!(position.accessor.format.shape, DracoAccessorShape::Vec3);
        assert!(!position.accessor.format.normalized);
        let indices = request.indices.unwrap();
        assert_eq!(indices.format.shape, DracoAccessorShape::Scalar);
        assert_eq!(indices.format.component_type, DracoComponentType::U8);
        assert!(!indices.format.normalized);
        assert_eq!((indices.count, indices.byte_len), (3, 3));
        Ok(decoded(request))
    });
    let report = read(&importer, &document(true)).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(primitive.positions, Positions::F32(POSITIONS.to_vec()));
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
    assert_eq!(
        primitive.texcoords[0].values,
        TexcoordValues::Vec2(TEXCOORDS.to_vec())
    );
    assert_eq!(
        primitive.colors[0].values,
        COLORS.map(|row| row.map(|channel| f32::from(channel) / 255.0))
    );
}

#[test]
fn configured_decoder_ignores_fallback_views_and_honors_nonindexed_strip() {
    let mut document = document(false);
    add_fallback(&mut document);
    document["buffers"][2]["uri"] = json!("missing-position-fallback.bin");
    document["buffers"][4]["uri"] = json!("missing-color-fallback.bin");
    let primitive = document["meshes"][0]["primitives"][0]
        .as_object_mut()
        .unwrap();
    primitive.remove("indices");
    primitive.insert("mode".into(), json!(5));
    let importer = with_decoder(|request| {
        assert_eq!(request.topology, TopologyKind::TriangleStrip);
        assert!(request.indices.is_none());
        Ok(decoded(request))
    });
    let report = read(&importer, &document).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(primitive.positions, Positions::F32(POSITIONS.to_vec()));
    assert!(primitive.indices.is_none());
}

#[test]
fn shared_draco_id_preserves_distinct_attribute_semantics() {
    let mut document = document(true);
    let primitive = &mut document["meshes"][0]["primitives"][0];
    primitive["attributes"]["TEXCOORD_1"] = json!(2);
    primitive["extensions"][DRACO]["attributes"]["TEXCOORD_0"] = json!(31);
    primitive["extensions"][DRACO]["attributes"]["TEXCOORD_1"] = json!(31);
    document["accessors"][2]
        .as_object_mut()
        .unwrap()
        .remove("bufferView");
    let importer = with_decoder(|request| {
        assert_eq!(request.max_output_bytes, 99);
        let aliases: Vec<_> = request
            .attributes
            .iter()
            .filter(|attribute| attribute.id == 31)
            .map(|attribute| attribute.semantic)
            .collect();
        assert_eq!(aliases, ["TEXCOORD_0", "TEXCOORD_1"]);
        Ok(decoded(request))
    });
    let report = read(&importer, &document).unwrap();
    let texcoords = &report.scene.meshes[0].primitives[0].texcoords;
    assert_eq!(texcoords.len(), 2);
    for channel in texcoords {
        assert_eq!(channel.values, TexcoordValues::Vec2(TEXCOORDS.to_vec()));
    }
}

#[test]
fn decoded_draco_data_is_the_base_for_sparse_accessor_overrides() {
    let mut document = document(true);
    let indices = add_view(&mut document, &[1]);
    let values: Vec<_> = [2.0f32, 0.0, 0.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let values = add_view(&mut document, &values);
    document["accessors"][0]["sparse"] = json!({
        "count": 1, "indices": {"bufferView": indices, "componentType": 5121},
        "values": {"bufferView": values}
    });
    document["accessors"][0]["max"] = json!([2, 1, 0]);
    let report = read(&with_decoder(|request| Ok(decoded(request))), &document).unwrap();
    let mut expected = POSITIONS;
    expected[1][0] = 2.0;
    assert_eq!(
        report.scene.meshes[0].primitives[0].positions,
        Positions::F32(expected.to_vec())
    );
}

#[test]
fn optional_draco_falls_back_without_opening_the_compressed_buffer() {
    let mut document = document(false);
    add_fallback(&mut document);
    document["buffers"][0]["uri"] = json!("missing-compressed.bin");
    let report = read(&importer(), &document).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(primitive.positions, Positions::F32(POSITIONS.to_vec()));
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
}

#[test]
fn sparse_data_is_valid_fallback_but_the_compressed_view_is_not() {
    let mut document = document(false);
    add_fallback(&mut document);
    document["buffers"][0]["uri"] = json!("missing-compressed.bin");
    let indices = add_view(&mut document, &[1, 2]);
    let values: Vec<_> = POSITIONS[1..]
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let values = add_view(&mut document, &values);
    let position = document["accessors"][0].as_object_mut().unwrap();
    position.remove("bufferView");
    position.insert(
        "sparse".into(),
        json!({
            "count": 2, "indices": {"bufferView": indices, "componentType": 5121},
            "values": {"bufferView": values}
        }),
    );
    let report = read(&importer(), &document).unwrap();
    assert_eq!(
        report.scene.meshes[0].primitives[0].positions,
        Positions::F32(POSITIONS.to_vec())
    );

    document["accessors"][3]["bufferView"] = json!(0);
    let error = read(&importer(), &document).unwrap_err();
    assert!(error.to_string().contains("with_draco_decoder"), "{error}");
}

#[test]
fn required_or_placeholder_draco_reports_the_missing_decoder() {
    let mut backed = document(false);
    add_fallback(&mut backed);
    let mut required = backed.clone();
    required["extensionsRequired"] = json!([DRACO]);
    let error = read(&importer(), &required).unwrap_err();
    assert!(error.to_string().contains("with_draco_decoder"), "{error}");

    backed["accessors"][0]
        .as_object_mut()
        .unwrap()
        .remove("bufferView");
    let error = read(&importer(), &backed).unwrap_err();
    assert!(error.to_string().contains("with_draco_decoder"), "{error}");
}

#[test]
fn configured_decoder_failure_does_not_silently_switch_to_fallback() {
    let mut document = document(false);
    add_fallback(&mut document);
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let importer =
            with_decoder(|_| Err(ImportError::invalid_data("decoder rejected the stream")))
                .with_mode(mode);
        let error = read(&importer, &document).unwrap_err();
        assert!(
            error.to_string().contains("decoder rejected the stream"),
            "{error}"
        );
    }
}

#[test]
fn full_draco_payload_is_charged_before_reading_or_calling_the_decoder() {
    let mut document = document(true);
    document["buffers"][0]["uri"] = json!("missing-compressed.bin");
    for accessor in [0, 2, 3] {
        document["accessors"][accessor]["count"] = json!(300);
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let importer = with_decoder({
        let calls = Arc::clone(&calls);
        move |request| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(decoded(request))
        }
    })
    .with_limits(ImportLimits::default().with_max_total_bytes(2048));
    let error = read(&importer, &document).unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { resource: "glTF decoded bytes", maximum: 2048, actual }
                if *actual >= 4803
        ),
        "{error}"
    );
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn malformed_advertised_accessors_are_rejected_before_decode() {
    let cases = [
        (
            "/meshes/0/primitives/0/extensions/KHR_draco_mesh_compression/attributes",
            json!({"POSITION": 17, "_MISSING": 42}),
            "is not declared on the glTF primitive",
        ),
        (
            "/meshes/0/primitives/0/attributes/COLOR_0",
            json!(4),
            "accessor index",
        ),
        (
            "/accessors/3/type",
            json!("VEC2"),
            "wrong count or encoding",
        ),
        ("/accessors/3/count", json!(2), "wrong count or encoding"),
        (
            "/accessors/1/componentType",
            json!(5126),
            "invalid glTF index encoding",
        ),
        (
            "/accessors/0/min",
            json!([0, 0]),
            "invalid accessor min/max",
        ),
    ];
    for (pointer, value, expected) in cases {
        let mut document = document(true);
        *document.pointer_mut(pointer).unwrap() = value;
        let importer = with_decoder(|_| panic!("invalid accessor reached the decoder"));
        let error = read(&importer, &document).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn malformed_decoder_outputs_are_rejected_before_becoming_geometry() {
    type Corrupt = fn(&mut DracoDecodedPrimitive);
    let cases: [(&str, Corrupt); 10] = [
        ("attribute", |output| {
            output.attributes.remove("COLOR_0");
        }),
        ("attribute", |output| {
            let color = output.attributes.remove("COLOR_0").unwrap();
            output.attributes.insert("_UNEXPECTED".into(), color);
        }),
        ("encoding", |output| {
            output
                .attributes
                .get_mut("COLOR_0")
                .unwrap()
                .format
                .normalized = false;
        }),
        ("length", |output| {
            output.attributes.get_mut("POSITION").unwrap().bytes.pop();
        }),
        ("indices", |output| {
            output.indices = None;
        }),
        ("length", |output| {
            output.indices.as_mut().unwrap().bytes.push(0);
        }),
        ("out of range", |output| {
            output.indices.as_mut().unwrap().bytes[2] = 3;
        }),
        ("restart value", |output| {
            output.indices.as_mut().unwrap().bytes[2] = 255;
        }),
        ("non-finite", |output| {
            output.attributes.get_mut("POSITION").unwrap().bytes[..4]
                .copy_from_slice(&f32::NAN.to_le_bytes());
        }),
        ("min/max disagrees", |output| {
            output.attributes.get_mut("POSITION").unwrap().bytes[..4]
                .copy_from_slice(&2.0f32.to_le_bytes());
        }),
    ];
    for (expected, corrupt) in cases {
        let importer = with_decoder(move |request| {
            let mut output = decoded(request);
            corrupt(&mut output);
            Ok(output)
        });
        let error = read(&importer, &document(true)).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn stale_draco_extrema_are_diagnostic_only_in_lenient_mode() {
    let mut source = document(true);
    source["accessors"][0]["max"] = json!([1.5, 1.5, 0.5]);
    source["accessors"][1]["min"] = json!([0]);
    source["accessors"][1]["max"] = json!([1]);
    let importer = with_decoder(|request| Ok(decoded(request)));
    let error = read(&importer, &source).unwrap_err();
    assert!(error.to_string().contains("min/max disagrees"), "{error}");

    let report = read(&importer.with_mode(ImportMode::Lenient), &source).unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    assert_eq!(primitive.positions, Positions::F32(POSITIONS.to_vec()));
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == "gltf-draco-accessor-bounds")
            .count(),
        2
    );

    let importer = with_decoder(|request| {
        let mut output = decoded(request);
        output.indices.as_mut().unwrap().bytes[2] = 3;
        Ok(output)
    })
    .with_mode(ImportMode::Lenient);
    let error = read(&importer, &source).unwrap_err();
    assert!(error.to_string().contains("out of range"), "{error}");
}

#[test]
fn optional_draco_can_fall_back_to_viewless_zero_accessors() {
    let mut document = document(false);
    add_fallback(&mut document);
    document["buffers"][0]["uri"] = json!("missing-compressed.bin");
    document["meshes"][0]["primitives"][0]["extensions"][DRACO]["attributes"]["TEXCOORD_0"] =
        json!(9);
    document["accessors"][2] = json!({
        "type": "VEC2", "componentType": 5126, "count": 3, "min": [0, 0], "max": [0, 0]
    });
    for missing in [None, Some("min"), Some("max")] {
        if let Some(bound) = missing {
            document["accessors"][2]
                .as_object_mut()
                .unwrap()
                .remove(bound);
            document["accessors"][1]
                .as_object_mut()
                .unwrap()
                .remove("bufferView");
        }
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            let scene = read(&importer().with_mode(mode), &document).unwrap().scene;
            let primitive = &scene.meshes[0].primitives[0];
            assert_eq!(
                primitive.texcoords[0].values,
                TexcoordValues::Vec2(vec![[0.0; 2]; 3])
            );
            let indices = if missing.is_some() {
                [0, 0, 0]
            } else {
                [0, 1, 2]
            };
            assert_eq!(primitive.indices.as_deref(), Some(indices.as_slice()));
        }
    }
}
