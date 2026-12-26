use std::io::ErrorKind;
use std::sync::atomic::{AtomicUsize, Ordering};

use baozi_core::{
    AlphaMode, BlendMode, ImageData, ShadingModel, TextureAddressMode, TextureRole, Vec2,
};
use baozi_format_fbx::FbxImporter;
use baozi_import::{
    AssetHandle, AssetIo, AssetPath, CancellationToken, ImportErrorKind, ImportLimits, ImportMode,
    Importer, IoError, MemoryAssetIo,
};
use base64::{Engine, engine::general_purpose::STANDARD};

#[path = "../materials/profiles.rs"]
mod profiles;

fn ascii(objects: &str, connections: &str) -> String {
    format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{ FBXVersion: 7400 }}
Objects: {{
    {objects}
}}
Connections: {{
    {connections}
}}
"#
    )
}

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(FbxImporter).with_mode(mode)
}

#[test]
fn legacy_and_authored_pbr_factors_are_preserved() {
    let input = ascii(
        r#"
        Material: 1, "Material::Gloss", "" {
            ShadingModel: "phong"
            Properties70: {
                P: "DiffuseColor", "Color", "", "A", 0.5,0.25,1
                P: "DiffuseFactor", "Number", "", "A", 0.5
                P: "AmbientColor", "Color", "", "A", 0.25,0.5,1
                P: "AmbientFactor", "Number", "", "A", 0.5
                P: "SpecularColor", "Color", "", "A", 1,0.5,0.25
                P: "SpecularFactor", "Number", "", "A", 0.5
                P: "ShininessExponent", "Number", "", "A", 24
                P: "EmissiveColor", "Color", "", "A", 0.25,0.5,1
                P: "EmissiveFactor", "Number", "", "A", 2
                P: "TransparencyFactor", "Number", "", "A", 0.25
            }
        }
        Material: 2, "Material::PBS", "" {
            ShadingModel: "unknown"
            Properties70: {
                P: "3dsMax|main|baseColor", "ColorAndAlpha", "", "A", 0.25,0.5,1,0.75
                P: "3dsMax|main|metalness", "Float", "", "A", 0.625
                P: "3dsMax|main|roughness", "Float", "", "A", 0.375
                P: "emissive", "Color", "", "A", 0.25,0,0.5
                P: "emissive_intensity", "Float", "", "A", 3
                P: "Coat Weight", "Float", "", "A", 0.5
                P: "coat_roughness", "Float", "", "A", 0.25
                P: "sheen_color", "Color", "", "A", 1,0.5,0.25
                P: "sheen", "Float", "", "A", 0.25
                P: "sheen_roughness", "Float", "", "A", 0.5
                P: "Maya|specularColor", "Vector3D", "", "A", 0.5,1,0.25
                P: "Maya|specular", "Float", "", "A", 0.25
            }
        }
        Material: 3, "Material::Matte", "" {
            ShadingModel: "lambert"
            Opacity: 0.5
            TransparencyFactor: 0.25
        }
        "#,
        "",
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("materials.fbx", input.as_bytes())
        .unwrap();
    report.scene.validate().unwrap();
    let [gloss, pbs, matte] = report.scene.materials.as_slice() else {
        panic!("expected three materials");
    };
    assert_eq!(gloss.shading_model, ShadingModel::LegacyPhong);
    let legacy = gloss.legacy.unwrap();
    assert_eq!(legacy.diffuse, [0.25, 0.125, 0.5]);
    assert_eq!(legacy.ambient, [0.125, 0.25, 0.5]);
    assert_eq!(legacy.specular, [0.5, 0.25, 0.125]);
    assert_eq!(legacy.shininess, 24.0);
    assert_eq!(legacy.emissive, [0.5, 1.0, 2.0]);
    assert_eq!(legacy.opacity, 0.75);
    assert_eq!(gloss.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(pbs.shading_model, ShadingModel::PbrMetallicRoughness);
    let pbr = pbs.pbr_metallic_roughness.unwrap();
    assert_eq!(pbr.base_color, [0.25, 0.5, 1.0, 0.75]);
    assert_eq!(pbr.metallic, 0.625);
    assert_eq!(pbr.roughness, 0.375);
    assert_eq!(pbs.emissive, [0.25, 0.0, 0.5]);
    assert_eq!(pbs.emissive_strength, 3.0);
    assert_eq!(pbs.clearcoat.unwrap().factor, 0.5);
    assert_eq!(pbs.clearcoat.unwrap().roughness, 0.25);
    assert_eq!(pbs.sheen.unwrap().color, [0.25, 0.125, 0.0625]);
    assert_eq!(pbs.sheen.unwrap().roughness, 0.5);
    assert_eq!(pbs.specular.unwrap().factor, 0.25);
    assert_eq!(pbs.specular.unwrap().color, [0.5, 1.0, 0.25]);
    assert_eq!(matte.legacy.unwrap().specular, [0.0; 3]);
    assert_eq!(matte.legacy.unwrap().opacity, 0.5);
}

#[test]
fn max_pbr_roughness_mode_and_displacement_use_the_last_property_rows() {
    let input = ascii(
        r#"
        Material: 1, "Material::MetalGloss", "" {
            Properties70: {
                P: "3dsMax|main|roughness", "Float", "", "A", 0.25
                P: "3dsMax|main|roughness", "Float", "", "A", 0.875
                P: "3dsMax|main|useGlossiness", "Integer", "", "A", 2
                P: "3dsMax|main|useGlossiness", "Integer", "", "A", 1
                P: "3dsMax|main|displacement_amt", "Float", "", "A", 0.25
                P: "3dsMax|main|displacement_amt", "Float", "", "A", 0.75
            }
        }
        Material: 2, "Material::SpecRough", "" {
            Properties70: {
                P: "3dsMax|main|glossiness", "Float", "", "A", 0.625
                P: "3dsMax|main|useGlossiness", "Integer", "", "A", 2
            }
        }
        Texture: 3, "Texture::Displacement", "" { Content: , "iVBORw0KGgo=" }
        "#,
        r#"C: "OP",3,1,"3dsMax|main|displacement_map""#,
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("max.fbx", input.as_bytes())
        .unwrap();
    let [metal_gloss, spec_rough] = report.scene.materials.as_slice() else {
        panic!("expected two materials");
    };
    assert_eq!(metal_gloss.pbr_metallic_roughness.unwrap().roughness, 0.125);
    assert_eq!(
        metal_gloss
            .binding(TextureRole::Displacement)
            .unwrap()
            .strength,
        0.75
    );
    assert_eq!(spec_rough.pbr_metallic_roughness.unwrap().roughness, 0.625);
}

#[test]
fn blender_phong_properties_retain_principled_texture_roles() {
    let input = ascii(
        r#"
        Material: 1, "Material::Principled", "" {
            ShadingModel: "Phong"
            Properties70: {
                P: "ReflectionFactor", "Number", "", "A", 0.625
                P: "ShininessExponent", "Number", "", "A", 25
                P: "TransparencyFactor", "Number", "", "A", 0.125
            }
        }
        Texture: 2, "Texture::Shared", "" { Content: , "iVBORw0KGgo=" }
        "#,
        r#"
        C: "OP",2,1,"ReflectionFactor"
        C: "OP",2,1,"ShininessExponent"
        C: "OP",2,1,"TransparencyFactor"
        "#,
    )
    .replace(
        "FBXVersion: 7400",
        "FBXVersion: 7400 Creator: \"Blender (stable FBX IO) - 2.93.1 - 4.22.0\"",
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("blender.fbx", input.as_bytes())
        .unwrap();
    let material = &report.scene.materials[0];
    let factors = material.pbr_metallic_roughness.unwrap();
    assert_eq!(factors.metallic, 0.625);
    assert_eq!(factors.roughness, 0.5);
    assert_eq!(factors.base_color[3], 0.875);
    let roles: Vec<_> = material
        .bindings
        .iter()
        .map(|binding| binding.role)
        .collect();
    assert_eq!(
        roles,
        [
            TextureRole::Metallic,
            TextureRole::Roughness,
            TextureRole::Opacity
        ]
    );
    assert_eq!(report.scene.textures.len(), 1);
    assert_eq!(report.scene.images.len(), 1);
}

#[test]
fn split_base64_video_is_shared_and_file_textures_keep_their_uv_placement() {
    let input = ascii(
        r#"
        Material: 1, "Material::PBS", "" {
            ShadingModel: "StingrayPBS"
            Properties70: { P: "normal_strength", "Float", "", "A", 0.5 }
        }
        Texture: 2, "Texture::Color", "" {
            Type: "TextureVideoClip"
            Properties70: {
                P: "Translation", "Vector", "", "A", 1,2,0
                P: "Rotation", "Vector", "", "A", 0,0,90
                P: "Scaling", "Vector", "", "A", 2,2,1
                P: "WrapModeU", "enum", "", "", 1
                P: "WrapModeV", "enum", "", "", 0
            }
        }
        Texture: 3, "Texture::Normal", "" {}
        Video: 4, "Video::Shared", "Clip" {
            Filename: "C:\Author\image.png"
            Content: , "iQ==", "UE4=", "Rw0K", "Ggo="
        }
        "#,
        r#"
        C: "OP", 2,1,"TEX_color_map"
        C: "OP", 3,1,"TEX_normal_map"
        C: "OO", 4,2
        C: "OO", 4,3
        "#,
    );
    let report = importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_image_bytes(8))
        .read_bytes("embedded.fbx", input.as_bytes())
        .unwrap();
    report.scene.validate().unwrap();
    let material = &report.scene.materials[0];
    let color = material.binding(TextureRole::BaseColor).unwrap();
    let normal = material.binding(TextureRole::Normal).unwrap();
    assert_eq!(normal.strength, 0.5);
    assert_ne!(color.texture, normal.texture);
    assert_eq!(report.scene.images.len(), 1);
    let texture = &report.scene[color.texture];
    assert_eq!(texture.image, report.scene[normal.texture].image);
    let sampler = &report.scene[texture.sampler.unwrap()];
    assert_eq!(sampler.address_u, TextureAddressMode::ClampToEdge);
    assert_eq!(sampler.address_v, TextureAddressMode::Repeat);
    let mapped = color.transform.apply(Vec2::new(1.0, 4.0));
    assert!((mapped - Vec2::new(1.0, 0.0)).length() < 1e-6);
    let ImageData::Encoded {
        bytes,
        media_type,
        uri,
    } = &report.scene[texture.image].data
    else {
        panic!("expected shared encoded image");
    };
    assert_eq!(bytes.as_ref(), b"\x89PNG\r\n\x1a\n");
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert_eq!(uri, &None);
}

#[test]
fn relative_sidecars_share_the_image_quota_across_path_aliases() {
    let input = ascii(
        r#"
        Material: 1, "Material::Surface", "" {}
        Texture: 2, "Texture::Color", "" { RelativeFilename: "textures\shared.png" }
        Texture: 3, "Texture::Ambient", "" { FileName: "./textures/shared.png" }
        "#,
        r#"
        C: "OP", 2,1,"DiffuseColor"
        C: "OP", 3,1,"AmbientColor"
        "#,
    );
    let path = AssetPath::new("models/scene.fbx").unwrap();
    let image = AssetPath::new("models/textures/shared.png").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), input.into_bytes());
    io.insert(image.clone(), b"\x89PNG\r\n\x1a\n".as_slice());
    let report = importer(ImportMode::Strict)
        .with_limits(
            ImportLimits::default()
                .with_max_image_bytes(8)
                .with_max_files(2),
        )
        .read_asset(&io, &path)
        .unwrap();
    assert!(report.loaded_assets().eq([&path, &image]));
    assert_eq!(report.scene.images.len(), 1);
    assert_eq!(report.scene.materials[0].bindings.len(), 2);

    let error = importer(ImportMode::Lenient)
        .with_limits(ImportLimits::default().with_max_image_bytes(7))
        .read_asset(&io, &path)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "image bytes",
            ..
        }
    ));
}

