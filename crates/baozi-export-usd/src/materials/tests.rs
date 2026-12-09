use baozi_core::SharedBytes;
use baozi_core::{
    AlphaMode, AttributeDomain, BlendMode, ClearcoatFactors, ColorInterpretation, Image, ImageData,
    LogicalMesh, Material, MeshId, Node, PbrMetallicRoughness, PbrSpecularGlossiness, Primitive,
    Sampler, Scene, SceneSpace, ShadingModel, TexcoordChannel, TexcoordValues, TexelFilter,
    Texture, TextureAddressMode, TextureBinding, TextureChannel, TextureChannelSwizzle,
    TextureRole, TopologyKind, Vec2,
};
use baozi_export::{
    ExportContext, ExportError, ExportErrorKind, ExportMode, ExportOptions, ExportSink,
};
use baozi_format_usd::UsdImporter;
use baozi_import::{AssetPath, ImportMode, Importer, MemoryAssetIo};

use super::{Materials, write};
use crate::{
    layer::{Field, Layer, Value},
    tests::{exporter, probe, with_context},
    usda,
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0dIDAT\x78\x9c\x63\x50\x75\x68\x38\0\0\x03\x19\x01\xa6\xbe\xad\x8e\xd3\0\0\0\0IEND\xae\x42\x60\x82";
const GRAY_JPEG: &[u8] = b"\
    \xff\xd8\xff\xe0\x00\x10\x4a\x46\x49\x46\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00\xff\xdb\x00\x43\
    \x00\x08\x06\x06\x07\x06\x05\x08\x07\x07\x07\x09\x09\x08\x0a\x0c\x14\x0d\x0c\x0b\x0b\x0c\x19\x12\
    \x13\x0f\x14\x1d\x1a\x1f\x1e\x1d\x1a\x1c\x1c\x20\x24\x2e\x27\x20\x22\x2c\x23\x1c\x1c\x28\x37\x29\
    \x2c\x30\x31\x34\x34\x34\x1f\x27\x39\x3d\x38\x32\x3c\x2e\x33\x34\x32\xff\xc0\x00\x0b\x08\x00\x01\
    \x00\x01\x01\x01\x11\x00\xff\xc4\x00\x14\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\xff\xc4\x00\x14\x10\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\xff\xda\x00\x08\x01\x01\x00\x00\x3f\x00\x3f\xff\xd9";

fn fixture(data: ImageData) -> Scene {
    let mut scene = Scene::new();
    let image = scene.add_image(Image::new(data));
    let mut sampler = Sampler::default();
    sampler.address_u = TextureAddressMode::MirroredRepeat;
    sampler.address_v = TextureAddressMode::ClampToEdge;
    let sampler = scene.add_sampler(sampler);
    let mut texture = Texture::new(image);
    texture.sampler = Some(sampler);
    let texture = scene.add_texture(texture);
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.25, 0.5, 0.75, 0.6],
        metallic: 0.75,
        roughness: 0.25,
    });
    material.name = Some("Coated paint".into());
    material.alpha_mode = AlphaMode::Mask { cutoff: 0.3 };
    material.emissive = [0.25, 0.5, 1.0];
    material.emissive_strength = 2.0;
    material.ior = Some(1.4);
    material.clearcoat = Some(ClearcoatFactors {
        factor: 0.5,
        roughness: 0.25,
    });
    let mut base = TextureBinding::new(TextureRole::BaseColor, texture);
    base.uv_set = 1;
    base.transform.pivot = Vec2::new(0.25, 0.75);
    base.transform.rotation = std::f32::consts::FRAC_PI_2;
    base.transform.scale = Vec2::new(2.0, 0.75);
    let mut occlusion = TextureBinding::new(TextureRole::Occlusion, texture);
    occlusion.strength = 0.25;
    occlusion.swizzle = TextureChannelSwizzle::ALPHA;
    material.bindings = vec![
        base,
        TextureBinding::new(TextureRole::MetallicRoughness, texture),
        occlusion,
    ];
    let material = scene.add_material(material);
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    primitive.material = Some(material);
    for _ in 0..2 {
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        ));
    }
    scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene
}

fn encoded(bytes: SharedBytes) -> ImageData {
    ImageData::Encoded {
        bytes,
        media_type: None,
        uri: None,
    }
}

