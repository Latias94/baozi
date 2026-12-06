use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, ImageData, ImageId, MetadataMap, MetadataValue,
    MipmapFilter, PbrMetallicRoughness, SamplerId, ShadingModel, TexelFilter, TextureAddressMode,
    TextureChannel, TextureChannelSwizzle as Swizzle, TextureId, TextureRole, Vec2,
};
use baozi_import::{
    AssetHandle, AssetIo, AssetObservation, AssetPath, DiagnosticSubject, ImageLoadPolicy,
    ImportMode, IoError, MemoryAssetIo,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::{importer, point_document, read};

const BASISU: &str = "KHR_texture_basisu";
const WEBP: &str = "EXT_texture_webp";
const WEBP_IMAGE: &str = "UklGRh4AAABXRUJQVlA4TBEAAAAvA8AAAAfQsFaUtf+BiOh/AAA=";
// A 4×4 texture encoded with toktx --encode uastc.
const BASISU_IMAGE: &str = concat!(
    "q0tUWCAyMLsNChoKAAAAAAEAAAAEAAAABAAAAAAAAAAAAAAAAQAAAAEAAAAAAAAAaAAAACwAAACUAAAAfAAA",
    "AAAAAAAAAAAAAAAAAAAAAAAQAQAAAAAAABAAAAAAAAAAEAAAAAAAAAAsAAAAAAAAAAIAKACmAQIAAwMAABAA",
    "AAAAAAAAAAB/AAAAAAAAAAAA/////xIAAABLVFhvcmllbnRhdGlvbgByZAAAACcAAABLVFh3cml0ZXIAdG9r",
    "dHggdjQuNC4yIC8gbGlia3R4IHY0LjQuMgAAMwAAAEtUWHdyaXRlclNjUGFyYW1zAC0tZW5jb2RlIHVhc3Rj",
    "IC0tdWFzdGNfcXVhbGl0eSAwAAC3Ioz1PxqsAgAAAAAAAAAA",
);
// Two 4×4 RGB textures encoded by toktx 4.4.2 with ETC1S and with UASTC + Zstandard.
const ETC1S_IMAGE: &str = concat!(
    "q0tUWCAyMLsNChoKAAAAAAEAAAAEAAAABAAAAAAAAAAAAAAAAQAAAAEAAAABAAAAaAAAACwAAACUAAAAbAAAAAAB",
    "AAAAAAAAgwAAAAAAAACDAQAAAAAAAAEAAAAAAAAAAAAAAAAAAAAsAAAAAAAAAAIAKACjAQIAAwMAAAgAAAAAAAAA",
    "AAA/AAAAAAAAAAAA/////xIAAABLVFhvcmllbnRhdGlvbgByZAAAACcAAABLVFh3cml0ZXIAdG9rdHggdjQuNC4y",
    "IC8gbGlia3R4IHY0LjQuMgAAIQAAAEtUWHdyaXRlclNjUGFyYW1zAC0tZW5jb2RlIGV0YzFzAAAAAAEAAQArAAAA",
    "BQAAACsAAAAAAAAAAAAAAAAAAAABAAAAAAAAAAAAAAABwAQAAAAAAADCA5gSAAAAAACCDphtBAATAAAAAAAAiABg",
    "AgAAAAAAAEEG/P///wcAwUQAAAAAAADyXy0AmAAAAAAAAEAIABMAAgAAAACIAcAEAAAAAAAAAggAAA==",
);
const UASTC_ZSTD_IMAGE: &str = concat!(
    "q0tUWCAyMLsNChoKAAAAAAEAAAAEAAAABAAAAAAAAAAAAAAAAQAAAAEAAAACAAAAaAAAACwAAACUAAAAhAAAAAAAA",
    "AAAAAAAAAAAAAAAAAAYAQAAAAAAABkAAAAAAAAAEAAAAAAAAAAsAAAAAAAAAAIAKACmAQIAAwMAABAAAAAAAAAA",
    "AAB/AAAAAAAAAAAA/////xIAAABLVFhvcmllbnRhdGlvbgByZAAAACcAAABLVFh3cml0ZXIAdG9rdHggdjQuNC4y",
    "IC8gbGlia3R4IHY0LjQuMgAAPAAAAEtUWHdyaXRlclNjUGFyYW1zAC0tZW5jb2RlIHVhc3RjIC0tdWFzdGNfcXVh",
    "bGl0eSAwIC0temNtcCAzACi1L/0gEIEAAHd9buc/5O4AAAAAAAAAAAA=",
);

#[test]
fn alpha_cutoff_must_be_nonnegative_even_when_unused() {
    let mut doc = point_document();
    doc["scene"] = json!(0);
    doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    for alpha_mode in [None, Some("OPAQUE"), Some("BLEND"), Some("MASK")] {
        let mut material = json!({"alphaCutoff":-0.125});
        if let Some(alpha_mode) = alpha_mode {
            material["alphaMode"] = json!(alpha_mode);
        }
        doc["materials"] = json!([material]);
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            let error = read(&importer().with_mode(mode), &doc).unwrap_err();
            assert!(error.to_string().contains("alphaCutoff"), "{error}");
        }
        doc["materials"][0]["alphaCutoff"] = json!(0);
        assert!(read(&importer().with_mode(ImportMode::Strict), &doc).is_ok());
    }
}