#[test]
fn unsafe_authoring_paths_never_reach_the_backend() {
    for authoring_path in [
        r"C:\Author\image.png",
        r"C:drive-relative.png",
        r"\\share\directory\image.png",
        "/absolute/image.png",
        "https://example.invalid/image.png",
    ] {
        let input = ascii(
            &format!(
                r#"
                Material: 1, "Material::Surface", "" {{}}
                Texture: 2, "Texture::File", "" {{}}
                Video: 3, "Video::Image", "Clip" {{ RelativeFilename: "{authoring_path}" }}
                "#
            ),
            "C: \"OP\",2,1,\"DiffuseColor\"\nC: \"OO\",3,2",
        );
        let mut io = ObservedIo::default();
        let path = AssetPath::new("scene.fbx").unwrap();
        io.memory.insert(path.clone(), input.into_bytes());
        let error = importer(ImportMode::Strict)
            .read_asset(&io, &path)
            .unwrap_err();
        assert!(error.to_string().contains("authoring path"), "{error}");
        let report = importer(ImportMode::Lenient)
            .read_asset(&io, &path)
            .unwrap();
        assert!(report.loaded_assets().eq([&path]));
        assert!(report.scene.images.is_empty());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "fbx.texture_source")
        );
        assert_eq!(io.resolutions.load(Ordering::Relaxed), 0);
    }
}

