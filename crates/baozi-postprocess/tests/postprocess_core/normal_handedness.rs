use baozi_core::{
    Image, ImageData, Material, NormalMapHandedness, PixelFormat, Scene, Texture, TextureBinding,
    TextureRole,
};
use baozi_postprocess::{FlipNormalGreen, PassContext, PostProcessPass, png};

// One RGB pixel [6, 12, 24], encoded as PNG by an external source.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0xe3, 0x91, 0x00,
    0x00, 0x00, 0x46, 0x00, 0x2b, 0x41, 0x0f, 0x1b, 0x79, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

fn add_normal(scene: &mut Scene, data: ImageData, handedness: NormalMapHandedness) {
    let mut image = Image::new(data);
    image.normal_handedness = handedness;
    let image = scene.add_image(image);
    let texture = scene.add_texture(Texture::new(image));
    let mut material = Material::default();
    material
        .bindings
        .push(TextureBinding::new(TextureRole::Normal, texture));
    scene.add_material(material);
}

fn png_normal(uri: Option<&str>) -> ImageData {
    ImageData::Encoded {
        bytes: PNG.into(),
        media_type: Some("image/png".into()),
        uri: uri.map(str::to_owned),
    }
}

#[test]
fn mixed_source_normal_maps_only_flip_the_baked_opengl_image() {
    use NormalMapHandedness::{DirectX, OpenGl};
    let mut external_part = Scene::new();
    add_normal(
        &mut external_part,
        png_normal(Some("part-normal.png")),
        DirectX,
    );
    let mut scene = Scene::new();
    scene.append_cloned(&external_part).unwrap();
    add_normal(&mut scene, png_normal(None), OpenGl);

    let pass = FlipNormalGreen::to_handedness(DirectX);
    let mut context = PassContext::new();
    pass.run(&mut scene, &mut context).unwrap();
    assert_eq!(scene.images[0], external_part.images[0]);
    assert_eq!(scene.images[1].normal_handedness, DirectX);
    let ImageData::Encoded { bytes, .. } = &scene.images[1].data else {
        panic!("expected an encoded normal map");
    };
    assert_eq!(
        png::decode_rgba8(bytes, 1024, || Ok(())).unwrap(),
        [6, 243, 24, 255]
    );
    assert!(context.diagnostics().is_empty());

    let converted = scene.clone();
    pass.run(&mut scene, &mut context).unwrap();
    assert_eq!(scene, converted);
    assert!(context.diagnostics().is_empty());
}

#[test]
fn unknown_pixels_follow_the_opengl_convention_and_round_trip() {
    use NormalMapHandedness::{DirectX, OpenGl, Unknown};
    let mut scene = Scene::new();
    let data = ImageData::Pixels {
        width: 1,
        height: 1,
        format: PixelFormat::Bgra8,
        bytes: [24, 12, 6, 200].into(),
    };
    add_normal(&mut scene, data.clone(), Unknown);
    let mut context = PassContext::new();
    FlipNormalGreen::to_handedness(OpenGl)
        .run(&mut scene, &mut context)
        .unwrap();
    assert_eq!(scene.images[0].normal_handedness, OpenGl);
    assert_eq!(scene.images[0].data, data);

    scene.images[0].normal_handedness = Unknown;
    FlipNormalGreen::to_handedness(DirectX)
        .run(&mut scene, &mut context)
        .unwrap();
    assert_eq!(scene.images[0].normal_handedness, DirectX);
    let ImageData::Pixels { bytes, .. } = &scene.images[0].data else {
        panic!("expected decoded pixels");
    };
    assert_eq!(bytes.as_ref(), [24, 243, 6, 200]);
    FlipNormalGreen::to_handedness(OpenGl)
        .run(&mut scene, &mut context)
        .unwrap();
    assert_eq!(scene.images[0].normal_handedness, OpenGl);
    assert_eq!(scene.images[0].data, data);

    FlipNormalGreen::default()
        .run(&mut scene, &mut context)
        .unwrap();
    assert_eq!(scene.images[0].normal_handedness, DirectX);
    FlipNormalGreen::default()
        .run(&mut scene, &mut context)
        .unwrap();
    assert_eq!(scene.images[0].data, data);
    assert_eq!(scene.images[0].normal_handedness, OpenGl);
}
