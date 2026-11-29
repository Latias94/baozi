use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, ImageData, ShadingModel, TextureAddressMode,
    TextureBlendOp, TextureChannel, TextureChannelSwizzle, TextureRole, Vec2,
};
use baozi_import::{
    AssetPath, ImportError, ImportErrorKind, ImportLimits, ImportMode, ImportReport, Importer,
    IoError, MemoryAssetIo,
};

use crate::UsdImporter;

const RGBA: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0dIDAT\x78\x9c\x63\x50\x75\x68\x38\0\0\x03\x19\x01\xa6\xbe\xad\x8e\xd3\0\0\0\0IEND\xae\x42\x60\x82";
const GRAY_ALPHA: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x04\0\0\0\xb5\x1c\x0c\x02\0\0\0\x0bIDAT\x78\x9c\x63\x50\x3d\0\0\x01\x0d\0\xe6\xf3\x2e\xdc\xdd\0\0\0\0IEND\xae\x42\x60\x82";

const READER: &str = r#"
    def Shader "Reader" {
        uniform token info:id = "UsdPrimvarReader_float2"
        string inputs:varname.connect = </Surface.inputs:uv>
        float2 outputs:result
    }
"#;

#[test]
fn mesh_double_sided_opinions_split_shared_materials_and_supply_an_unbound_default() {
    let mut source = surface("float inputs:roughness = 0.25", "");
    source.push_str(&triangle("Single", false));
    source.push_str(&triangle("Double", false).replace(
        "uniform token subdivisionScheme",
        "uniform bool doubleSided = true\n            uniform token subdivisionScheme",
    ));
    source.push_str(&triangle("Unbound", false).replace(
        "rel material:binding = </Surface>",
        "uniform bool doubleSided = true",
    ));
    let scene = read(&source, None, ImportMode::Strict, u64::MAX)
        .unwrap()
        .scene;
    let materials: Vec<_> = scene
        .meshes
        .iter()
        .map(|mesh| mesh.primitives[0].material.unwrap())
        .collect();
    assert_ne!(materials[0], materials[1]);
    assert!(!scene[materials[0]].double_sided);
    assert!(scene[materials[1]].double_sided);
    assert_eq!(
        scene[materials[0]].pbr_metallic_roughness,
        scene[materials[1]].pbr_metallic_roughness
    );
    assert!(scene[materials[2]].double_sided);
}

fn surface(inputs: &str, nodes: &str) -> String {
    format!(
        r##"#usda 1.0
        def Material "Surface" {{
            string inputs:uv = "st1"
            token outputs:surface.connect = </Surface/PBR.outputs:surface>
            def Shader "PBR" {{
                uniform token info:id = "UsdPreviewSurface"
                token outputs:surface
                {inputs}
            }}
            {nodes}
        }}
        "##
    )
}

fn triangle(name: &str, first_uv: bool) -> String {
    let st = if first_uv {
        "texCoord2f[] primvars:st = [(0, 0), (1, 0), (0, 1)] (interpolation = \"vertex\")"
    } else {
        ""
    };
    format!(
        r#"
        def Mesh "{name}" {{
            uniform token subdivisionScheme = "none"
            point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
            int[] faceVertexCounts = [3]
            int[] faceVertexIndices = [0, 1, 2]
            texCoord2f[] primvars:st1 = [(0, 0), (1, 0), (0, 1)] (interpolation = "vertex")
            {st}
            rel material:binding = </Surface>
        }}
        "#
    )
}

fn read(
    source: &str,
    image: Option<&'static [u8]>,
    mode: ImportMode,
    limit: u64,
) -> Result<ImportReport, ImportError> {
    let mut io = MemoryAssetIo::new();
    let entry = AssetPath::new("model/root.usda").unwrap();
    io.insert(entry.clone(), source.as_bytes());
    if let Some(image) = image {
        io.insert(AssetPath::new("model/rgba.png").unwrap(), image);
    }
    Importer::default()
        .with_format(UsdImporter)
        .with_mode(mode)
        .with_limits(ImportLimits {
            max_image_bytes: limit,
            ..ImportLimits::default()
        })
        .read_asset(&io, &entry)
}