#[test]
fn unsupported_consumed_maps_and_bad_content_recover_without_reading_other_images() {
    let input = ascii(
        r#"
        Material: 1, "Material::Glass", "" {
            ShadingModel: "StingrayPBS"
            Properties70: { P: "use_emissive_map", "bool", "", "A", 0 }
        }
        Texture: 2, "Texture::Reflection", "" { FileName: "reflection.png" }
        LayeredTexture: 3, "LayeredTexture::Layers", "" {}
        Texture: 4, "Texture::Layer", "" { FileName: "layer.png" }
        Texture: 5, "Texture::Disabled", "" { FileName: "emissive.png" }
        Texture: 6, "Texture::Broken", "" {}
        Video: 7, "Video::Broken", "Clip" { Content: , "AAAA", "?AAA" }
        Video: 8, "Video::Orphan", "Clip" { Filename: "/orphan.png" }
        "#,
        r#"
        C: "OP",2,1,"ReflectionColor"
        C: "OP",3,1,"DiffuseColor"
        C: "OO",4,3
        C: "OP",5,1,"TEX_emissive_map"
        C: "OP",6,1,"NormalMap"
        C: "OO",7,6
        "#,
    );
    let path = AssetPath::new("scene.fbx").unwrap();
    let mut io = ObservedIo::default();
    io.memory.insert(path.clone(), input.into_bytes());
    let error = importer(ImportMode::Strict)
        .read_asset(&io, &path)
        .unwrap_err();
    assert!(error.to_string().contains("ReflectionColor"));
    let report = importer(ImportMode::Lenient)
        .read_asset(&io, &path)
        .unwrap();
    assert!(report.scene.materials[0].bindings.is_empty());
    assert!(report.scene.images.is_empty());
    let codes: Vec<_> = report.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(
        codes,
        [
            "fbx.texture_slot",
            "fbx.texture_type",
            "fbx.texture_content"
        ]
    );
    assert_eq!(io.resolutions.load(Ordering::Relaxed), 0);
}

