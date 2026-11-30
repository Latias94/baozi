use baozi_core::{
    AlphaMode, BlendMode, CancellationToken, ColorInterpretation, ImageData, TexelFilter,
    TextureAddressMode, TextureBlendOp, TextureChannelSwizzle, TextureRole, Vec2,
};
use baozi_format_usd::UsdImporter;
use baozi_import::{
    AssetDependency, AssetHandle, AssetIo, AssetPath, DependencyKind, ImageLoadPolicy,
    ImportErrorKind, ImportLimits, ImportMode, Importer, IoError, MemoryAssetIo,
};

// Both layers are original Baozi fixtures under MIT OR Apache-2.0. The binary layer is an
// Sdf.Layer.Export of the 116-line USDA using Pixar OpenUSD 25.11 with
// USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0.
const STANDARD: &str = include_str!("fixtures/materialx_standard.usda");
const CRATE: &[u8] = include_bytes!("fixtures/materialx_standard.usdc");
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0dIDAT\x78\x9c\x63\x68\x58\x70\xe0\x3f\0\x06\x64\x02\xe0\xab\x0c\x47\x78\0\0\0\0IEND\xae\x42\x60\x82";

fn importer(mode: ImportMode) -> Importer {
    Importer::default()
        .with_format(UsdImporter)
        .with_mode(mode)
        .with_image_load_policy(ImageLoadPolicy::ExternalRefOnly)
}

#[test]
fn standard_surface_projects_pbr_and_sampling_from_both_sdf_encodings() {
    let importer = importer(ImportMode::Strict);
    assert_eq!(&CRATE[..12], b"PXR-USDC\x00\x08\x00\x00");
    let text = importer
        .read_bytes("materialx_standard.usda", STANDARD.as_bytes())
        .unwrap();
    let crate_ = importer
        .read_bytes("materialx_standard.usdc", CRATE)
        .unwrap();
    assert!(text.diagnostics.is_empty());
    assert!(crate_.diagnostics.is_empty());
    assert_eq!(text.scene, crate_.scene);

    let scene = text.scene;
    scene.validate().unwrap();
    let primitive = &scene.meshes[0].primitives[0];
    let material = &scene[primitive.material.unwrap()];
    let pbr = material.pbr_metallic_roughness.unwrap();
    assert_eq!(pbr.base_color, [0.25, 0.25, 0.25, 0.875]);
    assert_eq!(pbr.metallic, 0.375);
    assert_eq!(pbr.roughness, 0.5);
    assert_eq!(material.ior, Some(1.625));
    assert_eq!(material.specular.unwrap().factor, 0.75);
    assert_eq!(material.specular.unwrap().color, [0.5, 0.75, 1.0]);
    assert_eq!(material.clearcoat.unwrap().factor, 0.25);
    assert_eq!(material.clearcoat.unwrap().roughness, 0.375);
    assert_eq!(material.sheen.unwrap().color, [0.125, 0.25, 0.5]);
    assert_eq!(material.sheen.unwrap().roughness, 0.625);
    assert_eq!(material.transmission.unwrap().factor, 0.125);
    assert_eq!(material.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(
        material
            .emissive
            .map(|value| value * material.emissive_strength),
        [1.0, 0.5, 0.25]
    );

    let color = material.binding(TextureRole::BaseColor).unwrap();
    let texture = &scene[color.texture];
    let sampler = &scene[texture.sampler.unwrap()];
    assert_eq!(sampler.address_u, TextureAddressMode::MirroredRepeat);
    assert_eq!(sampler.address_v, TextureAddressMode::ClampToEdge);
    assert_eq!(sampler.magnification, TexelFilter::Nearest);
    assert_eq!(sampler.minification, TexelFilter::Nearest);
    assert_eq!(color.swizzle, TextureChannelSwizzle::RGB);
    assert_eq!(color.color_interpretation, ColorInterpretation::SrgbColor);
    assert_eq!(color.blend_op, TextureBlendOp::Multiply);
    assert_eq!(
        primitive.texcoords[color.uv_set as usize].name.as_deref(),
        Some("st1")
    );
    let placed = color.transform.apply(Vec2::new(1.0, 0.5));
    assert!((placed - Vec2::new(0.375, 0.0)).length() < 1e-6);
    assert!(
        matches!(&scene[texture.image].data, ImageData::External { uri, .. }
        if uri == "materialx_color.png")
    );

    let normal = material.binding(TextureRole::Normal).unwrap();
    assert_eq!(normal.strength, 0.375);
    assert_eq!(normal.color_interpretation, ColorInterpretation::Data);
    assert_eq!(
        primitive.texcoords[normal.uv_set as usize].name.as_deref(),
        Some("st")
    );
    assert_eq!(text.observed_assets.len(), 1);
    assert_eq!(crate_.observed_assets.len(), 1);
}

#[test]
fn materialx_invalid_connection_warns_and_cycle_is_fatal() {
    let invalid = STANDARD.replace(
        "/Paint/Graph/Color.outputs:out>",
        "/Paint/Graph/Absent.outputs:out>",
    );
    let strict = importer(ImportMode::Strict);
    let lenient = importer(ImportMode::Lenient);
    let error = strict
        .read_bytes("invalid.usda", invalid.as_bytes())
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("cannot resolve /Paint/Graph/Absent"),
        "{error}"
    );
    let report = lenient
        .read_bytes("invalid.usda", invalid.as_bytes())
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "usd.material_connection")
    );
    assert!(
        report.scene.materials[0]
            .binding(TextureRole::BaseColor)
            .is_none()
    );

    for output in [
        "/Paint/Graph/Tinted.outputs:out>",
        "/Paint/Graph/Surface.outputs:out>",
    ] {
        let cycle = STANDARD.replace("/Paint/Graph/Color.outputs:out>", output);
        for importer in [&strict, &lenient] {
            let error = importer
                .read_bytes("cycle.usda", cycle.as_bytes())
                .unwrap_err();
            assert!(error.to_string().contains("cyclic"), "{error}");
        }
    }
}