fn unlit_scene() -> Scene {
    let mut scene = fixture(encoded(PNG.into()));
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, MeshId(0)).unwrap();
    let material = &mut scene.materials[0];
    material.shading_model = ShadingModel::Unlit;
    material.emissive = [0.0; 3];
    material.clearcoat = None;
    material.bindings.truncate(2);
    scene
}

#[test]
fn unlit_preview_uses_base_color_and_scaled_emission_with_zero_diffuse() {
    let mut scene = unlit_scene();
    scene.materials[0].bindings.clear();
    for (emissive, expected) in [
        ([0.0; 3], "(0.25, 0.5, 0.75)"),
        ([0.125, 0.25, 0.5], "(0.5, 1, 1.75)"),
    ] {
        scene.materials[0].emissive = emissive;
        let (bytes, report) = exporter().export_to_bytes("unlit.usda", &scene).unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "usd.shading_model");
        let text = String::from_utf8(bytes).unwrap();
        for input in [
            "color3f inputs:diffuseColor = (0, 0, 0)",
            "float inputs:metallic = 0",
            "float inputs:roughness = 1",
            &format!("color3f inputs:emissiveColor = {expected}"),
        ] {
            assert!(text.contains(input), "missing {input:?} in {text}");
        }
    }
}

#[test]
fn unlit_preview_uses_the_base_color_texture_when_emission_has_no_texture() {
    let mut scene = unlit_scene();
    let image = scene.add_image(Image::new(encoded(PNG.into())));
    let emissive = scene.add_texture(Texture::new(image));
    for (override_emissive, expected) in [(false, "Texture0"), (true, "Texture1")] {
        if override_emissive {
            scene.materials[0]
                .bindings
                .push(TextureBinding::new(TextureRole::Emissive, emissive));
        }
        let (assets, report) = exporter().export_to_memory("unlit.usda", &scene).unwrap();
        assert_eq!(report.diagnostics.len(), 1, "{:?}", report.diagnostics);
        assert_eq!(report.diagnostics[0].code, "usd.shading_model");
        let text = String::from_utf8(assets.primary).unwrap();
        assert!(
            text.contains("color3f inputs:diffuseColor = (0, 0, 0)"),
            "{text}"
        );
        assert!(text.contains("float inputs:roughness = 1"), "{text}");
        let emission = text
            .lines()
            .find(|line| line.contains("inputs:emissiveColor.connect"))
            .unwrap_or_else(|| panic!("missing emission connection in {text}"));
        assert!(
            emission.ends_with(&format!("/{expected}.outputs:rgb>")),
            "{emission}"
        );
        let opacity = text
            .lines()
            .find(|line| line.contains("inputs:opacity.connect"))
            .unwrap_or_else(|| panic!("missing opacity connection in {text}"));
        assert!(opacity.ends_with("/Texture0.outputs:a>"), "{opacity}");
    }
}

fn project(
    scene: &Scene,
    package: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<(Layer, Materials), ExportError> {
    let mut layer = Layer::default();
    layer
        .metadata
        .push(Field::new("defaultPrim", Value::Token("World".into())));
    let root = layer.add_prim(None, "World", "Xform");
    let meshes = scene.meshes.iter().map(|mesh| (mesh, false));
    let materials = write(&mut layer, root, scene, meshes, package, ctx)?;
    let mesh = layer.add_prim(Some(root), "Triangle", "Mesh");
    let prim = &mut layer.prims[mesh];
    prim.apply_schema("MaterialBindingAPI");
    prim.relationship(
        "material:binding",
        vec![materials.material_paths[0].clone()],
    );
    prim.attribute("subdivisionScheme", "token", Value::Token("none".into()));
    prim.attribute(
        "points",
        "point3f[]",
        Value::Vec3s(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
    );
    prim.attribute("faceVertexCounts", "int[]", Value::Ints(vec![3]));
    prim.attribute("faceVertexIndices", "int[]", Value::Ints(vec![0, 1, 2]));
    for name in ["primvars:st", "primvars:st1"] {
        prim.attribute(
            name,
            "texCoord2f[]",
            Value::Vec2s(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        )
        .metadata
        .push(Field::new("interpolation", Value::Token("vertex".into())));
    }
    Ok((layer, materials))
}

struct LayerSink<'a> {
    io: &'a mut MemoryAssetIo,
    image: &'a SharedBytes,
}

impl ExportSink for LayerSink<'_> {
    fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
        assert_eq!(name, "paint.usda");
        self.io
            .insert(AssetPath::new("models/paint.usda").unwrap(), bytes);
        Ok(())
    }

    fn write_shared_asset(&mut self, name: String, bytes: SharedBytes) -> io::Result<()> {
        assert_eq!(bytes.as_ref(), PNG);
        assert!(bytes.ptr_eq(self.image));
        self.io
            .insert(AssetPath::new(format!("models/{name}")).unwrap(), bytes);
        Ok(())
    }
}

