use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, Image, ImageData, ImageId, LegacyMaterial, Material,
    MetadataMap, MetadataValue, PbrMetallicRoughness, Scene, SceneSpace, ShadingModel, Texture,
    TextureBinding, TextureChannelSwizzle as Swizzle, TextureId, TextureRole, TextureTransform,
    ToonFactors, Vec2, VolumeFactors,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use crate::{ExportErrorKind, ExportMode, ExportReport, Exporter};

const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGP4DwQACfsD/fteaysAAAAASUVORK5CYII=";
const MTOON: &str = "VRMC_materials_mtoon";
const TRANSFORM: &str = "KHR_texture_transform";

fn texture_scene() -> Scene {
    Scene {
        space: SceneSpace::GLTF,
        images: vec![Image {
            data: ImageData::Encoded {
                bytes: STANDARD.decode(PNG).unwrap().into(),
                media_type: None,
                uri: None,
            },
            name: Some("pixel".into()),
            metadata: MetadataMap::new(),
        }],
        textures: vec![Texture {
            image: ImageId(0),
            sampler: None,
            name: None,
            metadata: MetadataMap::new(),
        }],
        ..Default::default()
    }
}

fn base_color() -> TextureBinding {
    TextureBinding {
        texture: TextureId(0),
        role: TextureRole::BaseColor,
        blend_op: Default::default(),
        transform: TextureTransform::IDENTITY,
        uv_set: 0,
        swizzle: Swizzle::RGBA,
        color_interpretation: ColorInterpretation::SrgbColor,
        strength: 1.0,
    }
}

fn export(scene: &Scene, mode: ExportMode) -> (Value, ExportReport) {
    let (bytes, report) = Exporter::default()
        .with_mode(mode)
        .export_to_bytes("appearance.gltf", scene)
        .unwrap();
    (serde_json::from_slice(&bytes).unwrap(), report)
}

#[test]
fn unsupported_image_does_not_shift_material_or_leave_a_dangling_binding() {
    let mut scene = texture_scene();
    scene.images.insert(
        0,
        Image {
            data: ImageData::External {
                uri: "missing.png".into(),
                media_type: None,
            },
            name: None,
            metadata: MetadataMap::new(),
        },
    );
    let mut texture = scene.textures[0].clone();
    texture.image = ImageId(1);
    scene.textures.push(texture);
    scene.materials = vec![
        Material::default(),
        Material {
            bindings: vec![
                TextureBinding {
                    texture: TextureId(1),
                    swizzle: Swizzle::RGB,
                    ..base_color()
                },
                TextureBinding {
                    role: TextureRole::Occlusion,
                    swizzle: Swizzle::RED,
                    color_interpretation: ColorInterpretation::Data,
                    ..base_color()
                },
            ],
            ..Default::default()
        },
    ];
    let (doc, report) = export(&scene, ExportMode::Lenient);
    assert_eq!(
        doc["images"],
        json!([{"name":"pixel", "mimeType":"image/png", "bufferView":0}])
    );
    assert_eq!(doc["textures"], json!([{"source":0}]));
    assert_eq!(doc["materials"][0], json!({}));
    assert_eq!(
        doc["materials"][1]["pbrMetallicRoughness"]["baseColorTexture"],
        json!({"index":0})
    );
    assert!(doc["materials"][1].get("occlusionTexture").is_none());
    let buffer = doc["buffers"][0]["uri"].as_str().unwrap();
    assert_eq!(buffer.split_once(',').unwrap().1, PNG);
    assert_eq!(
        doc["bufferViews"][0],
        json!({"buffer":0, "byteLength": STANDARD.decode(PNG).unwrap().len(), "byteOffset":0})
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|warning| warning.code == "gltf.image")
    );
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("appearance.glb", &scene)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.image",
            ..
        }
    ));
}