#[test]
fn preview_surface_universal_context_still_resolves() {
    let source = STANDARD.replace(
        "    token outputs:mtlx:surface.connect = </Paint/Graph.outputs:surface>\n",
        "",
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("universal.usda", source.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(
        report.scene.materials[0]
            .pbr_metallic_roughness
            .unwrap()
            .base_color,
        [0.0, 1.0, 0.0, 1.0]
    );
    assert!(report.scene.images.is_empty());

    let dangling = STANDARD.replace(
        "</Paint/Graph.outputs:surface>",
        "</Paint/Absent.outputs:surface>",
    );
    assert!(
        importer(ImportMode::Strict)
            .read_bytes("broken_mtlx.usda", dangling.as_bytes())
            .is_err()
    );
    let fallback = importer(ImportMode::Lenient)
        .read_bytes("broken_mtlx.usda", dangling.as_bytes())
        .unwrap();
    assert!(
        fallback
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "usd.material_connection")
    );
    assert_eq!(fallback.scene, report.scene);
}

#[test]
fn materialx_preview_surface_accepts_scalar_image_and_constant_workflow() {
    let source = STANDARD.replace(
        "ND_standard_surface_surfaceshader",
        "ND_UsdPreviewSurface_surfaceshader",
    );
    let start = source
        .find("            float inputs:base.connect")
        .unwrap();
    let end = source[start..]
        .find("            token outputs:out")
        .unwrap()
        + start;
    let mut source = source;
    source.replace_range(
        start..end,
        r#"            int inputs:useSpecularWorkflow.connect = </Paint/Graph/Workflow.outputs:out>
            color3f inputs:specularColor = (0.125, 0.25, 0.5)
            float inputs:roughness.connect = </Paint/Graph/Roughness.outputs:out>
            float inputs:opacity = 0.25
            float inputs:opacityThreshold = 0.5
"#,
    );
    source = source.replace(
        "        def Shader \"Amount\"",
        r#"        def Shader "Roughness"
        {
            uniform token info:id = "ND_image_float"
            asset inputs:file = @materialx_roughness.png@
            float outputs:out
        }
        def Shader "Workflow"
        {
            uniform token info:id = "ND_constant_integer"
            int inputs:value = 1
            int outputs:out
        }
        def Shader "Amount""#,
    );
    let source = source.replace(
        "    token outputs:mtlx:surface.connect = </Paint/Graph.outputs:surface>\n    token outputs:surface.connect = </Paint/Universal.outputs:surface>",
        "    token outputs:surface.connect = </Paint/Graph.outputs:surface>",
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("materialx_preview.usda", source.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let material = &report.scene.materials[0];
    assert_eq!(material.alpha_mode, AlphaMode::Mask { cutoff: 0.5 });
    let specular = material.pbr_specular_glossiness.unwrap();
    assert_eq!(specular.diffuse, [0.18, 0.18, 0.18, 0.25]);
    assert_eq!(specular.specular, [0.125, 0.25, 0.5]);
    let roughness = material.binding(TextureRole::Roughness).unwrap();
    assert_eq!(roughness.swizzle, TextureChannelSwizzle::RED);
    assert_eq!(roughness.color_interpretation, ColorInterpretation::Data);
}

#[test]
fn standard_surface_preserves_scalar_maps_and_weighted_sheen_and_emission() {
    let source = STANDARD
        .replace(
            "float inputs:specular = 0.75",
            "float inputs:specular.connect = </Paint/Graph/Scalar.outputs:out>",
        )
        .replace(
            "float inputs:coat = 0.25",
            "float inputs:coat.connect = </Paint/Graph/Scalar.outputs:out>",
        )
        .replace(
            "float inputs:coat_roughness = 0.375",
            "float inputs:coat_roughness.connect = </Paint/Graph/Scalar.outputs:out>",
        )
        .replace(
            "float inputs:transmission = 0.125",
            "float inputs:transmission.connect = </Paint/Graph/Scalar.outputs:out>",
        )
        .replace(
            "float inputs:sheen_roughness = 0.625",
            "float inputs:sheen_roughness.connect = </Paint/Graph/Scalar.outputs:out>",
        )
        .replace(
            "color3f inputs:sheen_color = (0.25, 0.5, 1)",
            "color3f inputs:sheen_color.connect = </Paint/Graph/Color.outputs:out>",
        )
        .replace(
            "color3f inputs:opacity = (0.875, 0.875, 0.875)",
            "color3f inputs:opacity.connect = </Paint/Graph/Alpha.outputs:out>",
        )
        .replace(
            "float inputs:emission = 2",
            "float inputs:emission.connect = </Paint/Graph/Scalar.outputs:out>",
        )
        .replace(
            "        def Shader \"Amount\"",
            r#"        def Shader "Scalar"
        {
            uniform token info:id = "ND_image_float"
            asset inputs:file = @materialx_scalar.png@
            float inputs:default = 0.25
            float outputs:out
        }
        def Shader "Alpha"
        {
            uniform token info:id = "ND_multiply_color3FA"
            color3f inputs:in1 = (0.5, 0.5, 0.5)
            float inputs:in2.connect = </Paint/Graph/Scalar.outputs:out>
            color3f outputs:out
        }
        def Shader "Amount""#,
        );
    let report = importer(ImportMode::Strict)
        .read_bytes("textured.usda", source.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let material = &report.scene.materials[0];
    let reference = material.binding(TextureRole::Clearcoat).unwrap().texture;
    for role in [
        TextureRole::Clearcoat,
        TextureRole::ClearcoatRoughness,
        TextureRole::SpecularFactor,
        TextureRole::Transmission,
        TextureRole::SheenRoughness,
        TextureRole::Opacity,
    ] {
        let binding = material.binding(role).unwrap();
        assert_eq!(binding.texture, reference, "{role:?}");
        assert_eq!(binding.swizzle, TextureChannelSwizzle::RED, "{role:?}");
        assert_eq!(
            binding.color_interpretation,
            ColorInterpretation::Data,
            "{role:?}"
        );
    }
    assert_eq!(material.pbr_metallic_roughness.unwrap().base_color[3], 0.5);
    let sheen = material.binding(TextureRole::SheenColor).unwrap();
    assert_eq!(sheen.color_interpretation, ColorInterpretation::SrgbColor);
    assert_eq!(
        sheen.texture,
        material.binding(TextureRole::BaseColor).unwrap().texture
    );
    assert_eq!(material.sheen.unwrap().color, [0.5; 3]);
    let emission = material.binding(TextureRole::Emissive).unwrap();
    assert_eq!(emission.texture, reference);
    assert_eq!(
        emission.color_interpretation,
        ColorInterpretation::LinearColor
    );
    assert_eq!(
        emission.swizzle.as_slice(),
        &[baozi_core::TextureChannel::Red; 3]
    );
    assert_eq!(material.emissive, [0.5, 0.25, 0.125]);
}

#[test]
fn materialx_image_load_policies_share_the_usd_image_byte_budget() {
    let mut io = MemoryAssetIo::new();
    let path = AssetPath::new("models/materialx_standard.usda").unwrap();
    io.insert(path.clone(), STANDARD.as_bytes());
    for name in ["materialx_color.png", "materialx_normal.png"] {
        io.insert(AssetPath::new(format!("models/{name}")).unwrap(), PNG);
    }
    for policy in [ImageLoadPolicy::Skip, ImageLoadPolicy::ExternalRefOnly] {
        let report = importer(ImportMode::Strict)
            .with_image_load_policy(policy)
            .with_limits(ImportLimits {
                max_image_bytes: 0,
                ..ImportLimits::default()
            })
            .read_asset(&io, &path)
            .unwrap();
        assert_eq!(report.loaded_assets().count(), 1);
        if policy == ImageLoadPolicy::Skip {
            assert!(report.scene.images.is_empty());
            let material = &report.scene.materials[0];
            assert!(material.bindings.is_empty());
            assert_eq!(
                material.pbr_metallic_roughness.unwrap().base_color,
                [0.0625, 0.125, 0.25, 0.875]
            );
        } else {
            assert_eq!(report.scene.images.len(), 2);
        }
    }
    let load = importer(ImportMode::Strict).with_image_load_policy(ImageLoadPolicy::Load);
    let report = load.read_asset(&io, &path).unwrap();
    assert_eq!(report.loaded_assets().count(), 3);
    assert!(report.scene.images.iter().all(
        |image| matches!(&image.data, ImageData::Encoded { bytes, .. } if bytes.as_ref() == PNG)
    ));
    let error = load
        .with_limits(ImportLimits {
            max_image_bytes: PNG.len() as u64,
            ..ImportLimits::default()
        })
        .read_asset(&io, &path)
        .unwrap_err();
    assert!(error.to_string().contains("image bytes"), "{error}");

    struct CancelOnImage<'a> {
        assets: &'a MemoryAssetIo,
        cancellation: CancellationToken,
    }
    impl AssetIo for CancelOnImage<'_> {
        fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
            if path.extension() == Some("png") {
                self.cancellation.cancel();
            }
            self.assets.open(path)
        }

        fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
            self.assets.resolve(origin, reference)
        }
    }
    let io = CancelOnImage {
        assets: &io,
        cancellation: CancellationToken::new(),
    };
    let error = importer(ImportMode::Lenient)
        .with_image_load_policy(ImageLoadPolicy::Load)
        .with_cancellation(io.cancellation.clone())
        .read_asset(&io, &path)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::Cancelled),
        "{error}"
    );
}