#[test]
fn reads_back_pbr_factors_channels_and_transformed_secondary_uv_from_a_companion() {
    let image = SharedBytes::from(PNG);
    let scene = fixture(encoded(image.clone()));
    let options = ExportOptions::new().with_mode(ExportMode::Strict);
    let primary = AssetPath::new("models/paint.usda").unwrap();
    let mut io = MemoryAssetIo::new();
    let fixture = scene.clone();
    let exported = probe(move |ctx, writer| {
        let (layer, materials) = project(&fixture, false, ctx)?;
        assert!(materials.images.is_empty());
        usda::write(&layer, ctx, writer)
    })
    .export_to_sink_with(
        "paint.usda",
        &Scene::default(),
        LayerSink {
            io: &mut io,
            image: &image,
        },
        &options,
    )
    .unwrap();
    assert_eq!(exported.written_sidecars, ["paint_image_0.png"]);
    let report = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &primary)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.scene.images.len(), 1);
    assert_eq!(report.scene.textures.len(), 1);
    let material = &report.scene.materials[0];
    let original = &scene.materials[0];
    assert_eq!(
        material.pbr_metallic_roughness,
        original.pbr_metallic_roughness
    );
    assert_eq!(material.alpha_mode, original.alpha_mode);
    assert_eq!(material.clearcoat, original.clearcoat);
    assert_eq!(material.ior, original.ior);
    assert_eq!(material.emissive, [0.5, 1.0, 2.0]);
    let base = material.binding(TextureRole::BaseColor).unwrap();
    assert_eq!(base.uv_set, 1);
    assert_eq!(base.color_interpretation, ColorInterpretation::SrgbColor);
    assert_eq!(base.swizzle, TextureChannelSwizzle::RGBA);
    let position = Vec2::new(0.125, 0.5);
    let expected = original.bindings[0].transform.apply(position);
    let actual = base.transform.apply(position);
    assert!((actual - expected).length() < 1e-6);
    assert!(material.binding(TextureRole::Opacity).is_none());
    let packed = material.binding(TextureRole::MetallicRoughness).unwrap();
    assert_eq!(packed.texture, base.texture);
    assert_eq!(packed.uv_set, 0);
    assert_eq!(packed.swizzle, TextureChannelSwizzle::BLUE_GREEN);
    assert_eq!(packed.color_interpretation, ColorInterpretation::Data);
    assert!(material.binding(TextureRole::Metallic).is_none());
    assert!(material.binding(TextureRole::Roughness).is_none());
    let occlusion = material.binding(TextureRole::Occlusion).unwrap();
    assert_eq!(occlusion.swizzle, TextureChannelSwizzle::ALPHA);
    assert_eq!(occlusion.strength, 0.25);
    let sampler = &report.scene.samplers[0];
    assert_eq!(sampler.address_u, TextureAddressMode::MirroredRepeat);
    assert_eq!(sampler.address_v, TextureAddressMode::ClampToEdge);
}

#[test]
fn packages_each_referenced_image_once_without_copying_its_bytes() {
    let bytes: SharedBytes = PNG.into();
    let scene = fixture(encoded(bytes.clone()));
    let options = ExportOptions::new().with_mode(ExportMode::Strict);
    with_context(&options, move |ctx| {
        let (_, materials) = project(&scene, true, ctx)?;
        let [(path, packaged)] = materials.images.as_slice() else {
            panic!("expected one image member");
        };
        assert_eq!(path, "textures/image_0.png");
        assert!(SharedBytes::ptr_eq(&bytes, packaged));
        Ok(())
    })
    .unwrap();
}

