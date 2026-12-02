#![cfg(all(feature = "export", feature = "format-gltf"))]

use baozi::export::{
    ExportErrorKind, ExportMode, ExportOptions, Exporter, formats::GltfImageLayout,
};
use baozi_core::{
    AnimationTarget, ImageData, ImageId, MetadataValue, TextureBinding, TextureId, TextureRole,
};
use baozi_format_gltf::GltfImporter;
use baozi_import::{FormatRegistry, ImportMode, Importer};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

// The 4×4 lossless WebP and toktx UASTC fixtures also used by the sidecar tests.
const MODERN_TEXTURES: [(&str, &str, &str); 2] = [
    (
        "EXT_texture_webp",
        "image/webp",
        "UklGRh4AAABXRUJQVlA4TBEAAAAvA8AAAAfQsFaUtf+BiOh/AAA=",
    ),
    (
        "KHR_texture_basisu",
        "image/ktx2",
        concat!(
            "q0tUWCAyMLsNChoKAAAAAAEAAAAEAAAABAAAAAAAAAAAAAAAAQAAAAEAAAAAAAAAaAAAACwAAACUAAAAfAAA",
            "AAAAAAAAAAAAAAAAAAAAAAAQAQAAAAAAABAAAAAAAAAAEAAAAAAAAAAsAAAAAAAAAAIAKACmAQIAAwMAABAA",
            "AAAAAAAAAAB/AAAAAAAAAAAA/////xIAAABLVFhvcmllbnRhdGlvbgByZAAAACcAAABLVFh3cml0ZXIAdG9r",
            "dHggdjQuNC4yIC8gbGlia3R4IHY0LjQuMgAAMwAAAEtUWHdyaXRlclNjUGFyYW1zAC0tZW5jb2RlIHVhc3Rj",
            "IC0tdWFzdGNfcXVhbGl0eSAwAAC3Ioz1PxqsAgAAAAAAAAAA",
        ),
    ),
];
const CORE_FALLBACK: &str = "gltf.texture.core_fallback";

fn strict_importer() -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats).with_mode(ImportMode::Strict)
}

fn textured_triangle(extension: &str, mime: &str, image: &[u8]) -> (Value, Vec<u8>) {
    let floats = [
        0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, // Positions.
        0.0, 0.0, 1.0, 0.0, 0.0, 1.0, // Texture coordinates.
    ];
    let mut bin: Vec<u8> = floats.into_iter().flat_map(f32::to_le_bytes).collect();
    bin.extend_from_slice(image);
    let document = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"name": "Base color", "extensions": {(extension): {"source": 0}}}],
        "images": [{"bufferView": 2, "mimeType": mime}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 36, "byteLength": 24, "target": 34962},
            {"buffer": 0, "byteOffset": 60, "byteLength": image.len()}
        ],
        "buffers": [{"byteLength": bin.len()}],
        "extensionsUsed": [extension],
        "extensionsRequired": [extension]
    });
    (document, bin)
}

fn glb(document: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json = serde_json::to_vec(document).unwrap();
    json.resize(json.len().next_multiple_of(4), b' ');
    let bin_size = bin.len().next_multiple_of(4);
    let size = 28 + json.len() + bin_size;
    let mut encoded = b"glTF".to_vec();
    for word in [2, size as u32, json.len() as u32] {
        encoded.extend_from_slice(&word.to_le_bytes());
    }
    encoded.extend_from_slice(b"JSON");
    encoded.extend_from_slice(&json);
    encoded.extend_from_slice(&(bin_size as u32).to_le_bytes());
    encoded.extend_from_slice(b"BIN\0");
    encoded.extend_from_slice(bin);
    encoded.resize(size, 0);
    encoded
}

fn embedded_output(bytes: &[u8]) -> (Value, Vec<u8>) {
    if bytes.starts_with(b"glTF") {
        let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let json_end = 20 + json_len;
        assert_eq!(&bytes[16..20], b"JSON");
        assert_eq!(&bytes[json_end + 4..json_end + 8], b"BIN\0");
        return (
            serde_json::from_slice(&bytes[20..json_end]).unwrap(),
            bytes[json_end + 8..].to_vec(),
        );
    }
    let doc: Value = serde_json::from_slice(bytes).unwrap();
    let encoded = doc["buffers"][0]["uri"]
        .as_str()
        .unwrap()
        .strip_prefix("data:application/octet-stream;base64,")
        .unwrap();
    let bin = STANDARD.decode(encoded).unwrap();
    (doc, bin)
}