#[test]
fn pivot_and_texture_extras_round_trip_in_their_gltf_slots() {
    let mut scene = texture_scene();
    scene.materials.push(Material {
        bindings: vec![TextureBinding {
            transform: TextureTransform {
                pivot: Vec2::new(0.25, 0.5),
                scale: Vec2::new(2.0, 0.5),
                ..TextureTransform::IDENTITY
            },
            uv_set: 2,
            ..base_color()
        }],
        metadata: MetadataMap::from([(
            "pbrMetallicRoughness".into(),
            MetadataValue::Map(MetadataMap::from([
                ("extras".into(), MetadataValue::String("pbr".into())),
                (
                    "baseColorTexture".into(),
                    MetadataValue::Map(MetadataMap::from([
                        ("extras".into(), MetadataValue::Int(17)),
                        (
                            TRANSFORM.into(),
                            MetadataValue::Map(MetadataMap::from([(
                                "extras".into(),
                                MetadataValue::Bool(true),
                            )])),
                        ),
                    ])),
                ),
            ])),
        )]),
        ..Default::default()
    });
    let (doc, report) = export(&scene, ExportMode::Strict);
    assert!(report.diagnostics.is_empty());
    assert_eq!(doc["extensionsUsed"], json!([TRANSFORM]));
    let pbr = &doc["materials"][0]["pbrMetallicRoughness"];
    assert_eq!(pbr["extras"], "pbr");
    assert_eq!(
        pbr["baseColorTexture"],
        json!({
            "index": 0, "texCoord": 2, "extras": 17,
            "extensions": {(TRANSFORM): {"offset": [-0.25, 0.25], "scale": [2.0, 0.5], "extras": true}}
        })
    );

    let binding = &mut scene.materials[0].bindings[0];
    binding.transform.pivot.x = f32::MAX;
    binding.transform.scale.x = f32::MAX;
    let (doc, report) = export(&scene, ExportMode::Lenient);
    assert!(doc.get("extensionsUsed").is_none());
    assert!(
        doc["materials"][0]["pbrMetallicRoughness"]
            .get("baseColorTexture")
            .is_none()
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|warning| warning.code == "gltf.texture_transform")
    );
}

#[test]
fn mtoon_uses_typed_textures_and_only_restores_safe_source_properties() {
    let mut scene = texture_scene();
    scene.materials.push(Material {
        shading_model: ShadingModel::Toon,
        alpha_mode: AlphaMode::Blend(BlendMode::Alpha),
        toon: Some(ToonFactors {
            outline_width: 0.125,
            ..ToonFactors::default()
        }),
        bindings: vec![TextureBinding {
            role: TextureRole::ShadeColor,
            swizzle: Swizzle::RGB,
            ..base_color()
        }],
        metadata: MetadataMap::from([(
            MTOON.into(),
            MetadataValue::Map(MetadataMap::from([
                (
                    "outlineWidthMode".into(),
                    MetadataValue::String("screenCoordinates".into()),
                ),
                (
                    "uvAnimationScrollXSpeedFactor".into(),
                    MetadataValue::Float(0.375),
                ),
                ("renderQueueOffsetNumber".into(), MetadataValue::Int(-2)),
                (
                    "shadeMultiplyTexture".into(),
                    MetadataValue::Map(MetadataMap::from([
                        ("index".into(), MetadataValue::Uint(913)),
                        ("extras".into(), MetadataValue::Bool(false)),
                    ])),
                ),
                (
                    "futureTexture".into(),
                    MetadataValue::Map(MetadataMap::from([(
                        "index".into(),
                        MetadataValue::Uint(913),
                    )])),
                ),
            ])),
        )]),
        ..Default::default()
    });
    let (doc, report) = export(&scene, ExportMode::Lenient);
    assert_eq!(doc["extensionsUsed"], json!([MTOON]));
    let toon = &doc["materials"][0]["extensions"][MTOON];
    assert_eq!(toon["specVersion"], "1.0");
    assert_eq!(toon["outlineWidthMode"], "screenCoordinates");
    assert_eq!(toon["outlineWidthFactor"], 0.125);
    assert_eq!(toon["uvAnimationScrollXSpeedFactor"], 0.375);
    assert_eq!(toon["renderQueueOffsetNumber"], -2);
    assert_eq!(
        toon["shadeMultiplyTexture"],
        json!({"index":0,"extras":false})
    );
    assert!(toon.get("futureTexture").is_none());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|warning| warning.code == "gltf.mtoon_property")
    );
}