#[test]
fn material_extensions_emit_factors_and_role_specific_samples() {
    let mut doc = point_document();
    doc["extensionsUsed"] = json!([
        "KHR_materials_unlit",
        "KHR_materials_emissive_strength",
        "KHR_materials_ior",
        "KHR_materials_dispersion",
        "KHR_materials_clearcoat",
        "KHR_materials_sheen",
        "KHR_materials_specular",
        "KHR_materials_transmission",
        "KHR_materials_diffuse_transmission",
        "KHR_materials_volume",
        "KHR_materials_anisotropy",
        "KHR_materials_iridescence",
        "KHR_materials_pbrSpecularGlossiness"
    ]);
    doc["images"] = json!([{"uri":"data:image/png;base64,AAEC"}]);
    doc["textures"] = json!([{"source":0}]);
    doc["materials"] = json!([
        {
            "pbrMetallicRoughness": {
                "baseColorTexture":{"index":0}, "metallicRoughnessTexture":{"index":0},
                "baseColorFactor":[1, 0.5, 0.25, 0.75], "metallicFactor":0.25, "roughnessFactor":0.5
            },
            "normalTexture":{"index":0,"scale":0.625},
            "occlusionTexture":{"index":0,"strength":0.375},
            "emissiveTexture":{"index":0}, "emissiveFactor":[0.25,0.5,0.75],
            "alphaMode":"MASK", "alphaCutoff":0.375, "doubleSided":true,
            "extensions": {
                "KHR_materials_emissive_strength":{"emissiveStrength":4},
                "KHR_materials_ior":{},
                "KHR_materials_dispersion":{"dispersion":0.125},
                "KHR_materials_clearcoat":{
                    "clearcoatFactor":0.5, "clearcoatRoughnessFactor":0.25,
                    "clearcoatTexture":{"index":0}, "clearcoatRoughnessTexture":{"index":0},
                    "clearcoatNormalTexture":{"index":0,"scale":0.75}
                },
                "KHR_materials_sheen":{
                    "sheenColorFactor":[0.5,0.25,0.125], "sheenRoughnessFactor":0.375,
                    "sheenColorTexture":{"index":0}, "sheenRoughnessTexture":{"index":0}
                },
                "KHR_materials_specular":{
                    "specularFactor":0.625, "specularColorFactor":[1,0.5,0.25],
                    "specularTexture":{"index":0}, "specularColorTexture":{"index":0}
                },
                "KHR_materials_transmission":{"transmissionFactor":0.5,"transmissionTexture":{"index":0}},
                "KHR_materials_diffuse_transmission":{
                    "diffuseTransmissionFactor":0.375,
                    "diffuseTransmissionColorFactor":[0.5,0.75,0.25],
                    "diffuseTransmissionTexture":{"index":0},
                    "diffuseTransmissionColorTexture":{"index":0}
                },
                "KHR_materials_volume":{
                    "thicknessFactor":2, "attenuationColor":[0.5,1,1], "thicknessTexture":{"index":0}
                },
                "KHR_materials_anisotropy":{
                    "anisotropyStrength":0.75, "anisotropyRotation":0.5, "anisotropyTexture":{"index":0}
                },
                "KHR_materials_iridescence":{
                    "iridescenceFactor":0.625, "iridescenceIor":1.25,
                    "iridescenceThicknessMinimum":75, "iridescenceThicknessMaximum":225,
                    "iridescenceTexture":{"index":0}, "iridescenceThicknessTexture":{"index":0}
                }
            }
        },
        {"alphaMode":"BLEND", "extensions":{"KHR_materials_pbrSpecularGlossiness":{
            "diffuseTexture":{"index":0}, "specularGlossinessTexture":{"index":0},
            "diffuseFactor":[0.5,1,1,0.75], "specularFactor":[1,0.5,0.5], "glossinessFactor":0.5
        }}},
        {"pbrMetallicRoughness":null, "alphaMode":"MASK", "extensions":{"KHR_materials_unlit":{}}}
    ]);
    let p = &mut doc["meshes"][0]["primitives"];
    let mut primitive = p[0].clone();
    primitive["attributes"]["TEXCOORD_0"] = json!(1);
    *p = Value::Array(
        (0..3)
            .map(|index| {
                let mut primitive = primitive.clone();
                primitive["material"] = json!(index);
                primitive
            })
            .collect(),
    );
    doc["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"VEC2","componentType":5126,"count":1}));

    let scene = read(&importer(), &doc).unwrap().scene;
    let [pbr, spec_gloss, unlit] = scene.materials.as_slice() else {
        panic!("expected three used materials")
    };
    assert_eq!(pbr.shading_model, ShadingModel::PbrMetallicRoughness);
    assert_eq!(pbr.alpha_mode, AlphaMode::Mask { cutoff: 0.375 });
    assert!(pbr.double_sided);
    assert_eq!(
        pbr.pbr_metallic_roughness.unwrap().base_color,
        [1.0, 0.5, 0.25, 0.75]
    );
    assert_eq!(pbr.emissive, [0.25, 0.5, 0.75]);
    assert_eq!(pbr.emissive_strength, 4.0);
    assert_eq!(pbr.ior, Some(1.5));
    assert_eq!(pbr.dispersion, Some(0.125));
    assert_eq!(pbr.clearcoat.unwrap().roughness, 0.25);
    assert_eq!(pbr.sheen.unwrap().color, [0.5, 0.25, 0.125]);
    assert_eq!(pbr.specular.unwrap().factor, 0.625);
    assert_eq!(pbr.transmission.unwrap().factor, 0.5);
    assert_eq!(pbr.diffuse_transmission.unwrap().factor, 0.375);
    assert_eq!(pbr.diffuse_transmission.unwrap().color, [0.5, 0.75, 0.25]);
    assert_eq!(pbr.volume.unwrap().thickness, 2.0);
    assert_eq!(pbr.volume.unwrap().attenuation_distance, None);
    assert_eq!(pbr.anisotropy.unwrap().rotation, 0.5);
    assert_eq!(pbr.iridescence.unwrap().thickness_max, 225.0);
    assert_eq!(
        spec_gloss.shading_model,
        ShadingModel::PbrSpecularGlossiness
    );
    assert_eq!(spec_gloss.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(spec_gloss.pbr_specular_glossiness.unwrap().glossiness, 0.5);
    assert!(spec_gloss.pbr_metallic_roughness.is_none());
    assert_eq!(unlit.shading_model, ShadingModel::Unlit);
    assert_eq!(unlit.alpha_mode, AlphaMode::Mask { cutoff: 0.5 });
    assert_eq!(
        unlit.pbr_metallic_roughness,
        Some(PbrMetallicRoughness::default())
    );
    assert_eq!(scene.textures[0].sampler, None);

    use ColorInterpretation::{Data, SrgbColor};
    use Swizzle::{One, Two};
    use TextureChannel::{Alpha, Blue, Green};
    use TextureRole::*;
    let expected = [
        (BaseColor, Swizzle::RGBA, SrgbColor, 1.0),
        (MetallicRoughness, Two([Blue, Green]), Data, 1.0),
        (Normal, Swizzle::RGB, Data, 0.625),
        (Occlusion, Swizzle::RED, Data, 0.375),
        (Emissive, Swizzle::RGB, SrgbColor, 1.0),
        (Clearcoat, Swizzle::RED, Data, 1.0),
        (ClearcoatRoughness, One([Green]), Data, 1.0),
        (ClearcoatNormal, Swizzle::RGB, Data, 0.75),
        (SheenColor, Swizzle::RGB, SrgbColor, 1.0),
        (SheenRoughness, One([Alpha]), Data, 1.0),
        (SpecularFactor, One([Alpha]), Data, 1.0),
        (SpecularColor, Swizzle::RGB, SrgbColor, 1.0),
        (Transmission, Swizzle::RED, Data, 1.0),
        (DiffuseTransmission, One([Alpha]), Data, 1.0),
        (DiffuseTransmissionColor, Swizzle::RGB, SrgbColor, 1.0),
        (Thickness, One([Green]), Data, 1.0),
        (Anisotropy, Swizzle::RGB, Data, 1.0),
        (Iridescence, Swizzle::RED, Data, 1.0),
        (IridescenceThickness, One([Green]), Data, 1.0),
        (Diffuse, Swizzle::RGBA, SrgbColor, 1.0),
        (SpecularGlossiness, Swizzle::RGBA, SrgbColor, 1.0),
    ];
    assert_eq!(pbr.bindings.len(), 19);
    assert_eq!(spec_gloss.bindings.len(), 2);
    for (binding, layout) in pbr
        .bindings
        .iter()
        .chain(&spec_gloss.bindings)
        .zip(expected)
    {
        assert_eq!(binding.texture, TextureId(0));
        assert_eq!(
            (
                binding.role,
                binding.swizzle,
                binding.color_interpretation,
                binding.strength
            ),
            layout
        );
    }
}

#[test]
fn dispersion_and_diffuse_transmission_validate_ranges() {
    let mut doc = point_document();
    doc["scene"] = json!(0);
    doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    doc["extensionsUsed"] = json!([
        "KHR_materials_dispersion",
        "KHR_materials_diffuse_transmission"
    ]);
    doc["materials"] = json!([{
        "extensions": {
            "KHR_materials_dispersion": {"dispersion": -0.1}
        }
    }]);
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = read(&importer().with_mode(mode), &doc).unwrap_err();
        assert!(error.to_string().contains("dispersion"), "{error}");
    }

    doc["materials"] = json!([{
        "extensions": {
            "KHR_materials_diffuse_transmission": {
                "diffuseTransmissionFactor": 0.5,
                "diffuseTransmissionColorFactor": [1.5, 0.25, 0.5]
            }
        }
    }]);
    let error = read(&importer().with_mode(ImportMode::Strict), &doc).unwrap_err();
    assert!(
        error.to_string().contains("diffuseTransmissionColorFactor"),
        "{error}"
    );
    let report = read(&importer().with_mode(ImportMode::Lenient), &doc).unwrap();
    assert_eq!(
        report.scene.materials[0]
            .diffuse_transmission
            .unwrap()
            .color,
        [1.0, 0.25, 0.5]
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf-diffuse-transmission-color-range")
    );
}

#[test]
fn specular_glossiness_keeps_an_authored_metallic_roughness_fallback() {
    let mut doc = point_document();
    doc["scene"] = json!(0);
    doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    doc["extensionsUsed"] = json!(["KHR_materials_pbrSpecularGlossiness"]);
    doc["materials"] = json!([{
        "pbrMetallicRoughness":{"metallicFactor":0.25},
        "extensions":{"KHR_materials_pbrSpecularGlossiness":{}}
    }]);
    let report = read(&importer().with_mode(ImportMode::Strict), &doc).unwrap();
    let material = &report.scene.materials[0];
    assert_eq!(material.shading_model, ShadingModel::PbrSpecularGlossiness);
    assert_eq!(material.pbr_metallic_roughness.unwrap().metallic, 0.25);
}

#[test]
fn emissive_and_sheen_color_factors_enforce_the_strict_upper_bound() {
    let mut doc = point_document();
    doc["scene"] = json!(0);
    doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    doc["extensionsUsed"] = json!(["KHR_materials_sheen"]);
    let strict = importer().with_mode(ImportMode::Strict);
    doc["materials"] = json!([{"emissiveFactor":[1,0.25,0],
        "extensions":{"KHR_materials_sheen":{"sheenColorFactor":[1,0.25,0]}}
    }]);
    assert!(read(&strict, &doc).is_ok());
    doc["materials"][0]["emissiveFactor"][0] = json!(1.25);
    let error = read(&strict, &doc).unwrap_err();
    assert!(error.to_string().contains("emissiveFactor"), "{error}");
    let report = read(&importer(), &doc).unwrap();
    assert_eq!(report.scene.materials[0].emissive, [1.25, 0.25, 0.0]);

    doc["materials"][0]["emissiveFactor"][0] = json!(1.0);
    let color = &mut doc["materials"][0]["extensions"]["KHR_materials_sheen"]["sheenColorFactor"];
    color[0] = json!(1.00000001);
    let error = read(&strict, &doc).unwrap_err();
    assert!(error.to_string().contains("sheenColorFactor"), "{error}");
    doc["materials"][0]["extensions"]["KHR_materials_sheen"]["sheenColorFactor"][0] = json!(1.25);
    let report = read(&importer(), &doc).unwrap();
    assert_eq!(
        report.scene.materials[0].sheen.unwrap().color,
        [1.0, 0.25, 0.0]
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf-sheen-color-range")
    );
}
#[test]
fn optional_texture_extension_uses_fallback_and_retains_raw_metadata() {
    let mut doc = point_document();
    doc["meshes"][0]["primitives"][0]["material"] = json!(0);
    doc["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = json!(1);
    doc["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = json!(1);
    doc["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"VEC2","componentType":5126,"count":1}));
    doc["extensionsUsed"] = json!([
        "EXT_texture_webp",
        "KHR_texture_transform",
        "VENDOR_binding"
    ]);
    doc["images"] =
        json!([{"uri":"unused.webp"}, {"name":"fallback", "uri":"data:image/png;base64,AAEC"}]);
    doc["samplers"] = json!([{}, {"magFilter":9728,"minFilter":9986,"wrapS":33071,"wrapT":33648}]);
    doc["textures"] =
        json!([{"sampler":1,"source":1,"extensions":{"EXT_texture_webp":{"source":0}}}]);
    doc["materials"] = json!([{"pbrMetallicRoughness":{"baseColorTexture":{
        "index":0, "texCoord":0, "extensions":{
            "KHR_texture_transform":{"texCoord":1,"offset":[0.25,0.5],"rotation":0.75,"scale":[2,3]},
            "VENDOR_binding":{"keep":true}
        }
    }}}]);
    let authored = r#""EXT_texture_webp":{ "source" : 0 }"#;
    let input = doc
        .to_string()
        .replace(r#""EXT_texture_webp":{"source":0}"#, authored);
    let report = importer()
        .read_bytes("material.gltf", input.as_bytes())
        .unwrap();
    assert_eq!(report.scene.images.len(), 1);
    assert_eq!(report.scene.samplers.len(), 1);
    let texture = &report.scene.textures[0];
    assert_eq!(texture.image, ImageId(0));
    assert_eq!(report.scene.images[0].name.as_deref(), Some("fallback"));
    assert_eq!(
        texture.metadata["EXT_texture_webp"],
        MetadataValue::String(r#"{ "source" : 0 }"#.into())
    );
    assert_eq!(texture.sampler, Some(SamplerId(0)));
    let sampler = &report.scene.samplers[0];
    assert_eq!(sampler.minification, TexelFilter::Nearest);
    assert_eq!(sampler.magnification, TexelFilter::Nearest);
    assert_eq!(sampler.mipmap, MipmapFilter::Linear);
    assert_eq!(sampler.address_u, TextureAddressMode::ClampToEdge);
    assert_eq!(sampler.address_v, TextureAddressMode::MirroredRepeat);
    assert_eq!(sampler.address_w, TextureAddressMode::Repeat);
    let material = &report.scene.materials[0];
    let binding = &material.bindings[0];
    assert_eq!(binding.uv_set, 1);
    assert_eq!(binding.transform.offset, Vec2::new(0.25, 0.5));
    assert_eq!(binding.transform.rotation, 0.75);
    assert_eq!(binding.transform.scale, Vec2::new(2.0, 3.0));
    assert_eq!(binding.transform.pivot, Vec2::ZERO);
    let pbr = nested_metadata(&material.metadata, "pbrMetallicRoughness");
    let slot = nested_metadata(pbr, "baseColorTexture");
    assert_eq!(
        slot["VENDOR_binding"],
        MetadataValue::String(r#"{"keep":true}"#.into())
    );

    let texture = &mut doc["textures"][0];
    texture.as_object_mut().unwrap().remove("source");
    let error = read(&importer(), &doc).unwrap_err();
    assert!(error.to_string().contains("no supported image source"));
    doc["textures"][0]["source"] = json!(2);
    let error = read(&importer(), &doc).unwrap_err();
    assert!(error.to_string().contains("image index 2 is out of range"));
}

#[test]
fn core_texture_rejects_modern_image_magic_independently_of_mime() {
    let strict = importer().with_mode(ImportMode::Strict);
    for image in [BASISU_IMAGE, WEBP_IMAGE] {
        for mime in ["", "application/octet-stream", "image/png"] {
            let doc = texture_document(json!([{"source": 0}]), json!([data_image(mime, image)]));
            let error = read(&strict, &doc).expect_err("accepted modern image as core");
            assert!(
                error
                    .to_string()
                    .contains("requires its glTF texture extension")
            );
            let report = read(&importer(), &doc).unwrap();
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|diag| diag.code == "gltf-image-mime")
            );
        }
    }
}

#[test]
fn shared_image_validation_is_independent_of_texture_order() {
    let strict = importer().with_mode(ImportMode::Strict);
    let core = json!({"source": 0});
    let modern = json!({"extensions": {(WEBP): {"source": 0}}});
    for textures in [json!([core, modern]), json!([modern, core])] {
        let mut doc = texture_document(textures, json!([data_image("", WEBP_IMAGE)]));
        doc["extensionsUsed"] = json!([WEBP]);
        doc["extensionsRequired"] = json!([WEBP]);
        let error = read(&strict, &doc).expect_err("accepted a core reference to shared WebP");
        assert!(
            error
                .to_string()
                .contains("requires its glTF texture extension")
        );

        let report = read(&importer(), &doc).unwrap();
        assert_eq!(report.scene.images.len(), 1);
        assert!(
            report
                .scene
                .textures
                .iter()
                .all(|texture| texture.image == ImageId(0))
        );
        let ImageData::Encoded { media_type, .. } = &report.scene.images[0].data else {
            panic!("expected an encoded image");
        };
        assert_eq!(media_type.as_deref(), Some("image/webp"));
        assert_eq!(
            report
                .diagnostics
                .iter()
                .filter(|diag| diag.code == "gltf-image-mime")
                .count(),
            1
        );
    }
}

#[test]
fn core_fallback_repairs_a_mismatched_mime_in_lenient_mode() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGP4DwQACfsD/fteaysAAAAASUVORK5CYII=";
    let mut doc = texture_document(
        json!([{"source": 0, "extensions": {(WEBP): {"source": 1}}}]),
        json!([data_image("image/webp", png), {"uri": "unused.webp"}]),
    );
    doc["extensionsUsed"] = json!([WEBP]);
    let error = read(&importer().with_mode(ImportMode::Strict), &doc).unwrap_err();
    assert!(
        error.to_string().contains("its header is image/png"),
        "{error}"
    );

    let report = read(&importer(), &doc).unwrap();
    assert_eq!(report.scene.images.len(), 1);
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &report.scene.images[0].data
    else {
        panic!("expected an encoded image");
    };
    assert_eq!(bytes.as_ref(), STANDARD.decode(png).unwrap());
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf-image-mime")
    );

    let fallback = doc["textures"][0].clone();
    let core = json!({"source": 0});
    for textures in [json!([core, fallback]), json!([fallback, core])] {
        let mut shared = texture_document(textures, doc["images"].clone());
        shared["extensionsUsed"] = json!([WEBP]);
        let report = read(&importer(), &shared).unwrap();
        let diagnostics: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|diag| diag.code == "gltf-image-mime")
            .collect();
        assert_eq!(diagnostics.len(), 2);
        assert!(
            diagnostics
                .iter()
                .any(|diag| diag.message.contains("requires its glTF texture extension"))
        );
        assert!(
            diagnostics
                .iter()
                .any(|diag| diag.message.contains("its header is image/png"))
        );
        assert_eq!(
            report.scene.images[0].data,
            ImageData::Encoded {
                bytes: STANDARD.decode(png).unwrap().into(),
                media_type: Some("image/png".into()),
                uri: None,
            }
        );
    }
}

#[test]
fn missing_images_report_the_source_image_index() {
    let doc = texture_document(
        json!([{"source": 1}, {"source": 1}]),
        json!([{"uri": "unused.png"}, {"uri": r"textures\missing.png"}]),
    );
    let source = AssetPath::new("scene.gltf").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), doc.to_string().as_bytes());
    let report = importer().read_asset(&io, &source).unwrap();
    for code in ["backslash-uri", "missing-image"] {
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|row| row.code == code)
            .unwrap();
        assert_eq!(
            diagnostic.subject,
            Some(DiagnosticSubject::Image { image_index: 1 })
        );
    }
}

