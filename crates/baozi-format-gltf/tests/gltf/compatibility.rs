use baozi_core::{ImageData, LightId, MetadataValue, Vec2};
use baozi_format_gltf::GltfImporter;
use baozi_import::{
    DiagnosticSubject, FormatImporter, ImportErrorKind, ImportLimits, ImportMode, MatchConfidence,
    ProbeInput, Severity,
};
use serde_json::{Value, json};

use super::{glb, importer, point_document, read};

#[test]
fn strict_checks_extensions_on_all_gltf_properties_before_projection() {
    let document = json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}, {"nodes":[1]}],
        "nodes":[{}, {"mesh":0, "camera":0}], "skins":[{"joints":[1]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "animations":[{"channels":[{"sampler":0, "target":{"node":1,"path":"translation"}}],
            "samplers":[{"input":1,"output":0}]}],
        "cameras":[{"type":"perspective", "perspective":{"yfov":1,"znear":0.1}}],
        "accessors":[
            {"count":3,"type":"VEC3","componentType":5126},
            {"count":3,"type":"SCALAR","componentType":5126,"min":[0],"max":[0]}
        ],
        "images":[{"uri":"unused.png"}], "textures":[{"source":0,"sampler":0}], "samplers":[{}],
        "materials":[{
            "pbrMetallicRoughness":{"baseColorTexture":{"index":0}},
            "normalTexture":{"index":0},
            "extensions":{"KHR_materials_clearcoat":{"clearcoatNormalTexture":{
                "index":0,"extensions":{"KHR_texture_transform":{}}
            }}}
        }],
        "extensionsUsed":["KHR_lights_punctual","KHR_materials_clearcoat","KHR_texture_transform"],
        "extensions":{"KHR_lights_punctual":{"lights":[{"type":"spot","spot":{}}]}}
    });
    let strict = importer().with_mode(ImportMode::Strict);
    assert!(read(&strict, &document).is_ok());
    let mut missed = Vec::new();
    for pointer in [
        "/asset",
        "/scenes/1",
        "/nodes/1",
        "/meshes/0",
        "/meshes/0/primitives/0",
        "/skins/0",
        "/animations/0",
        "/animations/0/channels/0",
        "/animations/0/channels/0/target",
        "/animations/0/samplers/0",
        "/cameras/0",
        "/cameras/0/perspective",
        "/textures/0",
        "/samplers/0",
        "/images/0",
        "/materials/0",
        "/materials/0/pbrMetallicRoughness",
        "/materials/0/pbrMetallicRoughness/baseColorTexture",
        "/materials/0/normalTexture",
        "/materials/0/extensions/KHR_materials_clearcoat/clearcoatNormalTexture",
        "/materials/0/extensions/KHR_materials_clearcoat/clearcoatNormalTexture/extensions/KHR_texture_transform",
        "/extensions/KHR_lights_punctual/lights/0",
        "/extensions/KHR_lights_punctual/lights/0/spot",
    ] {
        let mut doc = document.clone();
        doc.pointer_mut(pointer).unwrap()["extensions"]["VENDOR_probe"] = json!({});
        let result = read(&strict, &doc);
        if !matches!(result, Err(error) if error.to_string().contains("unrecognized glTF extension VENDOR_probe"))
        {
            missed.push(pointer);
        }
    }
    assert!(missed.is_empty(), "extensions not checked at {missed:?}");
}