#[test]
fn preview_network_preserves_uv_order_channels_color_and_sidecar_identity() {
    let mut source = surface(
        r#"
            color3f inputs:diffuseColor.connect = </Surface/Color.outputs:rgb>
            float inputs:opacity.connect = </Surface/Color.outputs:a>
            float inputs:opacityThreshold = 0.4
            float inputs:roughness.connect = </Surface/Normal.outputs:a>
            normal3f inputs:normal.connect = </Surface/Normal.outputs:rgb>
        "#,
        &format!(
            r#"
            {READER}
            def Shader "Transform" {{
                uniform token info:id = "UsdTransform2d"
                float2 inputs:in.connect = </Surface/Reader.outputs:result>
                float2 inputs:scale = (2, 3)
                float inputs:rotation = 90
                float2 inputs:translation = (0.25, 0.5)
                float2 outputs:result
            }}
            def Shader "Color" {{
                uniform token info:id = "UsdUVTexture"
                asset inputs:file = @./rgba.png@
                float2 inputs:st.connect = </Surface/Transform.outputs:result>
                token inputs:wrapS = "mirror"
                token inputs:wrapT = "clamp"
                float4 inputs:scale = (0.5, 0.75, 1, 1)
                float3 outputs:rgb
                float outputs:a
            }}
            def Shader "Normal" {{
                uniform token info:id = "UsdUVTexture"
                asset inputs:file = @nested/../rgba.png@
                float2 inputs:st.connect = </Surface/Reader.outputs:result>
                token inputs:wrapS = "mirror"
                token inputs:wrapT = "clamp"
                token inputs:sourceColorSpace = "raw"
                float4 inputs:scale = (2, 2, 2, 1)
                float4 inputs:bias = (-1, -1, -1, 0)
                float3 outputs:rgb
                float outputs:a
            }}
            "#,
        ),
    );
    for (name, first_uv) in [("One", false), ("Two", true), ("Three", true)] {
        source.push_str(&triangle(name, first_uv));
    }
    let report = read(&source, Some(RGBA), ImportMode::Strict, RGBA.len() as u64).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.loaded_assets().count(), 2);
    let scene = report.scene;
    scene.validate().unwrap();
    assert_eq!(
        (
            scene.images.len(),
            scene.textures.len(),
            scene.materials.len()
        ),
        (1, 1, 2)
    );
    let ids: Vec<_> = scene
        .meshes
        .iter()
        .map(|mesh| mesh.primitives[0].material.unwrap())
        .collect();
    assert_ne!(ids[0], ids[1]);
    assert_eq!(ids[1], ids[2]);
    let material = &scene[ids[1]];
    assert_eq!(material.alpha_mode, AlphaMode::Mask { cutoff: 0.4 });
    let color = material.binding(TextureRole::BaseColor).unwrap();
    assert_eq!(color.color_interpretation, ColorInterpretation::SrgbColor);
    assert_eq!(color.blend_op, TextureBlendOp::Multiply);
    assert_eq!(
        material.pbr_metallic_roughness.unwrap().base_color,
        [0.5, 0.75, 1.0, 1.0]
    );
    let alpha = material.binding(TextureRole::Opacity).unwrap();
    assert_eq!(alpha.swizzle, TextureChannelSwizzle::ALPHA);
    assert_eq!(alpha.color_interpretation, ColorInterpretation::Data);
    let normal = material.binding(TextureRole::Normal).unwrap();
    assert_eq!(normal.color_interpretation, ColorInterpretation::Data);
    assert_eq!(normal.uv_set, 1);
    assert_eq!(
        material.binding(TextureRole::Roughness).unwrap().swizzle,
        TextureChannelSwizzle::ALPHA
    );
    assert_eq!(
        scene[ids[0]]
            .binding(TextureRole::BaseColor)
            .unwrap()
            .uv_set,
        0
    );
    assert_eq!(color.uv_set, 1);
    assert_eq!(color.swizzle, TextureChannelSwizzle::RGB);
    let point = color.transform.apply(Vec2::new(0.5, 0.25));
    assert!((point - Vec2::new(-0.5, 1.5)).length() < 1e-6);
    let sampler = &scene[scene[color.texture].sampler.unwrap()];
    assert_eq!(sampler.address_u, TextureAddressMode::MirroredRepeat);
    assert_eq!(sampler.address_v, TextureAddressMode::ClampToEdge);
}