#[test]
fn image_policy_preserves_selected_external_and_inline_sources_without_opening_images() {
    use std::sync::Mutex;

    struct RecordedIo(MemoryAssetIo, Mutex<Vec<AssetPath>>);

    impl AssetIo for RecordedIo {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            self.1.lock().unwrap().push(path.clone());
            self.0.open(path)
        }
    }

    let mut doc = texture_document(
        json!([{"extensions": {(WEBP): {"source": 0}}}, {"source": 1}]),
        json!([{"uri": "textures/tile%20one.webp"}, data_image("image/webp", WEBP_IMAGE)]),
    );
    doc["textures"][1] = json!({"extensions": {(WEBP): {"source": 1}}});
    doc["extensionsUsed"] = json!([WEBP]);
    doc["extensionsRequired"] = json!([WEBP]);
    let source = AssetPath::new("models/scene.gltf").unwrap();
    let mut memory = MemoryAssetIo::new();
    memory.insert(source.clone(), doc.to_string().as_bytes());
    let io = RecordedIo(memory, Mutex::new(Vec::new()));
    let importer = importer().with_mode(ImportMode::Strict);

    let report = importer
        .read_asset_with(
            &io,
            &source,
            &importer
                .options()
                .clone()
                .with_image_load_policy(ImageLoadPolicy::ExternalRefOnly),
        )
        .unwrap();
    assert_eq!(report.scene.images.len(), 2);
    assert_eq!(
        report.scene.images[0].data,
        ImageData::External {
            uri: "models/textures/tile one.webp".into(),
            media_type: Some("image/webp".into()),
        }
    );
    assert!(
        matches!(&report.scene.images[1].data, ImageData::Encoded { bytes, .. }
        if **bytes == STANDARD.decode(WEBP_IMAGE).unwrap())
    );
    assert_eq!(report.scene.materials[0].bindings.len(), 2);
    assert_eq!(report.observed_assets.len(), 1);
    assert!(report.diagnostics.is_empty());
    assert_eq!(
        io.1.lock().unwrap().as_slice(),
        std::slice::from_ref(&source)
    );
    io.1.lock().unwrap().clear();

    let report = importer
        .with_image_load_policy(ImageLoadPolicy::Skip)
        .read_asset(&io, &source)
        .unwrap();
    assert!(report.scene.images.is_empty());
    assert!(report.scene.textures.is_empty());
    assert!(report.scene.materials[0].bindings.is_empty());
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.observed_assets.len(), 1);
    assert_eq!(*io.1.lock().unwrap(), [source]);
}