#[test]
fn extension_diagnostics_are_deduplicated_without_hoisting_asset_metadata() {
    let mut doc = point_document();
    doc["extensionsUsed"] = json!([
        "VENDOR_common",
        "VENDOR_common",
        "VENDOR_asset",
        "VENDOR_only"
    ]);
    doc["extensions"] = json!({"VENDOR_common":{"extensions":{"VENDOR_private":{}}, "root":1}});
    doc["asset"]["extensions"] = json!({"VENDOR_asset":{"asset":2}});
    doc["asset"]["generator"] = json!("fixture");
    doc["nodes"][0]["extensions"] = json!({"VENDOR_common":{"node":3}, "VENDOR_child":{}});
    let report = read(&importer(), &doc).unwrap();
    let mut diagnostics: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == "gltf-extension")
        .map(|diagnostic| diagnostic.message.split_whitespace().last().unwrap())
        .collect();
    diagnostics.sort_unstable();
    assert_eq!(
        diagnostics,
        [
            "VENDOR_asset",
            "VENDOR_child",
            "VENDOR_common",
            "VENDOR_only"
        ]
    );
    let metadata = &report.scene.metadata;
    assert_eq!(
        metadata["VENDOR_common"],
        MetadataValue::String(r#"{"extensions":{"VENDOR_private":{}},"root":1}"#.into())
    );
    assert_eq!(
        metadata["asset.VENDOR_asset"],
        MetadataValue::String(r#"{"asset":2}"#.into())
    );
    assert_eq!(
        metadata["asset.generator"],
        MetadataValue::String("fixture".into())
    );
    assert_eq!(metadata["VENDOR_only"], MetadataValue::Null);
    assert!(!metadata.contains_key("VENDOR_asset"));
    assert_eq!(
        report.scene.nodes[0].metadata["VENDOR_common"],
        MetadataValue::String(r#"{"node":3}"#.into())
    );
}

#[test]
fn required_extensions_must_be_declared_used_in_strict_mode() {
    let mut doc = json!({"asset":{"version":"2.0"},"extensionsRequired":["KHR_materials_unlit"]});
    let strict = importer().with_mode(ImportMode::Strict);
    let error = read(&strict, &doc).unwrap_err();
    assert!(error.to_string().contains("extensionsUsed"), "{error}");
    assert!(read(&importer(), &doc).is_ok());
    doc["extensionsUsed"] = json!(["KHR_materials_unlit"]);
    assert!(read(&strict, &doc).is_ok());
}

#[test]
fn strict_rejects_non_object_extensions_before_projection() {
    let strict = importer().with_mode(ImportMode::Strict);
    let mut doc = point_document();
    doc["scene"] = json!(0);
    for malformed in [
        json!([{}]),
        json!("extension"),
        json!(1),
        json!(true),
        json!(null),
    ] {
        doc["accessors"][0]["extensions"] = malformed;
        let error = read(&strict, &doc).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("/accessors/0/extensions"), "{error}");
        assert!(message.contains("object"), "{error}");
    }
}

#[test]
fn strict_requires_extensions_used_for_supported_occurrences() {
    let strict = importer().with_mode(ImportMode::Strict);
    let mut doc = json!({
        "asset":{"version":"2.0"},
        "materials":[{
            "extensions":{"KHR_materials_unlit":{}},
            "normalTexture":{"index":0,"extensions":{"KHR_texture_transform":{}}}
        }],
        "textures":[{"source":0}],
        "images":[{"uri":"unused.png"}]
    });
    let error = read(&strict, &doc).unwrap_err();
    assert!(error.to_string().contains("extensionsUsed"), "{error}");
    for (declared, missing) in [
        ("KHR_texture_transform", "KHR_materials_unlit"),
        ("KHR_materials_unlit", "KHR_texture_transform"),
    ] {
        doc["extensionsUsed"] = json!([declared]);
        let error = read(&strict, &doc).unwrap_err();
        let message = error.to_string();
        assert!(message.contains(missing), "{error}");
        assert!(message.contains("extensionsUsed"), "{error}");
        assert!(read(&importer(), &doc).is_ok());
    }
    doc["extensionsUsed"] = json!(["KHR_materials_unlit", "KHR_texture_transform"]);
    assert!(read(&strict, &doc).is_ok());
}

#[test]
fn supported_extensions_require_their_gltf_host() {
    let strict = importer().with_mode(ImportMode::Strict);
    let lenient = importer();
    let capped = importer().with_limits(ImportLimits::default().with_max_diagnostics(0));
    let document = json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
        "nodes":[{"normalTexture":{"index":0}}],
        "materials":[{"extensions":{"KHR_materials_unlit":{"clearcoatNormalTexture":{"index":0}}}}],
        "textures":[{"source":0}],
        "images":[{"uri":"unused.png"}],
        "extensionsUsed":[
            "KHR_lights_punctual", "KHR_materials_unlit", "KHR_texture_transform",
            "KHR_mesh_quantization"
        ],
        "extensionsRequired":["KHR_mesh_quantization"]
    });
    for (host, name) in [
        ("", "KHR_materials_unlit"),
        ("/scenes/0", "KHR_lights_punctual"),
        ("/textures/0", "KHR_texture_transform"),
        ("/nodes/0/normalTexture", "KHR_texture_transform"),
        (
            "/materials/0/extensions/KHR_materials_unlit/clearcoatNormalTexture",
            "KHR_texture_transform",
        ),
        ("", "KHR_mesh_quantization"),
    ] {
        let mut doc = document.clone();
        doc.pointer_mut(host).unwrap()["extensions"][name] = json!({});
        let path = format!("{host}/extensions/{name}");
        let error = read(&strict, &doc).unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("invalid host") && message.contains(&path),
            "{error}"
        );
        let report = read(&lenient, &doc).unwrap();
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|diag| {
                diag.code == "gltf-extension-host"
                    && diag.message.contains("invalid host")
                    && diag.message.contains(&path)
            })
            .unwrap_or_else(|| panic!("{path}: {:?}", report.diagnostics));
        assert_eq!(
            diagnostic.subject,
            (host == "/nodes/0/normalTexture").then_some(DiagnosticSubject::Node { node: 0 })
        );
        let truncated = read(&capped, &doc).unwrap();
        assert!(truncated.diagnostics.is_empty());
        assert!(truncated.diagnostics_truncated());
        assert_eq!(
            truncated.max_dropped_diagnostic_severity(),
            Some(Severity::Warning)
        );
    }
}

