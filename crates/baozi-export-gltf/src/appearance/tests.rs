mod spec_gloss;

use baozi_core::{
    AlphaMode, AttributeDomain, BlendMode, ColorInterpretation, Image, ImageData, ImageId,
    LegacyMaterial, LogicalMesh, Material, MetadataMap, MetadataValue, Node, PbrMetallicRoughness,
    Primitive, Scene, SceneSpace, ShadingModel, Texture, TextureBinding,
    TextureChannelSwizzle as Swizzle, TextureId, TextureRole, TextureTransform, ToonFactors,
    TopologyKind, TypedAttribute, Vec2, VolumeFactors,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use baozi_export::{ExportErrorKind, ExportMode, ExportRegistry, ExportReport, Exporter};

use crate::{GltfBufferLayout, GltfCompression, GltfExportOptions, GltfExporter, GltfImageLayout};

const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGP4DwQACfsD/fteaysAAAAASUVORK5CYII=";
// A 4×4 solid-color image encoded with toktx --encode uastc.
const UASTC_KTX2: &str = concat!(
    "q0tUWCAyMLsNChoKAAAAAAEAAAAEAAAABAAAAAAAAAAAAAAAAQAAAAEAAAAAAAAAaAAAACwAAACUAAAAfAAA",
    "AAAAAAAAAAAAAAAAAAAAAAAQAQAAAAAAABAAAAAAAAAAEAAAAAAAAAAsAAAAAAAAAAIAKACmAQIAAwMAABAA",
    "AAAAAAAAAAB/AAAAAAAAAAAA/////xIAAABLVFhvcmllbnRhdGlvbgByZAAAACcAAABLVFh3cml0ZXIAdG9r",
    "dHggdjQuNC4yIC8gbGlia3R4IHY0LjQuMgAAMwAAAEtUWHdyaXRlclNjUGFyYW1zAC0tZW5jb2RlIHVhc3Rj",
    "IC0tdWFzdGNfcXVhbGl0eSAwAAC3Ioz1PxqsAgAAAAAAAAAA",
);
const MTOON: &str = "VRMC_materials_mtoon";
const TRANSFORM: &str = "KHR_texture_transform";

fn exporter() -> Exporter {
    Exporter::new(ExportRegistry::new()).with_format(GltfExporter)
}

fn texture_scene() -> Scene {
    Scene {
        space: SceneSpace::GLTF,
        images: vec![{
            let mut image = Image::new(ImageData::Encoded {
                bytes: STANDARD.decode(PNG).unwrap().into(),
                media_type: None,
                uri: None,
            });
            image.name = Some("pixel".into());
            image
        }],
        textures: vec![Texture::new(ImageId(0))],
        ..Default::default()
    }
}

fn base_color() -> TextureBinding {
    TextureBinding::new(TextureRole::BaseColor, TextureId(0))
}

fn export(scene: &Scene, mode: ExportMode) -> (Value, ExportReport) {
    let (bytes, report) = exporter()
        .with_mode(mode)
        .export_to_bytes("appearance.gltf", scene)
        .unwrap();
    (serde_json::from_slice(&bytes).unwrap(), report)
}

#[test]
fn material_extension_diagnostics_include_nonempty_authored_names() {
    let mut scene = texture_scene();
    let mut material = Material::default();
    material.shading_model = ShadingModel::Unlit;
    material.emissive_strength = 2.0;
    scene.materials.push(material);

    for (name, location) in [
        (Some("aether_core"), "material 0 (aether_core)"),
        (Some(""), "material 0"),
        (None, "material 0"),
    ] {
        scene.materials[0].name = name.map(str::to_owned);
        let (_, report) = export(&scene, ExportMode::Lenient);
        let [diagnostic] = report.diagnostics.as_slice() else {
            panic!("{:?}", report.diagnostics);
        };
        assert_eq!(diagnostic.code, "gltf.material_extension");
        let message = format!(
            "{location} cannot use KHR_materials_emissive_strength with its glTF shading model"
        );
        assert_eq!(diagnostic.message, message);
        let error = exporter()
            .with_mode(ExportMode::Strict)
            .export_to_bytes("appearance.gltf", &scene)
            .unwrap_err();
        assert_eq!(error.code(), diagnostic.code);
        assert!(error.to_string().contains(&message));
    }
}

#[test]
fn aggregate_layout_and_compression_allow_individual_overrides() {
    let mut scene = texture_scene();
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();

    let options = GltfExportOptions::default()
        .with_buffer_layout(GltfBufferLayout::Embedded)
        .with_image_layout(GltfImageLayout::SeparateFiles)
        .with_compression(GltfCompression::Quantized);
    let (assets, report) = exporter()
        .with_mode(ExportMode::Strict)
        .with_option(options)
        .export_to_memory("layout.gltf", &scene)
        .unwrap();
    let doc: Value = serde_json::from_slice(&assets.primary).unwrap();
    assert!(
        doc["buffers"][0]["uri"]
            .as_str()
            .unwrap()
            .starts_with("data:")
    );
    assert_eq!(doc["images"][0]["uri"], "layout_image_0.png");
    assert_eq!(report.written_sidecars, ["layout_image_0.png"]);
    assert_eq!(doc["extensionsRequired"], json!(["KHR_mesh_quantization"]));

    let (assets, report) = exporter()
        .with_mode(ExportMode::Strict)
        .with_option(GltfBufferLayout::Separate)
        .with_option(GltfImageLayout::EmbeddedInBuffer)
        .with_option(GltfCompression::None)
        .with_option(options)
        .export_to_memory("layout.gltf", &scene)
        .unwrap();
    let doc: Value = serde_json::from_slice(&assets.primary).unwrap();
    assert_eq!(doc["buffers"][0]["uri"], "layout.bin");
    assert!(doc["images"][0]["bufferView"].is_u64());
    assert_eq!(report.written_sidecars, ["layout.bin"]);
    assert!(doc.get("extensionsRequired").is_none());
}

#[cfg(not(feature = "meshopt"))]
#[test]
fn requesting_meshopt_without_the_feature_reports_a_format_error() {
    let error = exporter()
        .with_option(GltfExportOptions::default().with_compression(GltfCompression::Meshopt))
        .export_to_bytes("texture.glb", &texture_scene())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.compression",
            ..
        }
    ));
}