#[test]
fn corrupt_companion_image_preserves_its_path_and_previous_diagnostics() {
    let doc = texture_document(
        json!([
            {"extensions": {(WEBP): {"source": 0}}},
            {"source": 1, "extensions": {(BASISU): {"source": 2}}}
        ]),
        json!([
            {"uri": "bad%20image.webp"},
            data_image("image/png", "iVBORw0KGgo="),
            {"uri": "unselected.ktx2"}
        ]),
    );
    let mut doc = doc;
    doc["extensionsUsed"] = json!([WEBP, BASISU]);
    doc["extensionsRequired"] = json!([WEBP]);
    let source = AssetPath::new("models/scene.gltf").unwrap();
    let image = AssetPath::new("models/bad image.webp").unwrap();
    let json = doc.to_string();
    let mut io = MemoryAssetIo::new();
    io.insert(source.clone(), json.as_bytes());
    io.insert(image.clone(), &b"not a WebP file"[..]);

    let error = importer()
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &source)
        .unwrap_err();
    assert!(error.to_string().contains("invalid WebP header"));
    assert_eq!(error.format().unwrap().id, "gltf");
    assert_eq!(error.asset_path(), Some(&image));
    assert_eq!(error.diagnostics()[0].code, "gltf-texture-fallback");
    assert_eq!(error.observed_assets().len(), 2);
    assert_eq!(error.observed_assets()[0].path, source);
    assert_eq!(
        error.observed_assets()[0].status,
        AssetObservation::loaded(json.len() as u64)
    );
    assert_eq!(error.observed_assets()[1].path, image);
    assert_eq!(error.observed_assets()[1].status, AssetObservation::Failed);

    let report = importer().read_asset(&io, &source).unwrap();
    assert_eq!(report.failed_assets().collect::<Vec<_>>(), [&image]);
    assert_eq!(report.loaded_assets().collect::<Vec<_>>(), [&source]);
    assert!(report.diagnostics.iter().any(|row| {
        row.code == "gltf-image-header"
            && row
                .location
                .as_ref()
                .and_then(|location| location.path.as_ref())
                == Some(&image)
    }));
}