#[test]
fn named_uv_binding_uses_the_imported_mesh_channel_index() {
    let input = ascii(
        r#"
        Model: 1, "Model::Mesh", "Mesh" {}
        Geometry: 2, "Geometry::Mesh", "Mesh" {
            Vertices: *9 { a: 0,0,0,1,0,0,0,1,0 }
            PolygonVertexIndex: *3 { a: 0,1,-3 }
            LayerElementUV: 7 {
                Name: "Special"
                MappingInformationType: "ByPolygonVertex"
                ReferenceInformationType: "Direct"
                UV: *6 { a: 0,0,1,0,0,1 }
            }
            LayerElementUV: 0 {
                Name: "Primary"
                MappingInformationType: "ByPolygonVertex"
                ReferenceInformationType: "Direct"
                UV: *6 { a: 1,1,0,1,1,0 }
            }
            LayerElementUV: 1 {
                Name: "Unpopulated"
                MappingInformationType: "ByPolygonVertex"
                ReferenceInformationType: "Direct"
                UV: *0 { a: }
            }
        }
        Material: 3, "Material::Surface", "" {}
        Texture: 4, "Texture::File", "" {
            Properties70: { P: "UVSet", "KString", "", "", "Special" }
            Content: , "iVBORw0KGgo="
        }
        "#,
        r#"
        C: "OO",1,0
        C: "OO",2,1
        C: "OO",3,1
        C: "OP",4,3,"Alpha"
        "#,
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("uv.fbx", input.as_bytes())
        .unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    let material = &report.scene[primitive.material.unwrap()];
    let binding = material.binding(TextureRole::Opacity).unwrap();
    assert_eq!(material.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(binding.uv_set, 1);
    assert_eq!(
        primitive.texcoords[binding.uv_set as usize].name.as_deref(),
        Some("Special")
    );

    let missing = input.replace(
        r#""KString", "", "", "Special""#,
        r#""KString", "", "", "Unpopulated""#,
    );
    let error = importer(ImportMode::Strict)
        .read_bytes("uv.fbx", missing.as_bytes())
        .unwrap_err();
    assert!(
        error.to_string().contains("absent from a primitive"),
        "{error}"
    );
    let report = importer(ImportMode::Lenient)
        .read_bytes("uv.fbx", missing.as_bytes())
        .unwrap();
    let binding = report.scene.materials[0]
        .binding(TextureRole::Opacity)
        .unwrap();
    assert_eq!(binding.uv_set, 0);
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "fbx.texture_uv_set");
}

#[test]
fn named_uv_binding_is_checked_only_on_primitives_using_its_material() {
    let objects = r#"
        Model: 1, "Model::Mesh", "Mesh" {}
        Geometry: 2, "Geometry::Textured", "Mesh" {
            Vertices: *9 { a: 0,0,0,1,0,0,0,1,0 }
            PolygonVertexIndex: *3 { a: 0,1,-3 }
            LayerElementUV: 0 {
                Name: "Primary"
                MappingInformationType: "AllSame"
                ReferenceInformationType: "Direct"
                UV: *2 { a: 0,0 }
            }
            LayerElementUV: 1 {
                Name: "Special"
                MappingInformationType: "AllSame"
                ReferenceInformationType: "Direct"
                UV: *2 { a: 1,1 }
            }
        }
        Geometry: 3, "Geometry::Untouched", "Mesh" {
            Vertices: *9 { a: 0,0,0,1,0,0,0,1,0 }
            PolygonVertexIndex: *3 { a: 0,1,-3 }
            LayerElementMaterial: 0 {
                MappingInformationType: "AllSame"
                ReferenceInformationType: "IndexToDirect"
                Materials: *1 { a: 1 }
            }
            LayerElementUV: 0 {
                Name: "Special"
                MappingInformationType: "AllSame"
                ReferenceInformationType: "Direct"
                UV: *2 { a: 1,1 }
            }
        }
        Material: 4, "Material::Painted", "" {}
        Material: 5, "Material::Plain", "" {}
        Texture: 6, "Texture::File", "" {
            Properties70: { P: "UVSet", "KString", "", "", "Special" }
            Content: , "iVBORw0KGgo="
        }
        "#;
    let links = r#"
        C: "OO",1,0
        C: "OO",2,1
        C: "OO",3,1
        C: "OO",4,1
        C: "OO",5,1
        C: "OP",6,4,"DiffuseColor"
        "#;
    let report = importer(ImportMode::Strict)
        .read_bytes("uv.fbx", ascii(objects, links).as_bytes())
        .unwrap();
    let material = &report.scene.materials[0];
    assert_eq!(material.binding(TextureRole::Diffuse).unwrap().uv_set, 1);

    let shared_material = ascii(
        &objects.replace("Materials: *1 { a: 1 }", "Materials: *1 { a: 0 }"),
        links,
    );
    let error = importer(ImportMode::Strict)
        .read_bytes("uv.fbx", shared_material.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("different indices"), "{error}");
    let report = importer(ImportMode::Lenient)
        .read_bytes("uv.fbx", shared_material.as_bytes())
        .unwrap();
    let material = &report.scene.materials[0];
    assert_eq!(material.binding(TextureRole::Diffuse).unwrap().uv_set, 0);
    assert_eq!(report.diagnostics[0].code, "fbx.texture_uv_set");
}

#[test]
fn binary_video_retains_raw_image_bytes() {
    let image = b"\xff\xd8\xff\xe0\0\x80\x01\xff\xd9";
    let mut binary = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    binary.extend(7400u32.to_le_bytes());
    binary_node(&mut binary, "Objects", &[], |out| {
        binary_node(
            out,
            "Material",
            &[id(1), text("Matte\0\x01Material"), text("")],
            |_| {},
        );
        binary_node(
            out,
            "Texture",
            &[id(2), text("Albedo\0\x01Texture"), text("")],
            |_| {},
        );
        binary_node(
            out,
            "Video",
            &[id(3), text("Shared\0\x01Video"), text("Clip")],
            |out| {
                binary_node(out, "Content", &[payload(b'R', image)], |_| {});
            },
        );
    });
    binary_node(&mut binary, "Connections", &[], |out| {
        binary_node(
            out,
            "C",
            &[text("OP"), id(2), id(1), text("DiffuseColor")],
            |_| {},
        );
        binary_node(out, "C", &[text("OO"), id(3), id(2)], |_| {});
    });
    binary.extend([0; 13]);

    let report = importer(ImportMode::Strict)
        .read_bytes("video.fbx", &binary)
        .unwrap();
    assert_eq!(report.scene.images[0].name.as_deref(), Some("Shared"));
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &report.scene.images[0].data
    else {
        panic!("expected encoded image bytes");
    };
    assert_eq!(bytes.as_ref(), image);
    assert_eq!(media_type.as_deref(), Some("image/jpeg"));
}

fn sidecar_scene() -> String {
    ascii(
        r#"
        Material: 1, "Material::Surface", "" {}
        Texture: 2, "Texture::File", "" { RelativeFilename: "image.png" }
        "#,
        r#"C: "OP",2,1,"DiffuseColor""#,
    )
}

#[test]
fn cancelling_a_sidecar_open_is_fatal_in_lenient_mode() {
    let path = AssetPath::new("scene.fbx").unwrap();
    let token = CancellationToken::new();
    let mut io = ObservedIo {
        cancel_sidecar: Some(token.clone()),
        ..ObservedIo::default()
    };
    io.memory.insert(path.clone(), sidecar_scene().into_bytes());
    let error = importer(ImportMode::Lenient)
        .with_cancellation(token)
        .read_asset(&io, &path)
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
    assert_eq!(io.resolutions.load(Ordering::Relaxed), 1);
}

#[test]
fn sidecar_policy_errors_remain_structured_in_both_modes() {
    let model = AssetPath::new("scene.fbx").unwrap();
    let mut memory = MemoryAssetIo::new();
    memory.insert(model.clone(), sidecar_scene().into_bytes());
    let denied = ObservedIo {
        memory: memory.clone(),
        resolve_error: Some(|| IoError::ExternalDenied),
        ..ObservedIo::default()
    };
    let outside = ObservedIo {
        memory,
        sidecar_open_error: Some(|| IoError::OutsideRoot),
        ..ObservedIo::default()
    };
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = importer(mode).read_asset(&denied, &model).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::Reference {
                origin, reference, source: IoError::ExternalDenied,
            } if origin == &model && reference == "image.png"),
            "{mode:?}: {error:?}"
        );
        let error = importer(mode).read_asset(&outside, &model).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::Asset { path, source: IoError::OutsideRoot }
                if path.as_str() == "image.png"),
            "{mode:?}: {error:?}"
        );
    }
}