#[test]
fn duplicate_swizzle_and_unknown_extension_losses_keep_valid_texture_slots() {
    let mut scene = texture_scene();
    scene.textures[0].metadata.insert(
        "VENDOR_alternate".into(),
        MetadataValue::String(r#"{"source":42}"#.into()),
    );
    scene.materials.push(Material {
        bindings: vec![
            base_color(),
            TextureBinding {
                uv_set: 1,
                ..base_color()
            },
            TextureBinding {
                role: TextureRole::Occlusion,
                swizzle: Swizzle::ALPHA,
                color_interpretation: ColorInterpretation::Data,
                ..base_color()
            },
        ],
        ..Default::default()
    });
    let (doc, report) = export(&scene, ExportMode::Lenient);
    assert_eq!(doc["textures"][0], json!({"source":0}));
    assert_eq!(
        doc["materials"][0],
        json!({"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}})
    );
    assert_eq!(
        report
            .diagnostics
            .into_iter()
            .map(|diag| diag.code)
            .collect::<Vec<_>>(),
        [
            "gltf.appearance_extension",
            "gltf.texture_duplicate",
            "gltf.texture_binding"
        ]
    );
}

#[test]
fn volume_and_obj_illum_zero_are_written_with_valid_extension_combinations() {
    let mut scene = texture_scene();
    scene.materials = vec![
        Material {
            volume: Some(VolumeFactors {
                thickness: 0.25,
                ..VolumeFactors::default()
            }),
            ..Default::default()
        },
        Material {
            shading_model: ShadingModel::LegacyPhong,
            legacy: Some(LegacyMaterial {
                diffuse: [0.25, 0.5, 0.75],
                ..LegacyMaterial::default()
            }),
            metadata: MetadataMap::from([("obj:illum".into(), MetadataValue::Int(0))]),
            bindings: vec![TextureBinding {
                role: TextureRole::Diffuse,
                ..base_color()
            }],
            ..Default::default()
        },
        Material {
            pbr_metallic_roughness: Some(PbrMetallicRoughness {
                metallic: 0.0,
                ..PbrMetallicRoughness::default()
            }),
            bindings: vec![TextureBinding {
                role: TextureRole::Roughness,
                swizzle: Swizzle::GREEN,
                color_interpretation: ColorInterpretation::Data,
                ..base_color()
            }],
            ..Default::default()
        },
    ];
    let (doc, report) = export(&scene, ExportMode::Strict);
    assert!(report.diagnostics.is_empty());
    let volume = &doc["materials"][0]["extensions"];
    assert_eq!(volume["KHR_materials_volume"]["thicknessFactor"], 0.25);
    assert_eq!(volume["KHR_materials_transmission"], json!({}));
    let unlit = &doc["materials"][1];
    assert_eq!(unlit["extensions"], json!({"KHR_materials_unlit":{}}));
    assert_eq!(
        unlit["pbrMetallicRoughness"]["baseColorFactor"],
        json!([0.25, 0.5, 0.75, 1.0])
    );
    assert_eq!(
        unlit["pbrMetallicRoughness"]["baseColorTexture"]["index"],
        0
    );
    let pbr = &doc["materials"][2]["pbrMetallicRoughness"];
    assert_eq!(pbr["metallicFactor"], 0.0);
    assert_eq!(pbr["metallicRoughnessTexture"]["index"], 0);
}

#[test]
fn strict_gltf_accepts_jpeg_marker_orders_and_checks_scan_and_padding() {
    // A 1x1 grayscale JFIF generated with cjpeg -grayscale -optimize.
    let jpeg = STANDARD
        .decode(concat!(
            "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8U",
            "HRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/wAALCAABAAEBAREA",
            "/8QAFAABAAAAAAAAAAAAAAAAAAAAAP/EABQQAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQEAAD8AP//Z",
        ))
        .unwrap();
    let body = jpeg.strip_suffix(b"\xff\xd9").unwrap();
    let after_jfif = &body[20..];
    let soi = &body[..2];
    let tables_first = [soi, after_jfif].concat();
    let exif_first = [
        soi,
        b"\xff\xe1\x00\x16Exif\0\0II\x2a\0\x08\0\0\0\0\0\0\0\0\0",
        after_jfif,
    ]
    .concat();
    let comment_first = [soi, b"\xff\xfe\x00\x06note", after_jfif].concat();
    let stuffed_before_scan = [soi, b"\xff\x00\x00\x02", &body[2..]].concat();
    let restart_before_scan = [soi, b"\xff\xd0\x00\x02", &body[2..]].concat();
    let sos = body
        .windows(2)
        .position(|marker| marker == b"\xff\xda")
        .unwrap();
    let scan_header = &body[..body.len() - 1]; // This fixture has one scan data byte.
    let mut wrong_sos_length = body.to_vec();
    wrong_sos_length[sos + 3] -= 1;
    let marker_fill_only = [scan_header, b"\xff"].concat();
    let cases: &[(&str, &[u8], &[u8], bool)] = &[
        ("no padding", body, b"", true),
        ("tables first", &tables_first, b"", true),
        ("Exif first", &exif_first, b"", true),
        ("comment first", &comment_first, b"", true),
        ("stuffed byte before scan", &stuffed_before_scan, b"", false),
        (
            "restart marker before scan",
            &restart_before_scan,
            b"",
            false,
        ),
        ("one zero", body, b"\0", true),
        ("two zeros", body, b"\0\0", true),
        ("three zeros", body, b"\0\0\0", true),
        ("four zeros", body, b"\0\0\0\0", false),
        ("nonzero tail", body, b"\0\x01\0", false),
        ("missing SOS", &body[..sos], b"", false),
        (
            "truncated SOS",
            &scan_header[..scan_header.len() - 1],
            b"",
            false,
        ),
        ("wrong SOS length", &wrong_sos_length, b"", false),
        ("empty scan", scan_header, b"", false),
        ("only marker fill after SOS", &marker_fill_only, b"", false),
    ];

    let mut scene = texture_scene();
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    for &(case, body, tail, accepted) in cases {
        let input = [body, b"\xff\xd9", tail].concat();
        scene.images[0].data = ImageData::Encoded {
            bytes: input.as_slice().into(),
            media_type: Some("image/jpeg".into()),
            uri: None,
        };
        let result = exporter.export_to_bytes("appearance.gltf", &scene);
        if accepted {
            let (bytes, report) = result.unwrap_or_else(|error| panic!("{case}: {error}"));
            let doc: Value = serde_json::from_slice(&bytes).unwrap();
            assert!(report.diagnostics.is_empty(), "{case}");
            assert_eq!(doc["images"][0]["mimeType"], "image/jpeg", "{case}");
            assert_eq!(doc["images"][0]["bufferView"], 0, "{case}");
            assert_eq!(doc["bufferViews"][0]["byteOffset"], 0, "{case}");
            assert_eq!(doc["bufferViews"][0]["byteLength"], input.len(), "{case}");
            let uri = doc["buffers"][0]["uri"].as_str().unwrap();
            let exported = STANDARD.decode(uri.split_once(',').unwrap().1).unwrap();
            assert_eq!(exported, input, "{case}");
        } else {
            let error = result.expect_err(case);
            assert!(
                matches!(
                    error.kind(),
                    ExportErrorKind::UnsupportedFeature {
                        code: "gltf.image",
                        ..
                    }
                ),
                "{case}: {error}"
            );
        }
    }
}

#[test]
fn strict_gltf_accepts_up_to_three_png_alignment_bytes() {
    let mut scene = texture_scene();
    let mut png = STANDARD.decode(PNG).unwrap();
    let exporter = Exporter::default().with_mode(ExportMode::Strict);

    for padding in 0..=4 {
        scene.images[0].data = ImageData::Encoded {
            bytes: png.as_slice().into(),
            media_type: Some("image/png".into()),
            uri: None,
        };
        let result = exporter.export_to_bytes("appearance.gltf", &scene);
        if padding == 4 {
            assert!(matches!(
                result.unwrap_err().kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "gltf.image",
                    ..
                }
            ));
        } else {
            let (bytes, report) = result.unwrap();
            assert!(report.diagnostics.is_empty());
            let doc: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(doc["images"][0]["mimeType"], "image/png");
            assert_eq!(doc["bufferViews"][0]["byteLength"], png.len());
            let uri = doc["buffers"][0]["uri"].as_str().unwrap();
            assert_eq!(
                STANDARD.decode(uri.split_once(',').unwrap().1).unwrap(),
                png
            );
        }
        png.push(0);
    }
}