fn encoded_image(mime: &str, bytes: &[u8]) -> ImageData {
    ImageData::Encoded {
        bytes: bytes.into(),
        media_type: Some(mime.into()),
        uri: None,
    }
}

#[test]
fn embedded_modern_textures_round_trip_strict() {
    let importer = strict_importer();
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    for (extension, mime, fixture) in MODERN_TEXTURES {
        let fixture = STANDARD.decode(fixture).unwrap();
        for tail in 0..=3 {
            let mut image = fixture.clone();
            image.resize(image.len() + tail, 0);
            let (doc, bin) = textured_triangle(extension, mime, &image);
            let initial = importer
                .read_bytes("fixture.glb", &glb(&doc, &bin))
                .unwrap();
            assert!(initial.diagnostics.is_empty());
            assert_eq!(initial.scene.images[0].data, encoded_image(mime, &image));
            assert_eq!(initial.scene.textures[0].image, ImageId(0));

            for name in ["texture.gltf", "texture.glb"] {
                let (bytes, report) = exporter.export_to_bytes(name, &initial.scene).unwrap();
                assert!(report.diagnostics.is_empty());
                let (doc, bin) = embedded_output(&bytes);
                assert_eq!(doc["extensionsUsed"], json!([extension]));
                assert_eq!(doc["extensionsRequired"], json!([extension]));
                assert_eq!(
                    doc["textures"],
                    json!([{"name": "Base color", "extensions": {(extension): {"source": 0}}}])
                );
                let row = &doc["images"][0];
                assert_eq!(row["mimeType"], mime);
                assert!(row.get("uri").is_none());
                let view = &doc["bufferViews"][row["bufferView"].as_u64().unwrap() as usize];
                let offset = view["byteOffset"].as_u64().unwrap() as usize;
                assert_eq!(offset % 4, 0);
                assert_eq!(view["byteLength"], image.len());
                assert_eq!(&bin[offset..offset + image.len()], image);

                let copy = importer.read_bytes(name, &bytes).unwrap();
                assert!(copy.diagnostics.is_empty());
                assert_eq!(copy.scene.images[0].data, encoded_image(mime, &image));
                assert_eq!(copy.scene.textures, initial.scene.textures);
                assert_eq!(copy.scene.materials, initial.scene.materials);
            }
        }
    }
}