#[test]
fn unrepresentable_materialx_inputs_and_sampling_are_diagnosed() {
    let cases = [
        (
            STANDARD.replace(
                "float inputs:metalness = 0.375",
                "float inputs:subsurface = 0.5",
            ),
            "usd.materialx_input",
            "inputs:subsurface",
        ),
        (
            STANDARD.replace("\"closest\"", "\"cubic\""),
            "usd.texture_filter",
            "inputs:filtertype",
        ),
        (
            STANDARD.replace(
                "color3f inputs:opacity = (0.875, 0.875, 0.875)",
                "color3f inputs:opacity.connect = </Paint/Graph/Color.outputs:out>",
            ),
            "usd.material_opacity",
            "inputs:opacity",
        ),
        (
            STANDARD
                .replace("inputs:operationorder = 0", "inputs:operationorder = 1")
                .replace("inputs:rotate = 90", "inputs:rotate = 45"),
            "usd.texture_transform",
            "inputs:texcoord",
        ),
    ];
    for (source, code, property) in cases {
        let report = importer(ImportMode::Lenient)
            .read_bytes("loss.usda", source.as_bytes())
            .unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code && diagnostic.message.contains(property))
        );
        let error = importer(ImportMode::Strict)
            .read_bytes("loss.usda", source.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains(property), "{error}");
    }
}