#[test]
fn missing_sidecar_preserves_not_found_in_strict_mode() {
    let model = AssetPath::new("scene.fbx").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(model.clone(), sidecar_scene().into_bytes());
    let error = importer(ImportMode::Strict)
        .read_asset(&io, &model)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::Asset { path, .. } if path.as_str() == "image.png")
            && error.is_not_found(),
        "{error:?}"
    );
}

#[test]
fn missing_sidecar_backend_preserves_no_backend_in_strict_mode() {
    let error = importer(ImportMode::Strict)
        .read_bytes("scene.fbx", sidecar_scene().as_bytes())
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::Reference { origin, reference, .. }
            if origin.as_str() == "scene.fbx" && reference == "image.png")
            && matches!(error.io_error(), Some(IoError::NoBackend)),
        "{error:?}"
    );
}

#[test]
fn sidecar_permission_denied_is_fatal_in_both_modes() {
    let model = AssetPath::new("scene.fbx").unwrap();
    let mut io = ObservedIo {
        sidecar_open_error: Some(|| std::io::Error::from(ErrorKind::PermissionDenied).into()),
        ..ObservedIo::default()
    };
    io.memory
        .insert(model.clone(), sidecar_scene().into_bytes());
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        let error = importer(mode).read_asset(&io, &model).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::Asset {
                path, source: IoError::Io(source)
            } if path.as_str() == "image.png" && source.kind() == ErrorKind::PermissionDenied),
            "{mode:?}: {error:?}"
        );
    }
}