#[test]
fn modern_texture_headers_and_mime_are_checked_in_both_directions() {
    let importer = strict_importer();
    let exporter = Exporter::default();
    let strict = ExportOptions::default().with_mode(ExportMode::Strict);
    for (extension, mime, fixture) in MODERN_TEXTURES {
        let image = STANDARD.decode(fixture).unwrap();
        let (doc, bin) = textured_triangle(extension, mime, &image);
        let mut without_extension = doc.clone();
        without_extension["textures"][0] = json!({"source": 0});
        let error = importer
            .read_bytes("invalid.glb", &glb(&without_extension, &bin))
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("requires its glTF texture extension"),
            "{error}"
        );
        let mut scene = importer
            .read_bytes("fixture.glb", &glb(&doc, &bin))
            .unwrap()
            .scene;
        let mut bad_header = image.clone();
        if mime == "image/webp" {
            // This fixture's odd-sized VP8L chunk ends in a required zero pad byte.
            *bad_header.last_mut().unwrap() = 1;
        } else {
            bad_header[20] = 5; // KHR_texture_basisu requires dimensions divisible by four.
        }
        let extra_zero = [image.as_slice(), &[0; 4]].concat();
        let extra_nonzero = [image.as_slice(), &[1]].concat();
        for (mime, bytes, import_error, export_code) in [
            (mime, &bad_header[..], "header", "gltf.image"),
            // The GLB BIN chunk supplies zero alignment after this truncated view.
            (mime, &image[..image.len() - 1], "header", "gltf.image"),
            (mime, &extra_zero[..], "header", "gltf.image"),
            (mime, &extra_nonzero[..], "header", "gltf.image"),
            ("image/png", &image[..], "declares", "gltf.image_mime"),
        ] {
            let (doc, bin) = textured_triangle(extension, mime, bytes);
            let error = importer
                .read_bytes("invalid.glb", &glb(&doc, &bin))
                .unwrap_err();
            assert!(error.to_string().contains(import_error), "{error}");

            scene.images[0].data = encoded_image(mime, bytes);
            for storage in [
                GltfImageLayout::EmbeddedInBuffer,
                GltfImageLayout::SeparateFiles,
            ] {
                let error = exporter
                    .export_to_memory_with(
                        "invalid.glb",
                        &scene,
                        &strict.clone().with_option(storage),
                    )
                    .unwrap_err();
                assert!(
                    matches!(error.kind(), ExportErrorKind::UnsupportedFeature { code, .. } if *code == export_code),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn extended_webp_requires_a_nonempty_image_chunk_inside_riff() {
    let (extension, mime, fixture) = MODERN_TEXTURES[0];
    let simple = STANDARD.decode(fixture).unwrap();
    let canvas = b"VP8X\x0a\0\0\0\0\0\0\0\x03\0\0\x03\0\0";
    let riff = |chunks: &[&[u8]]| {
        let mut image = b"RIFF\0\0\0\0WEBP".to_vec();
        for chunk in chunks {
            image.extend_from_slice(chunk);
        }
        let length = (image.len() as u32) - 8;
        image[4..8].copy_from_slice(&length.to_le_bytes());
        image
    };
    let importer = strict_importer();
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let extended = riff(&[canvas, &simple[12..]]);
    let (doc, bin) = textured_triangle(extension, mime, &extended);
    let mut scene = importer
        .read_bytes("extended.glb", &glb(&doc, &bin))
        .unwrap()
        .scene;
    assert_eq!(scene.images[0].data, encoded_image(mime, &extended));
    exporter.export_to_bytes("extended.glb", &scene).unwrap();

    let mut animated_canvas = *canvas;
    animated_canvas[8] = 0x02;
    let animation = b"ANIM\x06\0\0\0\0\0\0\0\0\0";
    let animation_frame = |subchunks: &[u8]| {
        let mut frame = b"ANMF\0\0\0\0".to_vec();
        frame.extend_from_slice(&[0, 0, 0, 0, 0, 0, 3, 0, 0, 3, 0, 0, 1, 0, 0, 0]);
        frame.extend_from_slice(subchunks);
        let length = (frame.len() as u32) - 8;
        frame[4..8].copy_from_slice(&length.to_le_bytes());
        frame
    };
    let frame = animation_frame(&simple[12..]);
    let animated = riff(&[&animated_canvas, animation, &frame]);
    let (doc, bin) = textured_triangle(extension, mime, &animated);
    let report = importer
        .read_bytes("animated.glb", &glb(&doc, &bin))
        .unwrap();
    assert_eq!(report.scene.images[0].data, encoded_image(mime, &animated));
    exporter
        .export_to_bytes("animated.glb", &report.scene)
        .unwrap();

    let shell = riff(&[canvas]);
    let empty_payload = riff(&[canvas, b"VP8L\0\0\0\0"]);
    let outside_riff = [shell.as_slice(), &simple[12..]].concat();
    let invalid_frames = [b"".as_slice(), b"VP8L\0\0\0\0", b"VP8L\x02\0\0\0"]
        .into_iter()
        .map(|subchunks| {
            riff(&[
                &animated_canvas,
                animation,
                &animation_frame(subchunks),
                &frame,
            ])
        });
    for image in [shell, empty_payload, outside_riff]
        .into_iter()
        .chain(invalid_frames)
    {
        let (doc, bin) = textured_triangle(extension, mime, &image);
        let error = importer
            .read_bytes("invalid.glb", &glb(&doc, &bin))
            .unwrap_err();
        assert!(error.to_string().contains("invalid WebP header"), "{error}");
        scene.images[0].data = encoded_image(mime, &image);
        let error = exporter.export_to_bytes("invalid.glb", &scene).unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "gltf.image",
                ..
            }
        ));
    }
}

#[test]
fn basis_ktx2_color_encoding_follows_each_binding_even_when_the_image_is_shared() {
    let (extension, mime, fixture) = MODERN_TEXTURES[1];
    let mut image = STANDARD.decode(fixture).unwrap();
    let dfd_offset = u32::from_le_bytes(image[48..52].try_into().unwrap()) as usize;
    let strict_import = strict_importer();
    let lenient_import = strict_importer().with_mode(ImportMode::Lenient);
    let strict_export = Exporter::default().with_mode(ExportMode::Strict);
    let lenient_export = Exporter::default().with_mode(ExportMode::Lenient);
    let (doc, bin) = textured_triangle(extension, mime, &image);
    let scene = strict_import
        .read_bytes("texture.glb", &glb(&doc, &bin))
        .unwrap()
        .scene;

    for normal_texture in [0, 1] {
        let mut scene = scene.clone();
        if normal_texture == 1 {
            scene.textures.push(scene.textures[0].clone());
        }
        scene.materials[0].bindings.push(TextureBinding::new(
            TextureRole::Normal,
            TextureId(normal_texture),
        ));
        for (primaries, transfer, missing, retained) in [
            (1, 2, TextureRole::Normal, TextureRole::BaseColor),
            (0, 1, TextureRole::BaseColor, TextureRole::Normal),
        ] {
            image[dfd_offset + 13] = primaries;
            image[dfd_offset + 14] = transfer;
            let (mut doc, bin) = textured_triangle(extension, mime, &image);
            if normal_texture == 1 {
                let texture = doc["textures"][0].clone();
                doc["textures"].as_array_mut().unwrap().push(texture);
            }
            doc["materials"][0]["normalTexture"] = json!({"index": normal_texture});
            let input = glb(&doc, &bin);
            let error = strict_import.read_bytes("texture.glb", &input).unwrap_err();
            assert!(
                error.to_string().contains("KTX2 DFD transfer function"),
                "{error}"
            );
            assert!(
                error.to_string().contains(&format!("{missing:?}")),
                "{error}"
            );

            let report = lenient_import.read_bytes("texture.glb", &input).unwrap();
            assert_eq!(report.diagnostics.len(), 1);
            assert_eq!(report.diagnostics[0].code, "gltf-texture-transfer");
            let bindings = &report.scene.materials[0].bindings;
            assert_eq!(bindings.len(), 1);
            assert_eq!(bindings[0].role, retained);
            assert_eq!(report.scene.images[0].data, encoded_image(mime, &image));

            scene.images[0].data = encoded_image(mime, &image);
            let error = strict_export
                .export_to_bytes("texture.glb", &scene)
                .unwrap_err();
            assert!(matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "gltf.texture_transfer",
                    ..
                }
            ));
            let (bytes, report) = lenient_export
                .export_to_bytes("texture.glb", &scene)
                .unwrap();
            assert_eq!(report.diagnostics.len(), 1);
            assert_eq!(report.diagnostics[0].code, "gltf.texture_transfer");
            let copy = strict_import.read_bytes("texture.glb", &bytes).unwrap();
            assert!(copy.diagnostics.is_empty());
            let bindings = &copy.scene.materials[0].bindings;
            assert_eq!(bindings.len(), 1);
            assert_eq!(bindings[0].role, retained);
        }
    }
}

