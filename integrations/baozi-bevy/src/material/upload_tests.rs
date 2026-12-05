use std::{
    path::Path,
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use baozi::{
    ImportLimits, Scene, SharedBytes,
    scene::{
        Image as BaoziImage, ImageData, ImageId, LogicalMesh, Material, MaterialId, Node,
        PixelFormat, Primitive, Sampler, SamplerId, Texture, TextureAddressMode, TextureBinding,
        TextureChannelSwizzle, TextureId, TextureRole, TopologyKind,
    },
};
use bevy::{
    asset::{
        AssetApp, AssetLoader, AssetPlugin, LoadContext, LoadState,
        io::{AssetSourceBuilder, AssetSourceId, Reader, memory::Dir, memory::MemoryAssetReader},
    },
    image::{ImageAddressMode, ImageSampler},
    prelude::*,
    reflect::TypePath,
    render::render_resource::TextureFormat,
};

use crate::BaoziLoadError;

const TEXEL: [u8; 4] = [64, 128, 192, 224];

#[test]
fn last_distinct_direct_upload_moves_the_original_rgba_vector() {
    check_uploads(false, PixelFormat::Rgba8);
}

#[test]
fn direct_upload_copies_rgba_when_another_owner_keeps_the_original() {
    check_uploads(true, PixelFormat::Rgba8);
}

#[test]
fn deferred_rgb_upload_expands_to_opaque_rgba() {
    check_uploads(false, PixelFormat::Rgb8);
}

fn check_uploads(shared: bool, format: PixelFormat) {
    let direct_rgba = format == PixelFormat::Rgba8;
    let input = if direct_rgba { &TEXEL[..] } else { &TEXEL[..3] };
    let expected = if direct_rgba {
        TEXEL
    } else {
        [64, 128, 192, 255]
    };
    let mut pixels = Vec::with_capacity(4096);
    pixels.extend_from_slice(input);
    let original = pixels.as_ptr().addr();
    let capacity = pixels.capacity();
    let pixels = SharedBytes::from(pixels);
    let other_owner = shared.then(|| pixels.clone());
    let source = texture_scene(pixels, format);

    let dir = Dir::default();
    dir.insert_asset(Path::new("reuse.baozi-test"), Vec::new());
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .register_asset_source(
            AssetSourceId::Name("test".into()),
            AssetSourceBuilder::new(move || Box::new(MemoryAssetReader { root: dir.clone() })),
        )
        .add_plugins((
            AssetPlugin::default(),
            TransformPlugin,
            crate::BaoziPlugin::default(),
        ))
        .register_asset_loader(SceneLoader(Mutex::new(Some(source))));
    app.finish();
    app.cleanup();

    let path = "test://reuse.baozi-test";
    let server = app.world().resource::<AssetServer>().clone();
    let scene = server.load::<WorldAsset>(path);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !server.is_loaded_with_dependencies(scene.id()) {
        app.update();
        if let LoadState::Failed(error) = server.load_state(scene.id()) {
            panic!("{error}");
        }
        assert!(Instant::now() < deadline, "Bevy app did not settle");
        thread::sleep(Duration::from_millis(1));
    }

    let materials = app.world().resource::<Assets<StandardMaterial>>();
    let material = |index| {
        let handle = server
            .get_handle::<StandardMaterial>(format!("{path}#Material{index}"))
            .unwrap();
        materials.get(&handle).unwrap()
    };
    let [first, last_direct, later] = [material(0), material(1), material(2)];
    assert_eq!(first.base_color_texture, first.emissive_texture);
    assert_eq!(first.base_color_texture, later.base_color_texture);
    assert_ne!(first.base_color_texture, last_direct.base_color_texture);
    assert!(later.normal_map_texture.is_none());

    let images = app.world().resource::<Assets<Image>>();
    let image = |handle: &Option<Handle<Image>>| images.get(handle.as_ref().unwrap()).unwrap();
    let early_color = image(&first.base_color_texture);
    let early_data = image(&first.normal_map_texture);
    let final_color = image(&last_direct.base_color_texture);
    assert_eq!(
        early_color.texture_descriptor.format,
        TextureFormat::Rgba8UnormSrgb
    );
    assert_eq!(
        early_data.texture_descriptor.format,
        TextureFormat::Rgba8Unorm
    );
    for upload in [early_color, early_data] {
        let pixels = upload.data.as_ref().unwrap();
        assert_eq!(pixels.as_slice(), expected);
        assert_ne!(pixels.as_ptr().addr(), original);
    }
    let ImageSampler::Descriptor(sampling) = &final_color.sampler else {
        panic!("expected the authored sampler");
    };
    assert_eq!(sampling.address_mode_u, ImageAddressMode::ClampToEdge);
    let uploaded = final_color.data.as_ref().unwrap();
    assert_eq!(uploaded.as_slice(), expected);
    if let Some(other_owner) = other_owner {
        assert_ne!(uploaded.as_ptr().addr(), original);
        assert_eq!(other_owner.as_ptr().addr(), original);
        assert_eq!(other_owner.as_ref(), input);
    } else if direct_rgba {
        assert_eq!(uploaded.as_ptr().addr(), original);
        assert_eq!(uploaded.capacity(), capacity);
    }

    let packed = image(&later.metallic_roughness_texture);
    let swizzled = image(&later.occlusion_texture);
    assert_eq!(
        packed.data.as_deref(),
        Some([255, 128, 192, 255].as_slice())
    );
    assert_eq!(
        swizzled.data.as_deref(),
        Some([192, 255, 255, 255].as_slice())
    );
}

fn texture_scene(bytes: SharedBytes, format: PixelFormat) -> Scene {
    let mut scene = Scene::default();
    scene.images.push(BaoziImage::new(ImageData::Pixels {
        width: 1,
        height: 1,
        format,
        bytes,
    }));
    let mut sampling = Sampler::default();
    sampling.address_u = TextureAddressMode::ClampToEdge;
    scene.samplers.push(sampling);
    let mut sampled = Texture::new(ImageId(0));
    sampled.sampler = Some(SamplerId(0));
    scene.textures = vec![Texture::new(ImageId(0)), sampled];

    let binding = |role| TextureBinding::new(role, TextureId(0));
    let mut first = Material::default();
    first.bindings = vec![
        binding(TextureRole::BaseColor),
        binding(TextureRole::Emissive),
        binding(TextureRole::Normal),
    ];
    let mut last_direct = Material::default();
    last_direct
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, TextureId(1)));

    let mut metallic = binding(TextureRole::Metallic);
    metallic.swizzle = TextureChannelSwizzle::BLUE;
    let mut roughness = binding(TextureRole::Roughness);
    roughness.swizzle = TextureChannelSwizzle::GREEN;
    let mut occlusion = binding(TextureRole::Occlusion);
    occlusion.swizzle = TextureChannelSwizzle::BLUE;
    let mut unsupported = binding(TextureRole::Normal);
    unsupported.uv_set = 2;
    let mut later = Material::default();
    later.bindings = vec![
        binding(TextureRole::BaseColor),
        metallic,
        roughness,
        occlusion,
        unsupported,
    ];
    scene.materials = vec![first, last_direct, later];

    let primitives = (0..3)
        .map(|material| {
            let mut part = Primitive::new(
                TopologyKind::Triangles,
                vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
            );
            part.material = Some(MaterialId(material));
            part
        })
        .collect();
    let mesh = scene.add_mesh(LogicalMesh::new(primitives));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    scene
}

#[derive(TypePath)]
struct SceneLoader(Mutex<Option<Scene>>);

impl AssetLoader for SceneLoader {
    type Asset = WorldAsset;
    type Settings = ();
    type Error = BaoziLoadError;

    async fn load(
        &self,
        _reader: &mut dyn Reader,
        _settings: &(),
        context: &mut LoadContext<'_>,
    ) -> Result<WorldAsset, BaoziLoadError> {
        let source = self.0.lock().unwrap().take().unwrap();
        let limits = ImportLimits::default().with_max_image_bytes(20);
        limits.validate_scene(&source)?;
        let path = crate::source::primary_path(context)?;
        crate::projection::scene(source, None, path, context, &limits)
    }

    fn extensions(&self) -> &[&str] {
        &["baozi-test"]
    }
}
