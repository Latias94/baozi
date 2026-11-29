use baozi_core::{
    AlphaMode, BlendMode, ColorInterpretation, Material, PbrMetallicRoughness, TextureBlendOp,
    TextureChannel, TextureChannelSwizzle, TextureRole,
};
use baozi_format_usd::UsdImporter;
use baozi_import::{AssetPath, ImportMode, Importer, MemoryAssetIo};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0dIDAT\x78\x9c\x63\x50\x75\x68\x38\0\0\x03\x19\x01\xa6\xbe\xad\x8e\xd3\0\0\0\0IEND\xae\x42\x60\x82";
const MASK: &str = "float inputs:opacityThreshold = 0.375";

#[test]
fn shared_samples_recombine_across_shader_nodes_with_independent_factors() {
    let other = texture("paint.png", "Transform", "clamp", 0.75);
    let material = read(&other, "a", MASK);
    assert_eq!(material.bindings.len(), 2);
    assert_eq!(material.alpha_mode, AlphaMode::Mask { cutoff: 0.375 });
    assert_eq!(
        material.pbr_metallic_roughness.unwrap(),
        PbrMetallicRoughness {
            base_color: [1.0, 1.0, 1.0, 0.75],
            metallic: 0.25,
            roughness: 0.625,
        }
    );
    let base = material.binding(TextureRole::BaseColor).unwrap();
    assert_eq!(base.swizzle, TextureChannelSwizzle::RGBA);
    assert_eq!(base.color_interpretation, ColorInterpretation::SrgbColor);
    assert_eq!(base.blend_op, TextureBlendOp::Multiply);
    let packed = material.binding(TextureRole::MetallicRoughness).unwrap();
    assert_eq!(
        packed.swizzle,
        TextureChannelSwizzle::Two([TextureChannel::Red, TextureChannel::Blue])
    );
    assert_eq!(packed.strength, 1.0);
    assert_eq!(packed.color_interpretation, ColorInterpretation::Data);
    assert_eq!(packed.blend_op, TextureBlendOp::Multiply);
    assert_eq!(packed.texture, base.texture);
    assert_eq!((base.uv_set, packed.uv_set), (1, 1));
    assert_eq!(base.transform.offset.to_array(), [0.125, 0.25]);
    assert_eq!(packed.transform, base.transform);
}

#[test]
fn presence_opacity_still_blends_when_the_alpha_gain_is_one() {
    let other = texture("paint.png", "Transform", "clamp", 1.0);
    let material = read(&other, "a", "token inputs:opacityMode = \"presence\"");
    assert_eq!(material.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(material.pbr_metallic_roughness.unwrap().base_color[3], 1.0);
    assert_eq!(
        material.binding(TextureRole::BaseColor).unwrap().swizzle,
        TextureChannelSwizzle::RGBA
    );
    assert!(material.binding(TextureRole::Opacity).is_none());
}

#[test]
fn independent_images_samplers_uv_sets_and_transforms_keep_each_scalar_binding() {
    for (image, coordinates, wrap, same_sampling_parts) in [
        ("other.png", "Transform", "clamp", [false, true, true]),
        ("paint.png", "Transform", "mirror", [false, true, true]),
        ("paint.png", "DifferentUv", "clamp", [true, false, true]),
        (
            "paint.png",
            "DifferentTransform",
            "clamp",
            [true, true, false],
        ),
    ] {
        let other = texture(image, coordinates, wrap, 0.75);
        let material = read(&other, "a", MASK);
        assert_eq!(material.bindings.len(), 4, "{image}, {coordinates}, {wrap}");
        assert!(material.binding(TextureRole::MetallicRoughness).is_none());
        for (role, swizzle) in [
            (TextureRole::BaseColor, TextureChannelSwizzle::RGB),
            (TextureRole::Opacity, TextureChannelSwizzle::ALPHA),
            (TextureRole::Metallic, TextureChannelSwizzle::RED),
            (TextureRole::Roughness, TextureChannelSwizzle::BLUE),
        ] {
            assert_eq!(material.binding(role).unwrap().swizzle, swizzle);
        }
        for (left, right) in [
            (TextureRole::BaseColor, TextureRole::Opacity),
            (TextureRole::Metallic, TextureRole::Roughness),
        ] {
            let left = material.binding(left).unwrap();
            let right = material.binding(right).unwrap();
            assert_eq!(
                [
                    left.texture == right.texture,
                    left.uv_set == right.uv_set,
                    left.transform == right.transform,
                ],
                same_sampling_parts,
                "{image}, {coordinates}, {wrap}"
            );
        }
        let factors = material.pbr_metallic_roughness.unwrap();
        assert_eq!(
            (factors.metallic, factors.roughness, factors.base_color[3]),
            (0.25, 0.625, 0.75)
        );
    }
}

#[test]
fn raw_color_channel_opacity_keeps_its_own_transfer() {
    let other = texture("paint.png", "Transform", "clamp", 0.75);
    let material = read(&other, "r", MASK);
    let base = material.binding(TextureRole::BaseColor).unwrap();
    let opacity = material.binding(TextureRole::Opacity).unwrap();
    assert_eq!(base.texture, opacity.texture);
    assert_eq!(base.swizzle, TextureChannelSwizzle::RGB);
    assert_eq!(opacity.swizzle, TextureChannelSwizzle::RED);
    assert_eq!(opacity.color_interpretation, ColorInterpretation::Data);
    assert!(material.binding(TextureRole::MetallicRoughness).is_some());
}

fn texture(image: &str, coordinates: &str, wrap: &str, alpha_gain: f32) -> String {
    format!(
        r#"def Shader "Other" {{
            uniform token info:id = "UsdUVTexture"
            asset inputs:file = @{image}@
            token inputs:sourceColorSpace = "raw"
            token inputs:wrapS = "{wrap}"
            float2 inputs:st.connect = </Surface/{coordinates}.outputs:result>
            float4 inputs:scale = (1, 1, 0.625, {alpha_gain})
            float outputs:r
            float outputs:b
            float outputs:a
        }}"#
    )
}