#[test]
fn basis_ktx2_rejects_wrong_primaries_with_the_right_transfer() {
    let (extension, mime, fixture) = MODERN_TEXTURES[1];
    let mut image = STANDARD.decode(fixture).unwrap();
    let dfd_offset = u32::from_le_bytes(image[48..52].try_into().unwrap()) as usize;
    let importer = strict_importer();
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    for (role, valid_primaries, wrong_primaries, transfer) in [
        (TextureRole::BaseColor, 1, 0, 2),
        (TextureRole::Normal, 0, 1, 1),
    ] {
        image[dfd_offset + 14] = transfer;
        image[dfd_offset + 13] = valid_primaries;
        let (mut doc, bin) = textured_triangle(extension, mime, &image);
        if role == TextureRole::Normal {
            doc["materials"][0] = json!({"normalTexture": {"index": 0}});
        }
        let mut scene = importer
            .read_bytes("texture.glb", &glb(&doc, &bin))
            .unwrap()
            .scene;
        assert_eq!(scene.materials[0].bindings[0].role, role);
        image[dfd_offset + 13] = wrong_primaries;
        let mut bin = bin;
        bin[60..].copy_from_slice(&image);
        let error = importer
            .read_bytes("texture.glb", &glb(&doc, &bin))
            .unwrap_err();
        assert!(error.to_string().contains("color primaries"), "{error}");

        scene.images[0].data = encoded_image(mime, &image);
        let error = exporter.export_to_bytes("texture.glb", &scene).unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "gltf.texture_transfer",
                ..
            }
        ));
    }
}