#[test]
fn object_space_normalmaps_cannot_bind_as_tangent_space() {
    let tangent = STANDARD.replace(
        "float inputs:scale = 0.375",
        "float inputs:scale = 0.375\n            string inputs:space = \"tangent\"",
    );
    let strict = importer(ImportMode::Strict);
    let reference = strict
        .read_bytes("normal.usda", STANDARD.as_bytes())
        .unwrap();
    let explicit = strict
        .read_bytes("normal.usda", tangent.as_bytes())
        .unwrap();
    assert_eq!(explicit.scene, reference.scene);
    assert!(explicit.diagnostics.is_empty());

    let object = tangent.replace("\"tangent\"", "\"object\"");
    for source in [
        object.clone(),
        object
            .replace("ND_normalmap_float", "ND_normalmap_vector2")
            .replace(
                "float inputs:scale = 0.375",
                "float2 inputs:scale = (0.375, 0.375)",
            ),
    ] {
        let error = strict
            .read_bytes("normal.usda", source.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains("inputs:space"), "{error}");
        let report = importer(ImportMode::Lenient)
            .read_bytes("normal.usda", source.as_bytes())
            .unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "usd.materialx_normal");
        assert!(report.diagnostics[0].message.contains("inputs:space"));
        let material = &report.scene.materials[0];
        assert!(material.binding(TextureRole::Normal).is_none());
        assert!(material.binding(TextureRole::BaseColor).is_some());
        assert_eq!(report.scene.images.len(), 1);
    }
}