#[test]
fn a_referenced_material_reads_its_declaring_layers_sidecar() {
    let mut source = surface(
        "color3f inputs:diffuseColor.connect = </Surface/Tex.outputs:rgb>",
        &format!(
            r#"
            {READER}
            def Shader "Tex" {{
                uniform token info:id = "UsdUVTexture"
                asset inputs:file = @rgba.png@
                float2 inputs:st.connect = <../Reader.outputs:result>
                token inputs:wrapS = "repeat"
                float3 outputs:rgb
            }}
            "#,
        ),
    );
    source.push_str(&triangle("Triangle", false));
    let child = format!(
        "#usda 1.0\ndef Xform \"Part\" {{ {} }}",
        source
            .strip_prefix("#usda 1.0\n")
            .unwrap()
            .replace("/Surface", "/Part/Surface")
            .replace(
                "material:binding = </Part/Surface>",
                "material:binding = <../Surface>"
            )
    );
    let mut io = MemoryAssetIo::new();
    let root = AssetPath::new("model/root.usda").unwrap();
    let child_path = AssetPath::new("model/layers/paint.usda").unwrap();
    let image_path = AssetPath::new("model/layers/rgba.png").unwrap();
    io.insert(root.clone(), b"#usda 1.0\ndef Xform \"A\" (prepend references = @layers/paint.usda@</Part>) {}\ndef Xform \"B\" (prepend references = @layers/paint.usda@</Part>) {}".as_slice());
    io.insert(child_path.clone(), child.into_bytes());
    io.insert(image_path.clone(), RGBA);
    io.insert(AssetPath::new("model/rgba.png").unwrap(), GRAY_ALPHA);
    let report = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &root)
        .unwrap();
    assert!(report.loaded_assets().eq([&root, &child_path, &image_path]));
    let scene = report.scene;
    assert_eq!(
        (
            scene.meshes.len(),
            scene.materials.len(),
            scene.images.len()
        ),
        (2, 1, 1)
    );
    let ImageData::Encoded { bytes, .. } = &scene.images[0].data else {
        panic!("expected the referenced layer's encoded texture");
    };
    assert_eq!(bytes.as_ref(), RGBA);
    let material = scene.materials[0].binding(TextureRole::BaseColor).unwrap();
    assert_eq!(
        scene[scene[material.texture].sampler.unwrap()].address_u,
        TextureAddressMode::Repeat
    );
}