#[test]
fn separate_images_are_owned_sidecars_for_gltf_and_glb() {
    let scene = texture_scene();
    let exporter = exporter()
        .with_mode(ExportMode::Strict)
        .with_option(GltfImageLayout::SeparateFiles);
    for name in ["floor plan.gltf", "floor plan.glb"] {
        let (assets, report) = exporter.export_to_memory(name, &scene).unwrap();
        assert_eq!(assets.primary_name, name);
        assert_eq!(report.written_sidecars, ["floor_plan_image_0.png"]);
        assert_eq!(assets.sidecars[0].1, STANDARD.decode(PNG).unwrap());
        let document = if name.ends_with(".glb") {
            let length = u32::from_le_bytes(assets.primary[12..16].try_into().unwrap()) as usize;
            assert_eq!(assets.primary.len(), 20 + length);
            &assets.primary[20..]
        } else {
            &assets.primary
        };
        let doc: Value = serde_json::from_slice(document).unwrap();
        assert_eq!(
            doc["images"],
            json!([{"name":"pixel", "uri":"floor_plan_image_0.png"}])
        );
        assert_eq!(doc["textures"], json!([{"source":0}]));
        assert!(doc.get("buffers").is_none());
    }

    let error = exporter.export_to_bytes("floor.gltf", &scene).unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "export.sidecars",
            ..
        }
    ));
}

#[test]
fn separate_modern_textures_route_through_their_required_extensions() {
    let webp = "UklGRh4AAABXRUJQVlA4TBEAAAAvA8AAAAfQsFaUtf+BiOh/AAA=";
    let mut scene = texture_scene();
    let exporter = exporter()
        .with_mode(ExportMode::Strict)
        .with_option(GltfImageLayout::SeparateFiles);
    for (input, suffix, extension) in [
        (webp, "webp", "EXT_texture_webp"),
        (UASTC_KTX2, "ktx2", "KHR_texture_basisu"),
    ] {
        let bytes = STANDARD.decode(input).unwrap();
        scene.images[0].data = ImageData::Encoded {
            bytes: bytes.as_slice().into(),
            media_type: Some(format!("image/{suffix}")),
            uri: None,
        };
        let (assets, report) = exporter.export_to_memory("texture.gltf", &scene).unwrap();
        let doc: Value = serde_json::from_slice(&assets.primary).unwrap();
        let filename = format!("texture_image_0.{suffix}");
        assert_eq!(report.written_sidecars, [filename.as_str()]);
        assert_eq!(doc["images"][0]["uri"], filename);
        assert_eq!(assets.sidecars, [(filename, bytes)]);
        assert_eq!(
            doc["textures"],
            json!([{"extensions": {(extension): {"source": 0}}}])
        );
        assert_eq!(doc["extensionsUsed"], json!([extension]));
        assert_eq!(doc["extensionsRequired"], json!([extension]));
    }

    let mut non_basis = STANDARD.decode(UASTC_KTX2).unwrap();
    non_basis[12..16].copy_from_slice(&37u32.to_le_bytes());
    scene.images[0].data = ImageData::Encoded {
        bytes: non_basis.into(),
        media_type: Some("image/ktx2".into()),
        uri: None,
    };
    let error = exporter
        .export_to_memory("texture.gltf", &scene)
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
fn malformed_ktx2_sections_are_reported_as_image_losses() {
    let bytes = STANDARD.decode(UASTC_KTX2).unwrap();
    let mut scene = texture_scene();
    let strict = exporter().with_mode(ExportMode::Strict);
    for (label, offset, replacement) in [
        ("short DFD", 52, 16u32.to_le_bytes().to_vec()),
        (
            "inconsistent DFD total size",
            104,
            40u32.to_le_bytes().to_vec(),
        ),
        (
            "KVD overlapping mip data",
            60,
            136u32.to_le_bytes().to_vec(),
        ),
        (
            "unexpected SGD",
            64,
            [272u64.to_le_bytes(), 8u64.to_le_bytes()].concat(),
        ),
        ("mismatched UASTC length", 96, 32u64.to_le_bytes().to_vec()),
    ] {
        let mut image = bytes.clone();
        image[offset..offset + replacement.len()].copy_from_slice(&replacement);
        scene.images[0].data = ImageData::Encoded {
            bytes: image.into(),
            media_type: Some("image/ktx2".into()),
            uri: None,
        };
        let error = strict
            .export_to_bytes("texture.glb", &scene)
            .err()
            .unwrap_or_else(|| panic!("exported {label}"));
        assert!(
            matches!(
                error.kind(),
                ExportErrorKind::UnsupportedFeature {
                    code: "gltf.image",
                    ..
                }
            ),
            "{label}: {error}"
        );

        let (doc, report) = export(&scene, ExportMode::Lenient);
        assert!(doc.get("images").is_none() && doc.get("textures").is_none());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "gltf.image")
        );
    }
}