#[test]
fn unavailable_images_do_not_leave_dangling_shader_connections() {
    let scene = fixture(ImageData::External {
        uri: "unavailable.png".into(),
        media_type: Some("image/png".into()),
    });
    let options = ExportOptions::new().with_mode(ExportMode::Strict);
    let strict_scene = scene.clone();
    let error = with_context(&options, move |ctx| {
        project(&strict_scene, true, ctx).map(|_| ())
    })
    .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "usd.texture_asset",
            ..
        }
    ));
    let report = with_context(&ExportOptions::new(), move |ctx| {
        let (layer, materials) = project(&scene, true, ctx)?;
        assert!(materials.images.is_empty());
        let mut text = Vec::new();
        usda::write(&layer, ctx, &mut text)?;
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains("color3f inputs:diffuseColor = (0.25, 0.5, 0.75)"));
        assert!(!text.contains("UsdUVTexture"));
        Ok(())
    })
    .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "usd.texture_asset");
}

#[test]
fn specular_preview_with_a_grayscale_jpeg_roundtrips_in_all_encodings() {
    let mut scene = fixture(encoded(GRAY_JPEG.into()));
    scene.space = SceneSpace::GLTF;
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, MeshId(0)).unwrap();
    let material = &mut scene.materials[0];
    let texture = material.bindings[0].texture;
    let factors = PbrSpecularGlossiness {
        diffuse: [0.25, 0.5, 0.75, 0.5],
        specular: [0.5, 0.625, 0.75],
        glossiness: 0.75,
    };
    material.shading_model = ShadingModel::PbrSpecularGlossiness;
    material.pbr_metallic_roughness = None;
    material.pbr_specular_glossiness = Some(factors);
    material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    let diffuse = TextureBinding::new(TextureRole::Diffuse, texture);
    let mut specular = TextureBinding::new(TextureRole::SpecularColor, texture);
    specular.swizzle = TextureChannelSwizzle::Three([TextureChannel::Red; 3]);
    specular.color_interpretation = ColorInterpretation::LinearColor;
    material.bindings = vec![diffuse, specular];
    scene.samplers[0].address_w = TextureAddressMode::Decal;

    let exporter = exporter().with_mode(ExportMode::Strict);
    let importer = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict);
    for extension in ["usda", "usdc", "usdz"] {
        let name = format!("gray.{extension}");
        let (assets, exported) = exporter.export_to_memory(&name, &scene).unwrap();
        assert!(exported.diagnostics.is_empty());
        if extension == "usdz" {
            assert!(assets.sidecars.is_empty());
        } else {
            assert_eq!(
                assets.sidecars,
                [("gray_image_0.jpg".into(), GRAY_JPEG.to_vec())]
            );
        }
        let primary = AssetPath::new(&name).unwrap();
        let mut io = MemoryAssetIo::new();
        io.insert(primary.clone(), assets.primary);
        for (name, bytes) in assets.sidecars {
            io.insert(AssetPath::new(name).unwrap(), bytes);
        }
        let restored = importer.read_asset(&io, &primary).unwrap();
        assert!(restored.diagnostics.is_empty());
        let material = &restored.scene.materials[0];
        assert_eq!(material.pbr_specular_glossiness, Some(factors));
        assert_eq!(material.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
        assert!(material.binding(TextureRole::Opacity).is_none());
        let specular = material.binding(TextureRole::SpecularColor).unwrap();
        assert_eq!(
            specular.swizzle,
            TextureChannelSwizzle::Three([TextureChannel::Red; 3])
        );
        assert_eq!(
            specular.color_interpretation,
            ColorInterpretation::LinearColor
        );
        let ImageData::Encoded { bytes, .. } = &restored.scene.images[0].data else {
            panic!("expected the original JPEG");
        };
        assert_eq!(bytes.as_ref(), GRAY_JPEG);
    }
}

#[test]
fn standalone_outputs_require_companions_and_authored_nondefault_filters_warn() {
    let mut scene = fixture(encoded(PNG.into()));
    let strict = ExportOptions::new().with_mode(ExportMode::Strict);
    let strict_scene = scene.clone();
    let error = with_context(&strict, move |ctx| {
        project(&strict_scene, false, ctx).map(|_| ())
    })
    .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "usd.texture_sidecar",
            ..
        }
    ));

    scene.samplers[0].minification = TexelFilter::Nearest;
    let report = with_context(&ExportOptions::new(), move |ctx| {
        let (_, materials) = project(&scene, true, ctx)?;
        assert_eq!(materials.images.len(), 1);
        Ok(())
    })
    .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "usd.texture_filter");
}
use std::io;