#[test]
fn invalid_optional_source_recovers_when_the_other_extension_is_required() {
    let strict = importer().with_mode(ImportMode::Strict);
    for (required, optional, mime, image) in [
        (BASISU, WEBP, "image/ktx2", BASISU_IMAGE),
        (WEBP, BASISU, "image/webp", WEBP_IMAGE),
    ] {
        let mut doc = texture_document(
            json!([{"extensions": {(required): {"source": 0}, (optional): {"source": 1}}}]),
            json!([data_image(mime, image)]),
        );
        doc["extensionsUsed"] = json!([BASISU, WEBP]);
        doc["extensionsRequired"] = json!([required]);

        let error = read(&strict, &doc).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("optional {optional} source")),
            "{error}"
        );
        let report = read(&importer(), &doc).unwrap();
        assert_eq!(report.scene.images.len(), 1);
        assert_eq!(report.scene.textures[0].image, ImageId(0));
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diag| diag.code == "gltf-texture-source")
        );
        assert!(!report.scene.textures[0].metadata.contains_key(required));
        assert!(report.scene.textures[0].metadata.contains_key(optional));

        doc["textures"][0]["extensions"][required]["source"] = json!(1);
        doc["textures"][0]["extensions"][optional]["source"] = json!(0);
        let error = read(&importer(), &doc).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("{required}: image index 1")),
            "{error}"
        );
    }
}