fn read(other: &str, opacity_channel: &str, alpha: &str) -> Material {
    let layer = format!(
        r##"#usda 1.0
        def Material "Surface" {{
            token outputs:surface.connect = </Surface/PBR.outputs:surface>
            def Shader "PBR" {{
                uniform token info:id = "UsdPreviewSurface"
                color3f inputs:diffuseColor.connect = </Surface/Color.outputs:rgb>
                float inputs:opacity.connect = </Surface/Other.outputs:{opacity_channel}>
                float inputs:metallic.connect = </Surface/Metal.outputs:r>
                float inputs:roughness.connect = </Surface/Other.outputs:b>
                {alpha}
                token outputs:surface
            }}
            def Shader "Color" {{
                uniform token info:id = "UsdUVTexture"
                asset inputs:file = @./paint.png@
                token inputs:sourceColorSpace = "sRGB"
                token inputs:wrapS = "clamp"
                float2 inputs:st.connect = </Surface/Transform.outputs:result>
                float3 outputs:rgb
            }}
            def Shader "Metal" {{
                uniform token info:id = "UsdUVTexture"
                asset inputs:file = @./paint.png@
                token inputs:sourceColorSpace = "raw"
                token inputs:wrapS = "clamp"
                float2 inputs:st.connect = </Surface/Transform.outputs:result>
                float4 inputs:scale = (0.25, 1, 1, 1)
                float outputs:r
            }}
            {other}
            def Shader "Uv" {{
                uniform token info:id = "UsdPrimvarReader_float2"
                string inputs:varname = "st1"
                float2 outputs:result
            }}
            def Shader "OtherUv" {{
                uniform token info:id = "UsdPrimvarReader_float2"
                string inputs:varname = "st"
                float2 outputs:result
            }}
            def Shader "Transform" {{
                uniform token info:id = "UsdTransform2d"
                float2 inputs:translation = (0.125, 0.25)
                float2 inputs:in.connect = </Surface/Uv.outputs:result>
                float2 outputs:result
            }}
            def Shader "DifferentUv" {{
                uniform token info:id = "UsdTransform2d"
                float2 inputs:translation = (0.125, 0.25)
                float2 inputs:in.connect = </Surface/OtherUv.outputs:result>
                float2 outputs:result
            }}
            def Shader "DifferentTransform" {{
                uniform token info:id = "UsdTransform2d"
                float2 inputs:translation = (0.25, 0.25)
                float2 inputs:in.connect = </Surface/Uv.outputs:result>
                float2 outputs:result
            }}
        }}
        def Mesh "Panel" {{
            uniform token subdivisionScheme = "none"
            point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
            int[] faceVertexCounts = [3]
            int[] faceVertexIndices = [0, 1, 2]
            texCoord2f[] primvars:st = [(1, 1), (1, 0), (0, 1)] (interpolation = "vertex")
            texCoord2f[] primvars:st1 = [(0, 0), (1, 0), (0, 1)] (interpolation = "vertex")
            rel material:binding = </Surface>
        }}"##
    );
    let path = AssetPath::new("stage.usda").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), layer.into_bytes());
    io.insert(AssetPath::new("paint.png").unwrap(), PNG);
    io.insert(AssetPath::new("other.png").unwrap(), PNG);
    let mut report = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &path)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    report.scene.validate().unwrap();
    report.scene.materials.pop().unwrap()
}