#[test]
fn unsupported_sidecar_resolution_is_fatal_in_both_modes() {
    let model = AssetPath::new("scene.fbx").unwrap();
    let mut io = ObservedIo {
        resolve_error: Some(|| IoError::Unsupported),
        ..ObservedIo::default()
    };
    io.memory
        .insert(model.clone(), sidecar_scene().into_bytes());
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        let error = importer(mode).read_asset(&io, &model).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::Reference {
                origin, reference, source: IoError::Unsupported,
            } if origin == &model && reference == "image.png"),
            "{mode:?}: {error:?}"
        );
    }
}

#[test]
fn missing_or_empty_sidecars_warn_in_lenient_mode() {
    let input = sidecar_scene();
    let model = AssetPath::new("scene.fbx").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(model.clone(), input.as_bytes());
    let lenient = importer(ImportMode::Lenient);
    let missing = lenient.read_asset(&io, &model).unwrap();
    io.insert(AssetPath::new("image.png").unwrap(), b"".as_slice());
    for report in [
        missing,
        lenient.read_asset(&io, &model).unwrap(),
        lenient.read_bytes("scene.fbx", input.as_bytes()).unwrap(),
    ] {
        assert!(report.scene.images.is_empty());
        assert!(report.scene.textures.is_empty());
        assert!(matches!(
            report.diagnostics.as_slice(),
            [diagnostic] if diagnostic.code == "fbx.texture_reference"
        ));
    }
}