#[test]
fn required_basisu_enforces_ktx2_descriptor_and_level_bounds() {
    check_basisu_header(
        BASISU_IMAGE,
        [
            ("short DFD", 52, 16u32.to_le_bytes().to_vec()),
            (
                "inconsistent DFD total size",
                104,
                40u32.to_le_bytes().to_vec(),
            ),
            ("overlapping KVD", 56, 144u32.to_le_bytes().to_vec()),
            (
                "KVD outside the container",
                60,
                256u32.to_le_bytes().to_vec(),
            ),
            (
                "KVD overlapping mip data",
                60,
                136u32.to_le_bytes().to_vec(),
            ),
            ("KVD offset without length", 60, 0u32.to_le_bytes().to_vec()),
            (
                "SGD without BasisLZ",
                64,
                [272u64.to_le_bytes(), 8u64.to_le_bytes()].concat(),
            ),
            (
                "SGD offset without length",
                64,
                272u64.to_le_bytes().to_vec(),
            ),
            (
                "uncompressed UASTC length",
                96,
                32u64.to_le_bytes().to_vec(),
            ),
        ],
    );
}

#[test]
fn required_basisu_distinguishes_etc1s_and_zstd_level_lengths() {
    check_basisu_header(
        ETC1S_IMAGE,
        [
            ("missing BasisLZ global data", 64, vec![0; 16]),
            (
                "SGD outside the container",
                72,
                200u64.to_le_bytes().to_vec(),
            ),
            ("overlapping SGD", 64, 248u64.to_le_bytes().to_vec()),
            ("short BasisLZ codebook", 72, 130u64.to_le_bytes().to_vec()),
            (
                "RGB slice outside the level",
                284,
                2u32.to_le_bytes().to_vec(),
            ),
            (
                "nonzero BasisLZ uncompressed length",
                96,
                1u64.to_le_bytes().to_vec(),
            ),
        ],
    );
    check_basisu_header(
        UASTC_ZSTD_IMAGE,
        [
            ("missing inflated length", 96, 0u64.to_le_bytes().to_vec()),
            (
                "invalid inflated UASTC block size",
                96,
                32u64.to_le_bytes().to_vec(),
            ),
            (
                "unexpected Zstandard global data",
                64,
                [280u64.to_le_bytes(), 8u64.to_le_bytes()].concat(),
            ),
        ],
    );
}