#[test]
fn unsupported_image_does_not_shift_material_or_leave_a_dangling_binding() {
    let mut scene = texture_scene();
    scene.images.insert(
        0,
        Image::new(ImageData::External {
            uri: "missing.png".into(),
            media_type: None,
        }),
    );
    let mut texture = scene.textures[0].clone();
    texture.image = ImageId(1);
    scene.textures.push(texture);
    scene.materials = vec![Material::default(), {
        let mut material = Material::default();
        material.bindings = vec![
            {
                let mut binding = base_color();
                binding.texture = TextureId(1);
                binding.swizzle = Swizzle::RGB;
                binding
            },
            {
                let mut binding = base_color();
                binding.role = TextureRole::Occlusion;
                binding.swizzle = Swizzle::RED;
                binding.color_interpretation = ColorInterpretation::Data;
                binding
            },
        ];
        material
    }];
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
    let error = exporter()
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
    let mut material = Material::default();
    material.bindings.push({
        let mut binding = base_color();
        binding.transform = TextureTransform {
            pivot: Vec2::new(0.25, 0.5),
            scale: Vec2::new(2.0, 0.5),
            ..TextureTransform::IDENTITY
        };
        binding.uv_set = 2;
        binding
    });
    material.metadata = MetadataMap::from([(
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
    )]);
    scene.materials.push(material);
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
    let mut material = Material::default();
    material.shading_model = ShadingModel::Toon;
    material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    material.toon = Some({
        let mut toon = ToonFactors::default();
        toon.outline_width_mode = baozi_core::ToonOutlineWidthMode::ScreenCoordinates;
        toon.outline_width = 0.125;
        toon.uv_animation_scroll_x = 0.375;
        toon.render_queue_offset = -2;
        toon
    });
    material.bindings.push({
        let mut binding = base_color();
        binding.role = TextureRole::ShadeColor;
        binding.swizzle = Swizzle::RGB;
        binding
    });
    material.metadata = MetadataMap::from([(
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
    )]);
    scene.materials.push(material);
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
    let mut material = Material::default();
    material.bindings = vec![
        base_color(),
        {
            let mut binding = base_color();
            binding.uv_set = 1;
            binding
        },
        {
            let mut binding = base_color();
            binding.role = TextureRole::Occlusion;
            binding.swizzle = Swizzle::ALPHA;
            binding.color_interpretation = ColorInterpretation::Data;
            binding
        },
    ];
    scene.materials.push(material);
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
        {
            let mut material = Material::default();
            material.volume = Some(VolumeFactors {
                thickness: 0.25,
                ..VolumeFactors::default()
            });
            material
        },
        {
            let mut material = Material::default();
            material.shading_model = ShadingModel::LegacyPhong;
            material.legacy = Some(LegacyMaterial {
                diffuse: [0.25, 0.5, 0.75],
                ..LegacyMaterial::default()
            });
            material.metadata = MetadataMap::from([("obj:illum".into(), MetadataValue::Int(0))]);
            material.bindings.push({
                let mut binding = base_color();
                binding.role = TextureRole::Diffuse;
                binding
            });
            material
        },
        {
            let mut material = Material::default();
            material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
                metallic: 0.0,
                ..PbrMetallicRoughness::default()
            });
            material.bindings.push({
                let mut binding = base_color();
                binding.role = TextureRole::Roughness;
                binding.swizzle = Swizzle::GREEN;
                binding.color_interpretation = ColorInterpretation::Data;
                binding
            });
            material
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
    let exporter = exporter().with_mode(ExportMode::Strict);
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
    let exporter = exporter().with_mode(ExportMode::Strict);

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