#[test]
fn embedded_decoding_shares_the_total_byte_budget_with_the_document() {
    let image_len = 96 * 1024;
    let encoded = STANDARD.encode(vec![0xA5; image_len]);
    let input = ascii(
        &format!(
            r#"
            Material: 1, "Material::Surface", "" {{}}
            Texture: 2, "Texture::File", "" {{ Content: , "{encoded}" }}
        "#
        ),
        r#"C: "OP",2,1,"DiffuseColor""#,
    );
    let limits = ImportLimits::default().with_max_image_bytes(image_len as u64);
    let error = importer(ImportMode::Lenient)
        .with_limits(limits.with_max_total_bytes((input.len() + image_len / 2) as u64))
        .read_bytes("budget.fbx", input.as_bytes())
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "FBX image bytes",
            ..
        }
    ));

    let report = importer(ImportMode::Lenient)
        .with_limits(limits.with_max_total_bytes((input.len() + image_len + image_len / 2) as u64))
        .read_bytes("budget.fbx", input.as_bytes())
        .unwrap();
    let ImageData::Encoded { bytes, .. } = &report.scene.images[0].data else {
        panic!("expected the embedded image bytes");
    };
    assert_eq!(bytes.len(), image_len);
    assert!(bytes.iter().all(|&byte| byte == 0xa5));
}

#[derive(Default)]
struct ObservedIo {
    memory: MemoryAssetIo,
    resolutions: AtomicUsize,
    cancel_sidecar: Option<CancellationToken>,
    resolve_error: Option<fn() -> IoError>,
    sidecar_open_error: Option<fn() -> IoError>,
}

impl AssetIo for ObservedIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        if path.as_str() == "image.png" {
            if let Some(error) = self.sidecar_open_error {
                return Err(error());
            }
            if let Some(token) = &self.cancel_sidecar {
                token.cancel();
            }
        }
        self.memory.open(path)
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        self.resolutions.fetch_add(1, Ordering::Relaxed);
        if let Some(error) = self.resolve_error {
            return Err(error());
        }
        self.memory.resolve(origin, reference)
    }
}

fn binary_node(
    out: &mut Vec<u8>,
    name: &str,
    props: &[Vec<u8>],
    children: impl FnOnce(&mut Vec<u8>),
) {
    let start = out.len();
    out.extend([0; 12]);
    out.push(u8::try_from(name.len()).unwrap());
    out.extend(name.as_bytes());
    for prop in props {
        out.extend(prop);
    }
    let child_start = out.len();
    children(out);
    if out.len() != child_start {
        out.extend([0; 13]);
    }
    let end = u32::try_from(out.len()).unwrap();
    let prop_bytes = u32::try_from(child_start - start - 13 - name.len()).unwrap();
    out[start..start + 4].copy_from_slice(&end.to_le_bytes());
    out[start + 4..start + 8].copy_from_slice(&u32::try_from(props.len()).unwrap().to_le_bytes());
    out[start + 8..start + 12].copy_from_slice(&prop_bytes.to_le_bytes());
}

fn id(id: i64) -> Vec<u8> {
    [b"L".as_slice(), &id.to_le_bytes()].concat()
}

fn text(text: &str) -> Vec<u8> {
    payload(b'S', text.as_bytes())
}

fn payload(kind: u8, value: &[u8]) -> Vec<u8> {
    [
        &[kind][..],
        &u32::try_from(value.len()).unwrap().to_le_bytes(),
        value,
    ]
    .concat()
}