#[test]
fn place2d_omission_matches_the_materialx_1_39_3_constant_not_uv0() {
    let connected = "float2 inputs:texcoord.connect = </Paint/Graph/UV.outputs:out>";
    let constant = STANDARD.replace(connected, "float2 inputs:texcoord = (0, 0)");
    let importer = importer(ImportMode::Strict);
    let explicit = importer
        .read_bytes("place2d.usda", constant.as_bytes())
        .unwrap();
    let omitted = importer
        .read_bytes(
            "place2d.usda",
            constant
                .replace("float2 inputs:texcoord = (0, 0)", "")
                .as_bytes(),
        )
        .unwrap();
    assert!(omitted.diagnostics.is_empty());
    assert_eq!(omitted.scene, explicit.scene);
    let material = &omitted.scene.materials[0];
    let binding = material.binding(TextureRole::BaseColor).unwrap();
    assert_eq!(binding.transform.scale, Vec2::ZERO);
}

#[test]
fn materialx_string_image_dependencies_resolve_like_asset_paths() {
    let source = STANDARD
        .replace(
            "asset inputs:file = @materialx_color.png@",
            "string inputs:file = \"textures/materialx_color.png\"",
        )
        .replace(
            "float inputs:baseWeight = 0.5",
            "float inputs:baseWeight = 0.5\n        string inputs:ignore = \"not_an_asset.png\"",
        );
    let name = "layers/materialx.usda";
    let importer = importer(ImportMode::Strict);
    let dependencies = importer
        .list_dependencies_bytes(name, source.as_bytes())
        .unwrap();
    assert!(dependencies.contains(&AssetDependency::new(
        "textures/materialx_color.png",
        Some(AssetPath::new("layers/textures/materialx_color.png").unwrap()),
        DependencyKind::Image,
        false,
    )));
    assert_eq!(dependencies.len(), 2);
    let report = importer.read_bytes(name, source.as_bytes()).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.scene.images.len(), 2);
}