#[test]
fn specular_workflow_keeps_factors_and_presence_opacity() {
    let mut source = surface(
        r#"
            int inputs:useSpecularWorkflow = 1
            color3f inputs:diffuseColor = (0.2, 0.3, 0.4)
            color3f inputs:specularColor = (0.4, 0.5, 0.6)
            color3f inputs:emissiveColor = (2, 0, 0)
            float inputs:roughness = 0.25
            float inputs:metallic.connect = </Unused.outputs:r>
            float inputs:clearcoatRoughness.connect = </Unused.outputs:r>
            float inputs:opacity = 0.4
            token inputs:opacityMode = "presence"
        "#,
        "",
    );
    source.push_str(&triangle("One", false));
    let report = read(&source, None, ImportMode::Strict, 0).unwrap();
    let material = &report.scene.materials[0];
    assert_eq!(material.shading_model, ShadingModel::PbrSpecularGlossiness);
    assert_eq!(material.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(material.emissive, [2.0, 0.0, 0.0]);
    let factors = material.pbr_specular_glossiness.unwrap();
    assert_eq!(factors.diffuse, [0.2, 0.3, 0.4, 0.4]);
    assert_eq!(factors.specular, [0.4, 0.5, 0.6]);
    assert_eq!(factors.glossiness, 0.75);

    let transparent = source.replace("\"presence\"", "\"transparent\"");
    assert!(read(&transparent, None, ImportMode::Strict, 0).is_err());
    let report = read(&transparent, None, ImportMode::Lenient, 0).unwrap();
    assert_eq!(report.diagnostics[0].code, "usd.material_opacity");
    assert_eq!(
        report.scene.materials[0].alpha_mode,
        AlphaMode::Blend(BlendMode::Alpha)
    );
}

#[test]
fn auto_gray_alpha_repeats_gray_and_preserves_the_alpha_channel() {
    let mut source = surface(
        r#"
            color3f inputs:diffuseColor.connect = </Surface/Tex.outputs:rgb>
            float inputs:opacity.connect = </Surface/Tex.outputs:a>
            float inputs:opacityThreshold = 0.5
        "#,
        &format!(
            r#"
            {READER}
            def Shader "Tex" {{
                uniform token info:id = "UsdUVTexture"
                asset inputs:file = @rgba.png@
                float2 inputs:st.connect = </Surface/Reader.outputs:result>
            }}
            "#,
        ),
    );
    source.push_str(&triangle("One", false));
    let scene = read(&source, Some(GRAY_ALPHA), ImportMode::Strict, u64::MAX)
        .unwrap()
        .scene;
    let material = &scene.materials[0];
    let color = material.binding(TextureRole::BaseColor).unwrap();
    assert_eq!(color.color_interpretation, ColorInterpretation::LinearColor);
    assert_eq!(
        color.swizzle,
        TextureChannelSwizzle::Three([TextureChannel::Red; 3])
    );
    assert_eq!(
        material.binding(TextureRole::Opacity).unwrap().swizzle,
        TextureChannelSwizzle::ALPHA
    );
    assert_eq!(
        scene[scene[color.texture].sampler.unwrap()].address_v,
        TextureAddressMode::ClampToBorder
    );
}

#[test]
fn lossy_data_transfer_and_missing_image_fall_back_without_dropping_the_surface() {
    let mut source = surface(
        r#"
            color3f inputs:diffuseColor = (0.25, 0.5, 0.75)
            float inputs:roughness.connect = </Surface/Tex.outputs:g>
        "#,
        &format!(
            r#"
            {READER}
            def Shader "Tex" {{
                uniform token info:id = "UsdUVTexture"
                asset inputs:file = @rgba.png@
                float2 inputs:st.connect = </Surface/Reader.outputs:result>
                token inputs:sourceColorSpace = "sRGB"
                float4 inputs:fallback = (0.1, 0.25, 0.75, 1)
            }}
            "#,
        ),
    );
    source.push_str(&triangle("One", false));
    let error = read(&source, Some(RGBA), ImportMode::Strict, u64::MAX).unwrap_err();
    assert!(error.to_string().contains("sRGB"));
    let error = read(&source, None, ImportMode::Strict, u64::MAX).unwrap_err();
    assert!(error.is_not_found(), "{error}");
    assert!(
        matches!(error.kind(), ImportErrorKind::Asset { path, .. } if path.as_str() == "model/rgba.png"),
        "{error}"
    );
    for (image, code) in [
        (Some(RGBA), "usd.texture_color_space"),
        (None, "usd.texture_asset"),
    ] {
        let report = read(&source, image, ImportMode::Lenient, u64::MAX).unwrap();
        assert_eq!(report.diagnostics[0].code, code);
        assert_eq!(
            report.diagnostics[0]
                .location
                .as_ref()
                .unwrap()
                .path
                .as_ref()
                .unwrap()
                .as_str(),
            "model/root.usda"
        );
        assert!(report.scene.materials[0].bindings.is_empty());
        let pbr = report.scene.materials[0].pbr_metallic_roughness.unwrap();
        assert_eq!(pbr.base_color, [0.25, 0.5, 0.75, 1.0]);
        assert_eq!(pbr.roughness, 0.25);
    }
    let error = read(
        &source,
        Some(RGBA),
        ImportMode::Lenient,
        RGBA.len() as u64 - 1,
    )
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
fn bytes_only_texture_import_falls_back_only_in_lenient_mode() {
    let mut source = surface(
        "color3f inputs:diffuseColor.connect = </Surface/Tex.outputs:rgb>",
        r#"
        def Shader "Tex" {
            uniform token info:id = "UsdUVTexture"
            asset inputs:file = @rgba.png@
            float4 inputs:fallback = (0.25, 0.5, 0.75, 1)
            float3 outputs:rgb
        }
        "#,
    );
    source.push_str(&triangle("One", false));
    let invalid_reference = source.replace("@rgba.png@", "@/rgba.png@");
    let read = |layer: &str, mode| {
        Importer::default()
            .with_format(UsdImporter)
            .with_mode(mode)
            .read_bytes("model/root.usda", layer.as_bytes())
    };
    let error = read(&source, ImportMode::Strict).unwrap_err();
    assert!(
        matches!(error.io_error(), Some(IoError::NoBackend)),
        "{error}"
    );
    assert!(
        matches!(error.kind(), ImportErrorKind::Reference { origin, reference, .. }
            if origin.as_str() == "model/root.usda" && reference == "rgba.png"),
        "{error}"
    );
    let error = read(&invalid_reference, ImportMode::Strict).unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::InvalidData { .. }),
        "{error}"
    );

    for layer in [&source, &invalid_reference] {
        let report = read(layer, ImportMode::Lenient).unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "usd.texture_asset");
        let material = &report.scene.materials[0];
        assert!(material.bindings.is_empty());
        assert_eq!(
            material.pbr_metallic_roughness.unwrap().base_color,
            [0.25, 0.5, 0.75, 1.0]
        );
    }
}