fn check_basisu_header(
    image: &str,
    edits: impl IntoIterator<Item = (&'static str, usize, Vec<u8>)>,
) {
    let strict = importer().with_mode(ImportMode::Strict);
    let mut doc = texture_document(
        json!([{"extensions": {(BASISU): {"source": 0}}}]),
        json!([data_image("image/ktx2", image)]),
    );
    doc["extensionsUsed"] = json!([BASISU]);
    doc["extensionsRequired"] = json!([BASISU]);
    let report = read(&strict, &doc).expect("accepted Khronos toktx fixture");
    assert!(report.diagnostics.is_empty());

    let original = STANDARD.decode(image).unwrap();
    for (label, offset, replacement) in edits {
        let mut bytes = original.clone();
        bytes[offset..offset + replacement.len()].copy_from_slice(&replacement);
        doc["images"][0] = data_image("image/ktx2", &STANDARD.encode(&bytes));
        let error = read(&strict, &doc)
            .err()
            .unwrap_or_else(|| panic!("accepted {label}"));
        assert!(
            error.to_string().contains("invalid Basis KTX2 header"),
            "{label}: {error}"
        );
        let report = read(&importer(), &doc).unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diag| diag.code == "gltf-image-header"),
            "{label}"
        );
    }
}

fn texture_document(textures: Value, images: Value) -> Value {
    let mut doc = point_document();
    doc["scene"] = json!(0);
    let primitive = &mut doc["meshes"][0]["primitives"][0];
    primitive["material"] = json!(0);
    primitive["attributes"]["TEXCOORD_0"] = json!(1);
    doc["accessors"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type": "VEC2", "componentType": 5126, "count": 1}));
    doc["materials"] = json!([{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}]);
    if textures.as_array().unwrap().len() == 2 {
        doc["materials"][0]["emissiveTexture"] = json!({"index": 1});
    }
    doc["textures"] = textures;
    doc["images"] = images;
    doc
}

fn data_image(mime: &str, encoded: &str) -> Value {
    json!({"uri": format!("data:{mime};base64,{encoded}")})
}

fn nested_metadata<'a>(map: &'a MetadataMap, key: &str) -> &'a MetadataMap {
    let MetadataValue::Map(value) = &map[key] else {
        panic!("metadata {key} is missing or has the wrong type")
    };
    value
}