#[test]
fn strict_preserves_lights_and_texture_transforms_on_their_legal_hosts() {
    let mut doc = point_document();
    doc["scene"] = json!(0);
    doc["extensionsUsed"] = json!(["KHR_lights_punctual", "KHR_texture_transform"]);
    doc["extensions"] = json!({"KHR_lights_punctual":{"lights":[{"type":"point","intensity":2}]}});
    doc["nodes"][0]["extensions"] = json!({"KHR_lights_punctual":{"light":0}});
    let primitive = &mut doc["meshes"][0]["primitives"][0];
    primitive["material"] = json!(0);
    primitive["attributes"]["TEXCOORD_0"] = json!(1);
    doc["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"VEC2","componentType":5126,"count":1}));
    doc["materials"] = json!([{"pbrMetallicRoughness":{"baseColorTexture":{
        "index":0,"extensions":{"KHR_texture_transform":{"offset":[0.25,0.5]}}
    }}}]);
    doc["textures"] = json!([{"source":0}]);
    doc["images"] = json!([{"uri":"data:image/png;base64,AAEC"}]);

    let report = read(&importer().with_mode(ImportMode::Strict), &doc).unwrap();
    assert_eq!(report.scene.nodes[0].lights, [LightId(0)]);
    assert_eq!(report.scene.lights[0].intensity, 2.0);
    assert_eq!(
        report.scene.materials[0].bindings[0].transform.offset,
        Vec2::new(0.25, 0.5)
    );
}

#[test]
fn strict_null_check_skips_extras_and_strings_but_not_nonfinal_duplicate_fields() {
    let strict = importer().with_mode(ImportMode::Strict);
    let allowed = br#"{"asset":{"version":"2.0","generator":"null"},"\u0065xtras":{"extensions":{"VENDOR_user":null,"KHR_texture_transform":{}},"nested":[null,{"labels":[null],"extensions":false}]}}"#;
    let report = strict.read_bytes("allowed.gltf", allowed).unwrap();
    let MetadataValue::Map(extras) = &report.scene.metadata["extras"] else {
        panic!("missing user extras");
    };
    assert!(extras.contains_key("extensions"));
    assert!(
        !report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf-extension")
    );

    for invalid in [
        br#"{"asset":{"version":"2.0"},"scene":null}"#.as_slice(),
        br#"{"asset":{"version":"2.0"},"ignored":[{"field":null,"field":false}]}"#,
        br#"{"asset":{"version":"2.0"},"extensionsUsed":["KHR_lights_punctual"],"extensions":{"KHR_lights_punctual":{"lights":[{"type":"spot","spot":{"outerConeAngle":null}}]}}}"#,
    ] {
        let error = strict.read_bytes("null.gltf", invalid).unwrap_err();
        assert!(error.to_string().contains("instead of null"), "{error}");
        assert!(importer().read_bytes("null.gltf", invalid).is_ok());
    }
}

#[test]
fn extension_only_sniffing_is_case_insensitive() {
    for extension in ["gLTF", "GLB"] {
        assert_eq!(
            GltfImporter::default().can_read(&ProbeInput::new(b"", Some(extension), None)),
            MatchConfidence::ExtensionOnly
        );
    }
    assert_eq!(
        GltfImporter::default().can_read(&ProbeInput::new(b"", Some("OBJ"), None)),
        MatchConfidence::None
    );
}

fn glb_points() -> Value {
    let mut doc = point_document();
    doc["scene"] = json!(0);
    doc["buffers"] = json!([{"byteLength":12}]);
    doc["bufferViews"] = json!([{"buffer":0,"byteLength":12}]);
    doc["accessors"][0]["bufferView"] = json!(0);
    doc
}

#[test]
fn glb_bin_must_be_second_in_strict_mode() {
    let doc = glb_points();
    let strict = importer().with_mode(ImportMode::Strict);
    let ordered = glb(&doc, &[(b"BIN\0", &[0; 12]), (b"VNDR", &[7; 4])]);
    assert!(strict.read_bytes("ordered.glb", &ordered).is_ok());
    let unordered = glb(&doc, &[(b"VNDR", &[7; 4]), (b"BIN\0", &[0; 12])]);
    let error = strict.read_bytes("unordered.glb", &unordered).unwrap_err();
    assert!(error.to_string().contains("second chunk"), "{error}");
    assert!(importer().read_bytes("unordered.glb", &unordered).is_ok());
}

#[test]
fn glb_excess_bin_padding_warns_once_only_in_lenient_mode() {
    let mut doc = glb_points();
    let primitive = doc["meshes"][0]["primitives"][0].clone();
    doc["meshes"][0]["primitives"]
        .as_array_mut()
        .unwrap()
        .push(primitive);
    let padded = glb(&doc, &[(b"BIN\0", &[0; 16])]);
    let strict = importer().with_mode(ImportMode::Strict);
    assert!(strict.read_bytes("padding.glb", &padded).is_err());
    let report = importer().read_bytes("padding.glb", &padded).unwrap();
    assert_eq!(report.scene.meshes[0].primitives.len(), 2);
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|diag| diag.code == "gltf-bin-padding")
            .count(),
        1
    );

    doc["buffers"][0]["byteLength"] = json!(13);
    assert!(
        strict
            .read_bytes("padding.glb", &glb(&doc, &[(b"BIN\0", &[0; 16])]))
            .is_ok()
    );
    let truncated = glb(&doc, &[(b"BIN\0", &[0; 12])]);
    assert!(importer().read_bytes("short.glb", &truncated).is_err());
}