#[test]
fn a_dropped_ktx2_binding_also_drops_its_texture_animation_pointer() {
    const POINTER: &str = "KHR_animation_pointer";
    const ROUGHNESS: &str = "/materials/0/pbrMetallicRoughness/roughnessFactor";
    let (extension, mime, fixture) = MODERN_TEXTURES[1];
    let image = STANDARD.decode(fixture).unwrap();
    let (mut doc, mut bin) = textured_triangle(extension, mime, &image);
    let offset = bin.len();
    bin.extend(
        [0.0_f32, 1.0, 0.25, 0.75]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    doc["bufferViews"].as_array_mut().unwrap().extend([
        json!({"buffer": 0, "byteOffset": offset, "byteLength": 8}),
        json!({"buffer": 0, "byteOffset": offset + 8, "byteLength": 8}),
    ]);
    doc["accessors"].as_array_mut().unwrap().extend([
        json!({"bufferView": 3, "count": 2, "type": "SCALAR", "componentType": 5126, "min": [0], "max": [1]}),
        json!({"bufferView": 4, "count": 2, "type": "SCALAR", "componentType": 5126}),
    ]);
    doc["materials"][0]["normalTexture"] = json!({"index": 0, "scale": 0.5});
    doc["extensionsUsed"] = json!([extension, POINTER]);
    let channels = ["/materials/0/normalTexture/scale", ROUGHNESS].map(|pointer| json!({
        "sampler": 0, "target": {"path": "pointer", "extensions": {(POINTER): {"pointer": pointer}}}
    }));
    doc["animations"] = json!([{
        "samplers": [{"input": 2, "output": 3}],
        "channels": channels
    }]);

    let report = strict_importer()
        .with_mode(ImportMode::Lenient)
        .read_bytes("animated.glb", &glb(&doc, &bin))
        .unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .map(|row| row.code)
            .collect::<Vec<_>>(),
        ["gltf-texture-transfer", "gltf-animation-pointer"]
    );
    let channels = &report.scene.animations[0].channels;
    assert_eq!(channels.len(), 1);
    assert_eq!(
        channels[0].target,
        AnimationTarget::Pointer(ROUGHNESS.into())
    );
}

#[test]
fn strict_export_reports_discarded_core_texture_fallback() {
    let (extension, mime, fixture) = MODERN_TEXTURES[0];
    let image = STANDARD.decode(fixture).unwrap();
    let (mut doc, bin) = textured_triangle(extension, mime, &image);
    doc["images"]
        .as_array_mut()
        .unwrap()
        .push(json!({"uri": "unavailable.png"}));
    doc["textures"][0]["source"] = json!(1);
    doc["textures"][0]["extras"] = json!({(CORE_FALLBACK): "authored extras"});
    let importer = strict_importer();
    let initial = importer
        .read_bytes("fallback.glb", &glb(&doc, &bin))
        .unwrap();
    assert_eq!(initial.scene.images.len(), 1);
    assert_eq!(initial.scene.images[0].data, encoded_image(mime, &image));
    assert_eq!(
        initial.scene.textures[0].metadata[CORE_FALLBACK],
        MetadataValue::Uint(1)
    );

    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let error = exporter
        .export_to_bytes("texture.glb", &initial.scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.texture_fallback",
            ..
        }
    ));
    let (bytes, report) = exporter
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("texture.gltf", &initial.scene)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf.texture_fallback");
    let (exported, _) = embedded_output(&bytes);
    assert_eq!(
        exported["textures"][0],
        json!({
            "name": "Base color",
            "extensions": {(extension): {"source": 0}},
            "extras": {(CORE_FALLBACK): "authored extras"}
        })
    );
    let copy = importer.read_bytes("texture.gltf", &bytes).unwrap();
    assert!(!copy.scene.textures[0].metadata.contains_key(CORE_FALLBACK));

    doc["textures"][0]["source"] = json!(2);
    let error = importer
        .read_bytes("fallback.glb", &glb(&doc, &bin))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("texture 0 core fallback") && error.contains("out of range"),
        "{error}"
    );
}
