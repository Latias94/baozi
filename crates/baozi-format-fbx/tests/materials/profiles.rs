use std::f32::consts::FRAC_PI_2;

use baozi_core::{AlphaMode, BlendMode, ShadingModel, TextureBlendOp, TextureRole};
use baozi_import::{ImageLoadPolicy, ImportMode, ImportReport};

use super::{ascii, importer};

fn read(input: &str, mode: ImportMode) -> ImportReport {
    let report = importer(mode)
        .read_bytes("shader.fbx", input.as_bytes())
        .unwrap();
    report.scene.validate().unwrap();
    report
}

#[test]
fn physical_class_id_handles_signed_ids_map_switches_and_glossiness() {
    let input = ascii(
        r#"
        Material: 1, "Material::Physical", "" {
            ShadingModel: "unknown"
            Properties70: {
                P: "3dsMax|ClassIDa", "int", "Integer", "", 1030429932
                P: "3dsMax|ClassIDb", "int", "Integer", "", -559038463
                P: "3dsMax|Parameters|base_weight", "Float", "", "", 0.5
                P: "3dsMax|Parameters|base_color", "Color", "", "", 1,0.5,0.25
                P: "3dsMax|Parameters|metalness", "Float", "", "", 0.25
                P: "3dsMax|Parameters|metalness_map_on", "Bool", "", "", 0
                P: "3dsMax|Parameters|roughness", "Float", "", "", 0.75
                P: "3dsMax|Parameters|roughness_inv", "Bool", "", "", 1
                P: "3dsMax|Parameters|coating", "Float", "", "", 0.5
                P: "3dsMax|Parameters|coat_roughness", "Float", "", "", 0.875
                P: "3dsMax|Parameters|coat_roughness_inv", "Bool", "", "", 1
                P: "3dsMax|Parameters|clearcoat_bump_map_amt", "Float", "", "", 0.75
                P: "3dsMax|Parameters|trans_ior", "Float", "", "", 1.625
                P: "3dsMax|Parameters|transparency", "Float", "", "", 0.5
                P: "3dsMax|Parameters|trans_color", "Color", "", "", 0.25,0.5,1
                P: "3dsMax|Parameters|trans_depth", "Float", "", "", 4
                P: "3dsMax|Parameters|cutout", "Float", "", "", 0.75
                P: "3dsMax|Parameters|cutout_map_on", "Bool", "", "", 1
                P: "3dsMax|Parameters|anisotropy", "Float", "", "", 0.625
                P: "3dsMax|Parameters|aniso_angle", "Float", "", "", 0.25
                P: "3dsMax|Parameters|reflectivity", "Float", "", "", 0.375
            }
        }
        Texture: 2, "Texture::Maps", "" { Content: , "iVBORw0KGgo=" }
        Texture: 3, "Texture::Disabled", "" { FileName: "missing.png" }
        "#,
        r#"
        C: "OP",2,1,"3dsMax|Parameters|coat_bump_map"
        C: "OP",2,1,"3dsMax|Parameters|cutout_map"
        C: "OP",2,1,"3dsMax|Parameters|roughness_map"
        C: "OP",3,1,"3dsMax|Parameters|metalness_map"
        "#,
    );
    let report = read(&input, ImportMode::Strict);
    let material = &report.scene.materials[0];
    let pbr = material.pbr_metallic_roughness.unwrap();
    assert_eq!(pbr.base_color, [0.5, 0.25, 0.125, 0.75]);
    assert_eq!(pbr.metallic, 0.25);
    assert_eq!(pbr.roughness, 0.25);
    let coat = material.clearcoat.unwrap();
    assert_eq!((coat.factor, coat.roughness), (0.5, 0.125));
    assert_eq!(material.ior, Some(1.625));
    assert_eq!(material.transmission.unwrap().factor, 0.5);
    let volume = material.volume.unwrap();
    assert_eq!(volume.attenuation_color, [0.25, 0.5, 1.0]);
    assert_eq!(volume.attenuation_distance, Some(4.0));
    assert_eq!(material.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    let anisotropy = material.anisotropy.unwrap();
    assert_eq!(anisotropy.strength, 0.625);
    assert_eq!(anisotropy.rotation, FRAC_PI_2);
    assert_eq!(material.specular.unwrap().factor, 0.375);
    assert_eq!(
        material
            .binding(TextureRole::ClearcoatNormal)
            .unwrap()
            .strength,
        0.75
    );
    assert!(material.binding(TextureRole::Opacity).is_some());
    assert!(material.binding(TextureRole::Glossiness).is_some());
    assert!(material.binding(TextureRole::Metallic).is_none());
    assert!(material.binding(TextureRole::Roughness).is_none());
    assert_eq!(report.scene.textures.len(), 1);

    let with_coat_map = input.replace(
        "Connections: {",
        "Connections: {\n    C: \"OP\",2,1,\"3dsMax|Parameters|coat_roughness_map\"",
    );
    let report = read(&with_coat_map, ImportMode::Strict);
    let material = &report.scene.materials[0];
    assert_eq!(material.clearcoat.unwrap().roughness, 1.0);
    assert_eq!(
        material
            .binding(TextureRole::ClearcoatRoughness)
            .unwrap()
            .blend_op,
        TextureBlendOp::Subtract
    );
}

#[test]
fn max_pbr_class_ids_distinguish_metal_rough_and_spec_gloss() {
    let input = ascii(
        r#"
        Material: 1, "Material::Metal", "" {
            ShadingModel: "unknown"
            Properties70: {
                P: "3dsMax|ClassIDa", "int", "Integer", "", 3490651648
                P: "3dsMax|ClassIDb", "int", "Integer", "", 3195528448
                P: "3dsMax|main|useGlossiness", "int", "", "", 1
                P: "3dsMax|main|baseColor", "ColorAndAlpha", "", "", 0.25,0.5,1,0.75
                P: "3dsMax|main|metalness", "Float", "", "", 0.625
                P: "3dsMax|main|roughness", "Float", "", "", 0.75
            }
        }
        Material: 2, "Material::Specular", "" {
            ShadingModel: "unknown"
            Properties70: {
                P: "3dsMax|ClassIDa", "int", "Integer", "", -804315648
                P: "3dsMax|ClassIDb", "int", "Integer", "", 31173939
                P: "3dsMax|main|useGlossiness", "int", "", "", 2
                P: "3dsMax|main|baseColor", "ColorAndAlpha", "", "", 1,0.5,0.25,0.75
                P: "3dsMax|main|Specular", "Color", "", "", 0.5,0.25,0.125
                P: "3dsMax|main|glossiness", "Float", "", "", 0.375
            }
        }
        Texture: 3, "Texture::Map", "" { Content: , "iVBORw0KGgo=" }
        "#,
        r#"
        C: "OP",3,1,"3dsMax|main|Roughness_Map"
        C: "OP",3,2,"3dsMax|main|glossiness_map"
        C: "OP",3,2,"3dsMax|main|base_color_map"
        C: "OP",3,2,"3dsMax|main|specular_map"
        "#,
    );
    let report = read(&input, ImportMode::Strict);
    let [metal, specular] = report.scene.materials.as_slice() else {
        panic!("expected both Max PBR workflows");
    };
    assert_eq!(metal.shading_model, ShadingModel::PbrMetallicRoughness);
    let factors = metal.pbr_metallic_roughness.unwrap();
    assert_eq!(factors.base_color, [0.25, 0.5, 1.0, 0.75]);
    assert_eq!(factors.metallic, 0.625);
    assert_eq!(factors.roughness, 0.25);
    assert!(metal.binding(TextureRole::Glossiness).is_some());
    assert_eq!(specular.shading_model, ShadingModel::PbrSpecularGlossiness);
    let factors = specular.pbr_specular_glossiness.unwrap();
    assert_eq!(factors.diffuse, [1.0, 0.5, 0.25, 0.75]);
    assert_eq!(factors.specular, [0.5, 0.25, 0.125]);
    assert_eq!(factors.glossiness, 0.625);
    assert!(specular.binding(TextureRole::Diffuse).is_some());
    assert!(specular.binding(TextureRole::Specular).is_some());
    assert!(specular.binding(TextureRole::Roughness).is_some());
    assert!(specular.binding(TextureRole::Glossiness).is_none());
}

#[test]
fn max_gltf_material_projects_extensions_and_authored_alpha_mode() {
    let input = ascii(
        r#"
        Material: 1, "Material::glTF", "" {
            ShadingModel: "unknown"
            Properties70: {
                P: "3dsMax|ClassIDa", "int", "Integer", "", 943849874
                P: "3dsMax|ClassIDb", "int", "Integer", "", 1174294043
                P: "3dsMax|main|baseColor", "ColorAndAlpha", "", "", 1,0.5,0.25,0.75
                P: "3dsMax|main|alphaMode", "int", "", "", 2
                P: "3dsMax|main|alphaCutoff", "Float", "", "", 0.625
                P: "3dsMax|main|DoubleSided", "Bool", "", "", 1
                P: "3dsMax|main|emissionColor", "Color", "", "", 1,0.5,0.25
                P: "3dsMax|main|normal", "Float", "", "", 0.375
                P: "3dsMax|extension|enableClearCoat", "Bool", "", "", 0
                P: "3dsMax|extension|clearcoat", "Float", "", "", 0.75
                P: "3dsMax|extension|indexOfRefraction", "Float", "", "", 1.75
                P: "3dsMax|extension|transmission", "Float", "", "", 0.25
                P: "3dsMax|extension|volumeThickness", "Float", "", "", 2
                P: "3dsMax|extension|volumeDistance", "Float", "", "", 8
                P: "3dsMax|extension|volumeColor", "Color", "", "", 0.25,0.5,1
            }
        }
        Texture: 2, "Texture::Map", "" { Content: , "iVBORw0KGgo=" }
        Texture: 3, "Texture::Disabled", "" { FileName: "missing.png" }
        "#,
        r#"
        C: "OP",2,1,"3dsMax|main|normalMap"
        C: "OP",2,1,"3dsMax|main|emissionMap"
        C: "OP",2,1,"3dsMax|extension|volumeThicknessMap"
        C: "OP",3,1,"3dsMax|extension|clearcoatMap"
        "#,
    );
    let report = read(&input, ImportMode::Strict);
    let material = &report.scene.materials[0];
    assert!(material.double_sided);
    assert_eq!(material.alpha_mode, AlphaMode::Mask { cutoff: 0.625 });
    assert_eq!(material.emissive, [1.0, 0.5, 0.25]);
    assert!(material.binding(TextureRole::Emissive).is_some());
    assert_eq!(
        material.binding(TextureRole::Normal).unwrap().strength,
        0.375
    );
    assert!(material.clearcoat.is_none());
    assert!(material.binding(TextureRole::Clearcoat).is_none());
    assert_eq!(material.ior, Some(1.75));
    assert_eq!(material.transmission.unwrap().factor, 0.25);
    let volume = material.volume.unwrap();
    assert_eq!(volume.thickness, 2.0);
    assert_eq!(volume.attenuation_distance, Some(8.0));
    assert_eq!(volume.attenuation_color, [0.25, 0.5, 1.0]);
    assert!(material.binding(TextureRole::Thickness).is_some());
}

#[test]
fn max_openpbr_class_id_projects_weighted_lobes_and_map_switches() {
    let input = ascii(
        r#"
        Material: 1, "Material::OpenPBR", "" {
            ShadingModel: "unknown"
            Properties70: {
                P: "3dsMax|ClassIDa", "int", "Integer", "", -246079949
                P: "3dsMax|ClassIDb", "int", "Integer", "", 939201335
                P: "3dsMax|Parameters|base_weight", "Float", "", "", 0.5
                P: "3dsMax|Parameters|base_color", "Color", "", "", 1,0.5,0.25
                P: "3dsMax|Parameters|base_metalness", "Float", "", "", 0.375
                P: "3dsMax|Parameters|specular_weight", "Float", "", "", 0.625
                P: "3dsMax|Parameters|specular_roughness", "Float", "", "", 0.25
                P: "3dsMax|Parameters|specular_ior", "Float", "", "", 1.75
                P: "3dsMax|Parameters|specular_roughness_anisotropy", "Float", "", "", 0.5
                P: "3dsMax|Parameters|emission_weight", "Float", "", "", 0.25
                P: "3dsMax|Parameters|emission_luminance", "Float", "", "", 8
                P: "3dsMax|Parameters|emission_color", "Color", "", "", 0.5,1,0.25
                P: "3dsMax|Parameters|fuzz_weight", "Float", "", "", 0.5
                P: "3dsMax|Parameters|fuzz_color", "Color", "", "", 1,0.5,0.25
                P: "3dsMax|Parameters|fuzz_roughness", "Float", "", "", 0.75
                P: "3dsMax|Parameters|geometry_opacity", "Float", "", "", 0.875
                P: "3dsMax|Parameters|geometry_opacity_map_on", "Bool", "", "", 0
                P: "3dsMax|Parameters|thin_film_weight", "Float", "", "", 0.5
                P: "3dsMax|Parameters|thin_film_thickness", "Float", "", "", 240
                P: "3dsMax|Parameters|thin_film_ior", "Float", "", "", 1.25
            }
        }
        Texture: 2, "Texture::Map", "" { Content: , "iVBORw0KGgo=" }
        Texture: 3, "Texture::Disabled", "" { FileName: "missing.png" }
        "#,
        r#"
        C: "OP",2,1,"3dsMax|Parameters|geometry_normal_map"
        C: "OP",2,1,"3dsMax|Parameters|fuzz_color_map"
        C: "OP",3,1,"3dsMax|Parameters|geometry_opacity_map"
        "#,
    );
    let report = read(&input, ImportMode::Strict);
    let material = &report.scene.materials[0];
    let factors = material.pbr_metallic_roughness.unwrap();
    assert_eq!(factors.base_color, [0.5, 0.25, 0.125, 0.875]);
    assert_eq!(factors.metallic, 0.375);
    assert_eq!(factors.roughness, 0.25);
    assert_eq!(material.specular.unwrap().factor, 0.625);
    assert_eq!(material.ior, Some(1.75));
    assert_eq!(material.anisotropy.unwrap().strength, 0.5);
    assert_eq!(material.emissive, [0.5, 1.0, 0.25]);
    assert_eq!(material.emissive_strength, 2.0);
    assert_eq!(material.sheen.unwrap().color, [0.5, 0.25, 0.125]);
    assert_eq!(material.sheen.unwrap().roughness, 0.75);
    assert!(material.binding(TextureRole::Normal).is_some());
    assert!(material.binding(TextureRole::SheenColor).is_some());
    assert!(material.binding(TextureRole::Opacity).is_none());
    let iridescence = material.iridescence.unwrap();
    assert_eq!(iridescence.factor, 0.5);
    assert_eq!(iridescence.ior, 1.25);
    assert_eq!(
        (iridescence.thickness_min, iridescence.thickness_max),
        (240.0, 240.0)
    );
}

const ARNOLD: &str = r#"
        Material: 1, "Material::Arnold", "" {
            ShadingModel: "unknown"
            Properties70: {
                P: "custom|weight", "Float", "", "", 0.5
                P: "custom|pigment", "Color", "", "", 1,0.5,0.25
                P: "specularRoughness", "Float", "", "", 0.875
                P: "custom|rough", "Float", "", "", 0.375
                P: "Maya|specularIOR", "Float", "", "", 1.625
                P: "Maya|transmission", "Float", "", "", 0.625
                P: "Maya|transmissionDispersion", "Float", "", "", 40
                P: "Maya|transmissionColor", "Color", "", "", 1,0.5,0.25
                P: "Maya|transmissionDepth", "Float", "", "", 6
                P: "Maya|specularAnisotropy", "Float", "", "", 0.75
                P: "Maya|specularRotation", "Float", "", "", 0.25
                P: "Maya|thinFilmThickness", "Float", "", "", 325
                P: "Maya|thinFilmIOR", "Float", "", "", 1.375
                P: "Maya|opacity", "Color", "", "", 0.5,0.5,0.5
                P: "Maya|coat", "Float", "", "", 0.5
                P: "Maya|coatColor", "Color", "", "", 1,1,1
                P: "Maya|coatIOR", "Float", "", "", 1.5
                P: "Maya|emission", "Float", "", "", 2
                P: "Maya|sheen", "Float", "", "", 0.25
            }
        }
        Implementation: 2, "Implementation::Arnold", "" {
            Properties70: { P: "RenderAPI", "KString", "", "", "ARNOLD_SHADER_ID" }
        }
        BindingTable: 3, "BindingTable::root", "" {
            Entry: "custom|weight", "FbxPropertyEntry", "base", "FbxSemanticEntry"
            Entry: "baseColor", "FbxSemanticEntry", "custom|pigment", "FbxPropertyEntry"
            Entry: "custom|rough", "FbxPropertyEntry", "specularRoughness", "FbxSemanticEntry"
            Entry: "normalCamera", "FbxSemanticEntry", "custom|normal", "FbxPropertyEntry"
        }
        Texture: 4, "Texture::Map", "" { Content: , "iVBORw0KGgo=" }
"#;

#[test]
fn arnold_binding_table_projects_values_and_texture_semantics() {
    let input = ascii(
        ARNOLD,
        r#"
        C: "OO",1,2
        C: "OO",3,2
        C: "OP",4,1,"custom|normal"
        C: "OP",4,1,"Maya|coatNormal"
        "#,
    );
    let report = read(&input, ImportMode::Strict);
    let material = &report.scene.materials[0];
    let pbr = material.pbr_metallic_roughness.unwrap();
    assert_eq!(pbr.base_color, [0.5, 0.25, 0.125, 0.5]);
    assert_eq!(pbr.roughness, 0.375);
    assert_eq!(material.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(material.clearcoat.unwrap().roughness, 0.1);
    assert_eq!(material.ior, Some(1.625));
    assert_eq!(material.transmission.unwrap().factor, 0.625);
    assert_eq!(material.dispersion, Some(0.5));
    let volume = material.volume.unwrap();
    assert_eq!(volume.attenuation_color, [1.0, 0.5, 0.25]);
    assert_eq!(volume.attenuation_distance, Some(6.0));
    assert_eq!(material.anisotropy.unwrap().strength, 0.75);
    assert_eq!(material.anisotropy.unwrap().rotation, FRAC_PI_2);
    let film = material.iridescence.unwrap();
    assert_eq!(film.factor, 1.0);
    assert_eq!(film.ior, 1.375);
    assert_eq!((film.thickness_min, film.thickness_max), (325.0, 325.0));
    assert_eq!(material.emissive, [1.0; 3]);
    assert_eq!(material.emissive_strength, 2.0);
    assert_eq!(material.sheen.unwrap().color, [0.25; 3]);
    assert_eq!(material.sheen.unwrap().roughness, 0.3);
    assert!(material.binding(TextureRole::Normal).is_some());
    assert!(material.binding(TextureRole::ClearcoatNormal).is_some());
}

#[test]
fn arnold_and_osl_defaults_do_not_enable_inactive_lobes() {
    for api in ["ARNOLD_SHADER_ID", "OSL"] {
        let objects = format!(
            r#"
            Material: 1, "Material::Surface", "" {{
                ShadingModel: "unknown"
                Properties70: {{
                    P: "custom_tint", "Color", "", "", 0.5,0.25,0.125
                    P: "sheen_color", "Color", "", "", 1,1,1
                    P: "sheen_roughness", "Float", "", "", 0.3
                    P: "emission_color", "Color", "", "", 1,1,1
                }}
            }}
            Implementation: 2, "Implementation::Surface", "" {{ RenderAPI: "{api}" }}
            BindingTable: 3, "BindingTable::root", "" {{
                Entry: "custom_tint", "FbxPropertyEntry", "base_color", "FbxSemanticEntry"
            }}
            "#
        );
        let report = read(
            &ascii(&objects, "C: \"OO\",2,1\nC: \"OO\",2,3"),
            ImportMode::Strict,
        );
        let material = &report.scene.materials[0];
        let pbr = material.pbr_metallic_roughness.unwrap();
        assert_eq!(pbr.base_color, [0.5, 0.25, 0.125, 1.0]);
        assert_eq!(pbr.roughness, 0.2);
        assert_eq!(material.ior, Some(1.5));
        assert_eq!(material.emissive, [0.0; 3]);
        assert!(material.sheen.is_none());
        assert!(material.iridescence.is_none());
    }
}

#[test]
fn arnold_diagnoses_each_unsupported_lobe_and_uses_luminance_for_opacity() {
    for (name, value) in [
        ("subsurface", "0.5"),
        ("diffuseRoughness", "0.5"),
        ("coatColor", "0.5,1,1"),
        ("coatIOR", "2"),
        ("transmissionScatter", "0,0.5,0"),
        ("opacity", "0.25,0.5,0.75"),
    ] {
        let objects = format!(
            r#"
            Material: 1, "Material::Loss", "" {{
                ShadingModel: "unknown"
                Properties70: {{ P: "Maya|{name}", "Number", "", "", {value} }}
            }}
            Implementation: 2, "Implementation::Arnold", "" {{ RenderAPI: "ARNOLD_SHADER_ID" }}
            "#
        );
        let input = ascii(&objects, "C: \"OO\",2,1");
        let error = importer(ImportMode::Strict)
            .read_bytes("loss.fbx", input.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains(name), "{name}: {error}");
        let report = read(&input, ImportMode::Lenient);
        assert_eq!(report.diagnostics.len(), 1);
        let material = &report.scene.materials[0];
        let pbr = material.pbr_metallic_roughness.unwrap();
        if name == "opacity" {
            assert!((pbr.base_color[3] - 0.4649).abs() < 1e-6);
            assert_eq!(report.diagnostics[0].code, "fbx.material_opacity");
        } else {
            assert_eq!(pbr.base_color[3], 1.0);
            assert_eq!(report.diagnostics[0].code, "fbx.material_lobe");
        }
    }
}

#[test]
fn stingray_replaces_only_enabled_maps_that_survive_loading() {
    let input = ascii(
        r#"
        Material: 1, "Material::Stingray", "" {
            ShadingModel: "unknown"
            Properties70: {
                P: "color", "Color", "", "", 0.25,0.5,0.125
                P: "metallic", "Float", "", "", 0
                P: "roughness", "Float", "", "", 0.375
                P: "emissive", "Color", "", "", 0,0,0
                P: "emissive_intensity", "Float", "", "", 3
                P: "use_color_map", "Bool", "", "", 1
                P: "custom|use_texture", "Bool", "", "", 1
                P: "use_roughness_map", "Bool", "", "", 1
                P: "use_emissive_map", "Bool", "", "", 1
                P: "use_normal_map", "Bool", "", "", 0
            }
        }
        Implementation: 2, "Implementation::PBS", "" { RenderAPI: "SFX_PBS_SHADER" }
        BindingTable: 3, "BindingTable::root", "" {
            Entry: "custom|use_texture", "FbxPropertyEntry", "use_metallic_map", "FbxSemanticEntry"
            Entry: "custom|packed", "FbxPropertyEntry", "TEX_metallic_map", "FbxSemanticEntry"
            Entry: "custom|ibl", "FbxPropertyEntry", "TEX_global_specular_cube", "FbxSemanticEntry"
        }
        Texture: 4, "Texture::Map", "" { Content: , "iVBORw0KGgo=" }
        Texture: 5, "Texture::Disabled", "" { FileName: "missing.png" }
        "#,
        r#"
        C: "OO",2,1
        C: "OO",3,2
        C: "OP",4,1,"custom|packed"
        C: "OP",4,1,"TEX_color_map"
        C: "OP",4,1,"TEX_emissive_map"
        C: "OP",4,1,"TEX_roughness_map"
        C: "OP",5,1,"TEX_normal_map"
        C: "OP",5,1,"TEX_global_diffuse_cube"
        C: "OP",5,1,"custom|ibl"
        C: "OP",5,1,"TEX_brdf_lut"
        "#,
    );
    let report = read(&input, ImportMode::Strict);
    let material = &report.scene.materials[0];
    let pbr = material.pbr_metallic_roughness.unwrap();
    assert_eq!(pbr.base_color, [1.0; 4]);
    assert_eq!(pbr.metallic, 1.0);
    assert_eq!(pbr.roughness, 1.0);
    assert_eq!(material.emissive, [1.0; 3]);
    assert_eq!(material.emissive_strength, 3.0);
    assert_eq!(material.bindings.len(), 4);
    assert_eq!(report.scene.textures.len(), 1);

    let disabled = input.replace(
        "\"custom|use_texture\", \"Bool\", \"\", \"\", 1",
        "\"custom|use_texture\", \"Bool\", \"\", \"\", 0",
    );
    let report = read(&disabled, ImportMode::Strict);
    let material = &report.scene.materials[0];
    assert!(material.binding(TextureRole::Metallic).is_none());
    assert_eq!(material.pbr_metallic_roughness.unwrap().metallic, 0.0);

    let report = importer(ImportMode::Strict)
        .with_image_load_policy(ImageLoadPolicy::Skip)
        .read_bytes("shader.fbx", input.as_bytes())
        .unwrap();
    let material = &report.scene.materials[0];
    assert!(material.bindings.is_empty());
    let pbr = material.pbr_metallic_roughness.unwrap();
    assert_eq!(pbr.base_color, [0.25, 0.5, 0.125, 1.0]);
    assert_eq!(pbr.metallic, 0.0);
    assert_eq!(pbr.roughness, 0.375);
    assert_eq!(material.emissive, [0.0; 3]);
}

#[test]
fn legacy_phong_compatibility_properties_do_not_clobber_modern_shaders() {
    // Include realistic FbxSurfacePhong template & compatibility rows (Opacity, Reflectivity, NormalMap, Bump).
    let arnold_with_compat = r#"FBXHeaderExtension: { FBXVersion: 7400 }
Definitions: {
    ObjectType: "Material" {
        PropertyTemplate: "FbxSurfacePhong" {
            Properties70: {
                P: "Opacity", "Number", "", "", 1
                P: "Reflectivity", "Number", "", "", 0
                P: "NormalMap", "Vector3D", "Vector", "", 0,0,0
                P: "Bump", "Vector3D", "Vector", "", 0,0,0
            }
        }
    }
}
Objects: {
    Material: 1, "Material::ArnoldCompat", "" {
        ShadingModel: "unknown"
        Properties70: {
            P: "Maya|baseColor", "Color", "", "", 0.5,0.25,0.125
            P: "Maya|opacity", "Color", "", "", 0.5,0.5,0.5
            P: "Opacity", "Number", "", "", 1
            P: "Reflectivity", "Number", "", "", 0
            P: "NormalMap", "Vector3D", "Vector", "", 0,0,0
            P: "Bump", "Vector3D", "Vector", "", 0,0,0
        }
    }
    Implementation: 2, "Implementation::Arnold", "" {
        Properties70: { P: "RenderAPI", "KString", "", "", "ARNOLD_SHADER_ID" }
    }
}
Connections: { C: "OO",1,2 }
"#;
    let report = read(arnold_with_compat, ImportMode::Strict);
    let mat = &report.scene.materials[0];
    assert_eq!(mat.pbr_metallic_roughness.unwrap().base_color[3], 0.5);
    assert!(
        mat.specular.is_none(),
        "compatibility Reflectivity=0 must not zero out dielectric specular"
    );

    let max_gltf_with_compat = r#"FBXHeaderExtension: { FBXVersion: 7400 }
Definitions: {
    ObjectType: "Material" {
        PropertyTemplate: "FbxSurfacePhong" {
            Properties70: {
                P: "Opacity", "Number", "", "", 1
                P: "Reflectivity", "Number", "", "", 0
                P: "NormalMap", "Vector3D", "Vector", "", 0,0,0
            }
        }
    }
}
Objects: {
    Material: 1, "Material::MaxGltfCompat", "" {
        ShadingModel: "unknown"
        Properties70: {
            P: "3dsMax|ClassIDa", "int", "", "", 943849874
            P: "3dsMax|ClassIDb", "int", "", "", 1174294043
            P: "3dsMax|main|baseColor", "ColorAndAlpha", "", "", 0.25,0.5,0.75,0.5
        }
    }
    Texture: 4, "Texture::Norm", "" { Content: , "iVBORw0KGgo=" }
}
Connections: {
    C: "OP",4,1,"3dsMax|main|normal_map"
}
"#;
    let report = read(max_gltf_with_compat, ImportMode::Strict);
    let mat = &report.scene.materials[0];
    assert_eq!(
        mat.pbr_metallic_roughness.unwrap().base_color,
        [0.25, 0.5, 0.75, 0.5]
    );
    assert!(mat.specular.is_none());
    assert_eq!(mat.binding(TextureRole::Normal).unwrap().strength, 1.0);
}

#[test]
fn stingray_opacity_map_replaces_zero_scalar_and_max_spec_gloss_defaults_glossiness_to_one() {
    let stingray = ascii(
        r#"
        Material: 1, "Material::StingrayOpacity", "" {
            ShadingModel: "unknown"
            Properties70: {
                P: "opacity", "Float", "", "", 0
                P: "use_opacity_map", "Bool", "", "", 2
            }
        }
        Implementation: 2, "Implementation::PBS", "" { RenderAPI: "SFX_PBS_SHADER" }
        Texture: 4, "Texture::Opacity", "" { Content: , "iVBORw0KGgo=" }
        "#,
        r#"
        C: "OO",2,1
        C: "OP",4,1,"TEX_opacity_map"
        "#,
    );
    let report = read(&stingray, ImportMode::Strict);
    let mat = &report.scene.materials[0];
    assert_eq!(mat.pbr_metallic_roughness.unwrap().base_color[3], 1.0);
    assert!(mat.binding(TextureRole::Opacity).is_some());

    let spec_gloss = ascii(
        r#"
        Material: 1, "Material::SpecGlossDefault", "" {
            ShadingModel: "unknown"
            Properties70: {
                P: "3dsMax|ClassIDa", "int", "", "", -804315648
                P: "3dsMax|ClassIDb", "int", "", "", 31173939
                P: "3dsMax|main|use_glossiness", "Bool", "", "", 1
            }
        }
        "#,
        "",
    );
    let report = read(&spec_gloss, ImportMode::Strict);
    let sg = report.scene.materials[0].pbr_specular_glossiness.unwrap();
    assert_eq!(sg.glossiness, 1.0);
}