#[test]
fn materialx_string_image_dependencies_follow_node_graph_ports() {
    let source = STANDARD
        .replace(
            "asset inputs:file = @materialx_color.png@",
            "string inputs:file.connect = </Paint/Graph.outputs:texture>",
        )
        .replace(
            "float inputs:baseWeight = 0.5",
            r#"float inputs:baseWeight = 0.5
        string inputs:texture = "textures/connected.png"
        string outputs:texture.connect = </Paint/Graph.inputs:texture>
        string inputs:file = "unused_graph_file.png"
        string inputs:label = "notes.png"
        def Shader "NotAnImage" {
            uniform token info:id = "ND_image_custom"
            string inputs:file.connect = </Paint/Graph.inputs:label>
        }"#,
        );
    let name = "layers/materialx.usda";
    let importer = importer(ImportMode::Strict);
    let dependencies = importer
        .list_dependencies_bytes(name, source.as_bytes())
        .unwrap();
    assert!(dependencies.contains(&AssetDependency::new(
        "textures/connected.png",
        Some(AssetPath::new("layers/textures/connected.png").unwrap()),
        DependencyKind::Image,
        false,
    )));
    assert_eq!(dependencies.len(), 2, "{dependencies:?}");

    let report = importer.read_bytes(name, source.as_bytes()).unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    let color = scene.materials[0].binding(TextureRole::BaseColor).unwrap();
    assert!(
        matches!(&scene[scene[color.texture].image].data, ImageData::External { uri, .. }
            if uri == "layers/textures/connected.png")
    );
}

#[test]
fn materialx_image_color_space_belongs_to_the_consumed_file_opinion() {
    let source = STANDARD
        .replace(
            "float inputs:baseWeight = 0.5",
            "float inputs:baseWeight = 0.5\n        asset inputs:colorFile = @source.png@ (colorSpace = \"srgb_texture\")",
        )
        .replace(
            "asset inputs:file = @materialx_color.png@ (colorSpace = \"srgb_texture\")",
            "asset inputs:file = @unused.png@ (colorSpace = \"unrecognized\")\n            asset inputs:file.connect = </Paint/Graph.inputs:colorFile>",
        );
    let importer = importer(ImportMode::Strict);
    for source in [
        source.clone(),
        source.replace(" (colorSpace = \"srgb_texture\")", ""),
    ] {
        let report = importer
            .read_bytes("color.usda", source.as_bytes())
            .unwrap();
        assert!(report.diagnostics.is_empty());
        let scene = report.scene;
        let binding = scene.materials[0].binding(TextureRole::BaseColor).unwrap();
        assert_eq!(binding.color_interpretation, ColorInterpretation::SrgbColor);
        let ImageData::External { uri, .. } =
            &scene.images[scene[binding.texture].image.index()].data
        else {
            panic!("expected the connected image path");
        };
        assert_eq!(uri, "source.png");
    }
}