#[test]
fn image_data_uri_preflights_the_encoded_payload_before_percent_decoding() {
    let mut doc = point_document();
    doc["scene"] = json!(0);
    doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    doc["materials"] = json!([{"emissiveTexture":{"index":0}}]);
    doc["textures"] = json!([{"source":0}]);
    let limited = importer().with_limits(ImportLimits::default().with_max_image_bytes(3));
    for uri in [
        "data:image/png,%00%01%02",
        "data:image/png;base64,AAEC",
        "data:image/png;base64,%41%41%45%43",
    ] {
        doc["images"] = json!([{"uri":uri}]);
        let report = read(&limited, &doc).unwrap();
        let ImageData::Encoded { bytes, .. } = &report.scene.images[0].data else {
            panic!("image bytes were not imported");
        };
        assert_eq!(bytes.as_ref(), &[0, 1, 2]);
    }
    for (uri, limit, size) in [
        ("data:image/png,%00%01%02%ZZ", 9, 12),
        ("data:image/png;base64,%41%41%45%43%ZZ", 12, 15),
    ] {
        doc["images"][0]["uri"] = json!(uri);
        let error = read(&limited, &doc).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded {
                resource: "glTF encoded image data URI bytes", maximum, actual
            } if (*maximum, *actual) == (limit, size)),
            "{error}"
        );
    }
    for uri in ["data:image/png,%00%01ZQ", "data:image/png;base64,AAECAw=="] {
        doc["images"][0]["uri"] = json!(uri);
        let error = read(&limited, &doc).unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded {
                    resource: "glTF resource bytes",
                    maximum: 3,
                    actual: 4
                }
            ),
            "{error}"
        );
    }
    doc["images"][0]["uri"] = json!("data:image/png;base64,%51%51%3D%3D");
    assert!(
        read(
            &importer().with_limits(ImportLimits::default().with_max_image_bytes(1)),
            &doc
        )
        .is_ok()
    );
}
