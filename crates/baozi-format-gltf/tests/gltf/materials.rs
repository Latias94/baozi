use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, ImageId, MetadataMap, MetadataValue, MipmapFilter,
    PbrMetallicRoughness, SamplerId, ShadingModel, TexelFilter, TextureAddressMode, TextureChannel,
    TextureChannelSwizzle as Swizzle, TextureId, TextureRole, Vec2,
};
use baozi_import::ImportMode;
use serde_json::{Value, json};

use super::{importer, point_document, read};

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
        "KHR_materials_clearcoat",
        "KHR_materials_sheen",
        "KHR_materials_specular",
        "KHR_materials_transmission",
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
    assert_eq!(pbr.clearcoat.unwrap().roughness, 0.25);
    assert_eq!(pbr.sheen.unwrap().color, [0.5, 0.25, 0.125]);
    assert_eq!(pbr.specular.unwrap().factor, 0.625);
    assert_eq!(pbr.transmission.unwrap().factor, 0.5);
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
        (Thickness, One([Green]), Data, 1.0),
        (Anisotropy, Swizzle::RGB, Data, 1.0),
        (Iridescence, Swizzle::RED, Data, 1.0),
        (IridescenceThickness, One([Green]), Data, 1.0),
        (Diffuse, Swizzle::RGBA, SrgbColor, 1.0),
        (SpecularGlossiness, Swizzle::RGBA, SrgbColor, 1.0),
    ];
    assert_eq!(pbr.bindings.len(), 17);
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

fn nested_metadata<'a>(map: &'a MetadataMap, key: &str) -> &'a MetadataMap {
    let MetadataValue::Map(value) = &map[key] else {
        panic!("metadata {key} is missing or has the wrong type")
    };
    value
}