#[test]
fn lost_black_sheen_does_not_load_an_orphan_roughness_texture() {
    let source = STANDARD
        .replace(
            "color3f inputs:sheen_color = (0.25, 0.5, 1)",
            "color3f inputs:sheen_color.connect = </Paint/Graph/Sheen.outputs:out>",
        )
        .replace(
            "float inputs:sheen_roughness = 0.625",
            "float inputs:sheen_roughness.connect = </Paint/Graph/Fuzz.outputs:out>",
        )
        .replace(
            "        def Shader \"Amount\"",
            r#"        def Shader "Sheen"
        {
            uniform token info:id = "ND_image_color3"
            asset inputs:file = @missing.png@
            color3f outputs:out
        }
        def Shader "Fuzz"
        {
            uniform token info:id = "ND_image_float"
            asset inputs:file = @sheen_roughness.png@
            float outputs:out
        }
        def Shader "Amount""#,
        );
    let mut assets = MemoryAssetIo::new();
    for name in [
        "materialx_color.png",
        "materialx_normal.png",
        "sheen_roughness.png",
    ] {
        assets.insert(AssetPath::new(name).unwrap(), PNG.to_vec());
    }
    let root = AssetPath::new("sheen.usda").unwrap();
    assets.insert(root.clone(), source.into_bytes());
    let report = importer(ImportMode::Lenient)
        .with_image_load_policy(ImageLoadPolicy::Load)
        .read_asset(&assets, &root)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    let material = &report.scene.materials[0];
    assert!(material.sheen.is_none());
    assert!(material.binding(TextureRole::SheenRoughness).is_none());
    assert_eq!(report.scene.images.len(), 2);
    report.scene.validate().unwrap();
}

#[test]
fn standard_surface_opacity_uses_materialx_luminance() {
    let source = STANDARD.replace("(0.875, 0.875, 0.875)", "(0.875, 0.5, 0.25)");
    let report = importer(ImportMode::Strict)
        .read_bytes("opacity.usda", source.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let opacity = report.scene.materials[0]
        .pbr_metallic_roughness
        .unwrap()
        .base_color[3];
    assert!((opacity - 0.5886634).abs() < 1e-7, "{opacity}");
}

#[test]
fn materialx_shared_graph_memo_does_not_hide_overlong_paths() {
    let source = STANDARD
        .replace(
            "float inputs:metalness = 0.375",
            "float inputs:metalness.connect = </Paint/Graph/Amount.outputs:out>",
        )
        .replace(
            "float inputs:specular_roughness.connect = </Paint/Graph/Amount.outputs:out>",
            "float inputs:specular_roughness.connect = </Paint/Graph/Deep0.outputs:out>",
        );
    let mut nodes = String::new();
    for (name, input) in [
        ("Deep0", "Deep1"),
        ("Deep1", "Deep2"),
        ("Deep2", "Deep3"),
        ("Deep3", "Amount"),
    ] {
        nodes.push_str(&format!(
            r#"        def Shader "{name}"
        {{
            uniform token info:id = "ND_multiply_float"
            float inputs:in1.connect = </Paint/Graph/{input}.outputs:out>
            float inputs:in2 = 0.5
            float outputs:out
        }}
"#
        ));
    }
    let source = source.replace(
        "        def Shader \"Amount\"",
        &(nodes + "        def Shader \"Amount\""),
    );
    let importer = importer(ImportMode::Strict);
    let report = importer.read_bytes("dag.usda", source.as_bytes()).unwrap();
    assert_eq!(
        report.scene.materials[0]
            .pbr_metallic_roughness
            .unwrap()
            .roughness,
        0.03125
    );
    let error = importer
        .with_limits(ImportLimits {
            max_depth: 7,
            ..ImportLimits::default()
        })
        .read_bytes("dag.usda", source.as_bytes())
        .unwrap_err();
    assert!(
        error.to_string().contains("shader connection depth"),
        "{error}"
    );
}
