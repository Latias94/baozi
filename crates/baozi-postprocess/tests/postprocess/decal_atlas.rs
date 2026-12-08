use baozi_core::*;
use baozi_postprocess::{
    BatchMaterials, CancellationToken, OptimizeOverdraw, OptimizeVertexCache, PackDecalAtlas,
    PassContext, Pipeline, PostProcessErrorKind, PostProcessFlags as Flags, PostProcessPass,
    PostProcessProgress,
};

const MASK: AlphaMode = AlphaMode::Mask { cutoff: 0.5 };
const BLEND: AlphaMode = AlphaMode::Blend(BlendMode::Alpha);
const UVS: [[f32; 2]; 6] = [[0., 0.], [1., 0.], [0., 1.], [1., 0.], [1., 1.], [0., 1.]];

fn attach(scene: &mut Scene, node: NodeId, draw: Primitive) -> MeshInstanceId {
    let mesh = scene.add_mesh(LogicalMesh::new(vec![draw]));
    scene.add_mesh_instance(node, mesh).unwrap()
}

fn card(material: MaterialId, x: f32, bottom_left: bool) -> Primitive {
    let mut draw = Primitive::new(
        TopologyKind::Triangles,
        UVS.map(|[u, v]| [x + u, v, 0.0]).to_vec().into(),
    );
    draw.material = Some(material);
    let uv = UVS.map(|[u, v]| [u, if bottom_left { 1.0 - v } else { v }]);
    draw.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Corner,
        TexcoordValues::Vec2(uv.into()),
    ));
    draw
}

fn decal(
    scene: &mut Scene,
    node: NodeId,
    x: f32,
    alpha_mode: AlphaMode,
    data: ImageData,
) -> MeshInstanceId {
    let image = scene.add_image(Image::new(data));
    let mut sampler = Sampler::default();
    sampler.address_u = TextureAddressMode::ClampToEdge;
    sampler.address_v = TextureAddressMode::ClampToEdge;
    let mut texture = Texture::new(image);
    texture.sampler = Some(scene.add_sampler(sampler));
    let texture = scene.add_texture(texture);
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        metallic: 0.0,
        roughness: 0.65,
        ..Default::default()
    });
    material.name = Some(format!("ink {x}"));
    material.alpha_mode = alpha_mode;
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let material = scene.add_material(material);
    let bottom_left = scene.space.uv_origin == Some(UvOrigin::BottomLeft);
    let instance = attach(scene, node, card(material, x, bottom_left));
    scene[instance].collision_role = GeometryRoleFlags::DECAL_OVERLAY;
    instance
}

fn rgba(width: u32, height: u32, bytes: Vec<u8>) -> ImageData {
    ImageData::Pixels {
        width,
        height,
        format: PixelFormat::Rgba8,
        bytes: bytes.into(),
    }
}

fn swatch(shade: u8) -> Vec<u8> {
    vec![
        shade, 0, 0, 255, 0, shade, 0, 51, 0, 0, shade, 153, shade, shade, 0, 0,
    ]
}

fn draw(scene: &Scene, instance: MeshInstanceId) -> &Primitive {
    &scene[scene[instance].mesh].primitives[0]
}

fn uv0(primitive: &Primitive) -> &[[f32; 2]] {
    let TexcoordValues::Vec2(uv) = &primitive.texcoords[0].values else {
        panic!("expected UV0")
    };
    uv
}

fn png_pixels(data: &ImageData) -> ([usize; 2], Vec<u8>) {
    let ImageData::Encoded {
        bytes,
        media_type,
        uri,
    } = data
    else {
        panic!("atlas must be deliverable as a PNG")
    };
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert!(uri.is_none());
    let size = baozi_postprocess::png::dimensions(bytes)
        .unwrap()
        .map(|side| side as usize);
    let pixels = baozi_postprocess::png::decode_rgba8(bytes, 10 * 1024 * 1024, || Ok(())).unwrap();
    (size, pixels)
}

fn texel(bytes: &[u8], width: usize, x: usize, y: usize) -> &[u8] {
    let at = (y * width + x) * 4;
    &bytes[at..at + 4]
}

fn bilinear(size: [usize; 2], pixels: &[u8], uv: [f64; 2]) -> [f64; 4] {
    let [x, y] = std::array::from_fn(|axis| uv[axis] * size[axis] as f64 - 0.5);
    let ix = x.floor();
    let iy = y.floor();
    let mut sample = [0.0; 4];
    for (x, wx) in [(ix, 1.0 - (x - ix)), (ix + 1.0, x - ix)] {
        for (y, wy) in [(iy, 1.0 - (y - iy)), (iy + 1.0, y - iy)] {
            // Clamping both taps to the edge also covers the entire half-texel outside it.
            let x = x.clamp(0.0, (size[0] - 1) as f64) as usize;
            let y = y.clamp(0.0, (size[1] - 1) as f64) as usize;
            for (sum, byte) in sample.iter_mut().zip(texel(pixels, size[0], x, y)) {
                *sum += f64::from(*byte) * wx * wy;
            }
        }
    }
    sample
}

#[test]
fn explicit_gltf_optimization_packs_and_batches_four_cards() {
    let mut original = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let owner = original.add_root_node(Node::new());
    let shades = [31, 87, 141, 255];
    for (i, shade) in shades.into_iter().enumerate() {
        decal(
            &mut original,
            owner,
            2.0 * i as f32,
            MASK,
            rgba(2, 2, swatch(shade)),
        );
    }
    let pipeline = Pipeline::from_flags(Flags::OPTIMIZE_MESHES | Flags::OPTIMIZE_GRAPH)
        .with_target_space(SceneSpace::GLTF);
    let mut scene = original.clone();
    let passes = std::sync::Mutex::new(Vec::new());
    let progress =
        |event: PostProcessProgress<'_>| passes.lock().unwrap().push(event.pass.to_owned());
    pipeline
        .run_with(&mut scene, &mut PassContext::new().with_progress(&progress))
        .unwrap();
    let passes = passes.into_inner().unwrap();
    assert!(passes.windows(4).any(|passes| passes
        == [
            "pack_decal_atlas",
            "batch_materials",
            "optimize_graph",
            "optimize_meshes",
        ]));
    let mut repeat = original.clone();
    pipeline.run(&mut repeat).unwrap();
    assert_eq!(repeat, scene);
    assert_eq!(scene.compute_bounds_f64(), original.compute_bounds_f64());
    assert_eq!(scene[owner].mesh_instances.len(), 1);
    assert_eq!(scene.materials.len(), 1);
    assert_eq!(scene.textures.len(), 1);
    assert_eq!(scene.images.len(), 1);
    let draw = draw(&scene, scene[owner].mesh_instances[0]);
    assert_eq!(draw.face_count(), 8);
    assert_eq!(scene[draw.material.unwrap()].alpha_mode, MASK);
    let sampler = scene.textures[0].sampler.unwrap();
    assert_eq!(scene[sampler].mipmap, MipmapFilter::None);
    let ImageData::Pixels {
        width,
        height,
        format: PixelFormat::Rgba8,
        bytes: pixels,
    } = &scene.images[0].data
    else {
        panic!("a raw RGBA8 atlas was expected");
    };
    let size = [*width as usize, *height as usize];
    assert!(
        size.into_iter()
            .all(|axis| axis.is_power_of_two() && axis <= 2048)
    );
    for (&shade, uv) in shades.iter().zip(uv0(draw).as_chunks::<6>().0) {
        let [lo, hi] = [uv[0].map(f64::from), uv[4].map(f64::from)];
        let source = swatch(shade);
        for uv in [
            [0.0, 0.0],
            [1.0, 1.0],
            [0.0, 0.375],
            [0.375, 0.0],
            [1.0, 0.375],
            [0.5, 0.5],
        ] {
            let remapped = std::array::from_fn(|axis| lo[axis] + uv[axis] * (hi[axis] - lo[axis]));
            assert_eq!(
                bilinear(size, pixels, remapped),
                bilinear([2, 2], &source, uv)
            );
        }
        let [x, y] = std::array::from_fn(|i| (lo[i] * size[i] as f64) as usize);
        let width = size[0];
        assert_eq!(texel(pixels, width, x - 2, y - 2), &source[..4]);
        assert_eq!(texel(pixels, width, x - 3, y - 2), &[0; 4]);
        assert_eq!(texel(pixels, width, x - 4, y - 2), &[0; 4]);
    }
}

// Generated with zlib level 0 and Z_FIXED respectively. The rows use filters 0, 1, and 2.
const STORED_PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x03\x08\x06\0\0\0\xb9\xea\xde\x81\
    \0\0\0\x26IDAT\x78\x01\x01\x1b\0\xe4\xff\0\x11\0\0\xff\x11\0\0\xff\x01\0\x20\0\x80\0\0\0\0\
    \x02\0\0\0\0\0\0\0\0\x36\x45\x02\xc4\xe1\x3f\x37\x19\0\0\0\0IEND\xae\x42\x60\x82";
const FIXED_PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x03\x08\x06\0\0\0\xb9\xea\xde\x81\
    \0\0\0\x19IDAT\x78\x01\x63\x10\x64\x60\xf8\x0f\xc2\x8c\x0c\x0a\x0c\x0d\x0c\x40\xc0\xc4\0\x05\0\
    \x36\x45\x02\xc4\xe2\xe1\x79\x38\0\0\0\0IEND\xae\x42\x60\x82";

fn png(bytes: &[u8]) -> ImageData {
    ImageData::Encoded {
        bytes: bytes.into(),
        media_type: Some("image/png".into()),
        uri: None,
    }
}

// A transparent 256x256 tile with a small diamond at its center, encoded using zlib.
const SPARSE_PNG: &[u8] =
    b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x01\
    \x00\x00\x00\x01\x00\x08\x06\x00\x00\x00\x5c\x72\xa8\x66\x00\x00\x01\xa2\x49\
    \x44\x41\x54\x78\xda\xed\xd8\x41\x0d\xc0\x20\x14\x05\x41\x24\x20\xa1\xfe\x55\
    \xe1\x04\x0e\x0d\x41\xc4\xce\x24\x35\xf0\x9b\xb7\x69\x3a\x06\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\xf0\x5b\xdf\xdc\xae\x00\xd1\xf1\xdf\xc7\
    \x35\x20\x3a\x7e\x11\x80\xf8\xf8\x45\x00\xe2\xe3\x17\x01\x88\x8f\x5f\x04\x20\
    \x3e\x7e\x11\x80\xf8\xf8\x45\x00\xe2\xe3\x17\x01\x88\x8f\x5f\x04\x20\x3e\x7e\
    \x11\x80\xf8\xf8\x45\x00\xe2\xe3\x17\x01\x88\x8f\x5f\x04\x20\x3e\x7e\x11\x80\
    \xf8\xf8\x45\x00\xe2\xe3\x17\x01\x88\x8f\x5f\x04\x20\x3e\x7e\x11\x80\xf8\xf8\
    \x45\x00\x7c\x01\x00\xfe\x01\x00\x99\x08\x78\x0b\x10\x8d\x80\xeb\x43\x34\x02\
    \xae\x0e\xd1\x08\xb8\x36\x44\x23\xe0\xca\x10\x8d\x80\xeb\x42\x34\x02\xae\x0a\
    \xd1\x08\xb8\x26\x44\x23\xe0\x8a\x10\x8d\x80\xeb\x41\x34\x02\xae\x06\xd1\x08\
    \xb8\x16\x44\x23\xe0\x4a\x10\x8d\x80\xeb\x40\x34\x02\xae\x02\xd1\x08\xb8\x06\
    \x44\x23\xe0\x0a\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xf0\x1c\x75\
    \x99\x1e\xf2\xdc\x9f\x9a\x05\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";

fn sparse_atlas(shades: &[u8]) -> (Scene, Vec<MeshInstanceId>) {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let node = scene.add_root_node(Node::new());
    let original =
        baozi_postprocess::png::decode_rgba8(SPARSE_PNG, 1024 * 1024, || Ok(())).unwrap();
    let cards = shades
        .iter()
        .enumerate()
        .map(|(i, &shade)| {
            let data = if i == 0 {
                png(SPARSE_PNG)
            } else {
                let mut pixels = original.clone();
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    if pixel[3] != 0 {
                        pixel[0] = shade;
                    }
                }
                rgba(256, 256, pixels)
            };
            decal(&mut scene, node, i as f32, BLEND, data)
        })
        .collect();
    PackDecalAtlas
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(scene.images.len(), 1);
    (scene, cards)
}

#[test]
fn deduplicates_five_decal_cards_to_three_tiles_in_a_512_atlas() {
    let (scene, cards) = sparse_atlas(&[224, 224, 224, 96, 150]);
    let (size, pixels) = png_pixels(&scene.images[0].data);
    let ImageData::Encoded { bytes, .. } = &scene.images[0].data else {
        unreachable!()
    };
    assert_eq!(size, [512, 512], "atlas has {} bytes", bytes.len());
    assert_eq!(scene.images[0].name.as_deref(), Some("baozi.decal_atlas"));
    let coords: Vec<_> = cards.iter().map(|&id| uv0(draw(&scene, id))).collect();
    assert_eq!(coords[0], coords[1]);
    assert_eq!(coords[0], coords[2]);
    for (uv, shade) in coords.into_iter().zip([224., 224., 224., 96., 150.]) {
        let center =
            std::array::from_fn(|axis| f64::from(uv[0][axis]).midpoint(f64::from(uv[4][axis])));
        assert_eq!(bilinear(size, &pixels, center), [shade, 32., 16., 255.]);
        assert_eq!(bilinear(size, &pixels, uv[4].map(f64::from)), [0.; 4]);
    }
}

#[test]
fn compresses_a_sparse_1024_atlas_below_128_kib() {
    let (scene, _) = sparse_atlas(&[224, 11, 22, 33, 44, 55, 66, 77, 88]);
    let ImageData::Encoded { bytes, .. } = &scene.images[0].data else {
        unreachable!()
    };
    assert_eq!(baozi_postprocess::png::dimensions(bytes), Some([1024; 2]));
    assert!(bytes.len() < 128 * 1024, "atlas has {} bytes", bytes.len());
    let (size, pixels) = png_pixels(&scene.images[0].data);
    assert_eq!(pixels.len(), size[0] * size[1] * 4);
}

#[test]
fn png_cards_preserve_top_left_scanlines_under_bottom_left_uvs() {
    let mut scene = Scene {
        space: SceneSpace::BLENDER,
        ..Scene::new()
    };
    let owner = scene.add_root_node(Node::new());
    let cards =
        [STORED_PNG, FIXED_PNG].map(|bytes| decal(&mut scene, owner, 0., BLEND, png(bytes)));
    PackDecalAtlas
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(scene.images.len(), 1);
    let (size, pixels) = png_pixels(&scene.images[0].data);
    for instance in cards {
        let uv = uv0(draw(&scene, instance));
        let as_top_left = |[u, v]: [f32; 2]| [f64::from(u), 1.0 - f64::from(v)];
        assert_eq!(
            bilinear(size, &pixels, as_top_left(uv[0])),
            [17., 0., 0., 255.]
        );
        assert_eq!(
            bilinear(size, &pixels, as_top_left(uv[4])),
            [0., 32., 0., 128.]
        );
    }
    let packed = scene.clone();
    PackDecalAtlas
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    assert_eq!(scene, packed);
}

#[test]
fn untagged_blend_cards_batch_in_submission_order() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let owner = scene.add_root_node(Node::new());
    let [a, b, c, d] = [1, 2, 3, 4].map(|shade| {
        let x = f32::from(shade) / 8.0;
        let instance = decal(&mut scene, owner, x, BLEND, rgba(2, 2, swatch(shade)));
        scene[instance].collision_role = GeometryRoleFlags::default();
        let texture = scene[draw(&scene, instance).material.unwrap()].bindings[0].texture;
        scene[texture].sampler = None;
        let mesh = scene[instance].mesh;
        let draw = &mut scene[mesh].primitives[0];
        draw.indices = Some(vec![0, 1, 2, 3, 4, 5]);
        draw.texcoords[0].domain = AttributeDomain::Vertex;
        instance
    });
    scene[owner].mesh_instances = vec![d, b, c, a];
    let expected: Vec<_> = scene[owner]
        .mesh_instances
        .iter()
        .flat_map(|&id| {
            let draw = draw(&scene, id);
            (0..draw.corner_count()).map(move |i| draw.positions.get_f64(draw.vertex_index(i)))
        })
        .collect();

    Pipeline::from_flags(
        Flags::OPTIMIZE_MESHES | Flags::OPTIMIZE_VERTEX_CACHE | Flags::OPTIMIZE_OVERDRAW,
    )
    .with_target_space(SceneSpace::GLTF)
    .run(&mut scene)
    .unwrap();

    assert_eq!(scene.images.len(), 1);
    assert_eq!(scene[owner].mesh_instances.len(), 1);
    let draw = draw(&scene, scene[owner].mesh_instances[0]);
    let actual: Vec<_> = (0..draw.corner_count())
        .map(|i| draw.positions.get_f64(draw.vertex_index(i)))
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(scene[draw.material.unwrap()].alpha_mode, BLEND);
    let ImageData::Pixels {
        width,
        height,
        bytes,
        ..
    } = &scene.images[0].data
    else {
        panic!("expected a pixel atlas");
    };
    let size = [*width as usize, *height as usize];
    let uv = uv0(draw)[draw.vertex_index(0)].map(f64::from);
    let pixel = bilinear(size, bytes, uv);
    assert_eq!(pixel[3], (255.0 + 51.0 + 153.0) / 4.0);
}

#[test]
fn explicit_blend_decal_hints_allow_non_rectangular_cards() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let owner = scene.add_root_node(Node::new());
    let cards = [1, 2].map(|shade| {
        let instance = decal(
            &mut scene,
            owner,
            f32::from(shade),
            BLEND,
            rgba(2, 2, swatch(shade)),
        );
        scene[instance].collision_role = GeometryRoleFlags::default();
        let mesh = scene[instance].mesh;
        scene[mesh].primitives[0].indices = Some(vec![0, 1, 2]);
        let TexcoordValues::Vec2(uv) = &mut scene[mesh].primitives[0].texcoords[0].values else {
            unreachable!()
        };
        uv.truncate(3);
        instance
    });
    let named = scene[cards[0]].mesh;
    scene[named].name = Some("label.mesh_card".into());
    scene[cards[1]]
        .metadata
        .insert("baozi:decal".into(), MetadataValue::Bool(true));

    PackDecalAtlas
        .run(&mut scene, &mut PassContext::new())
        .unwrap();

    assert_eq!(scene.images.len(), 1);
    assert_eq!(
        draw(&scene, cards[0]).material,
        draw(&scene, cards[1]).material
    );
    scene.validate().unwrap();
}

#[test]
fn blending_keeps_owner_attachment_order_and_transparent_barriers() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let owner = scene.add_root_node(Node::new());
    let other = scene.add_root_node(Node::new());
    let [a, b, c, d] = [1, 2, 3, 4].map(|x| {
        decal(
            &mut scene,
            owner,
            2.0 * f32::from(x),
            BLEND,
            rgba(2, 2, swatch(x)),
        )
    });
    let barrier = decal(&mut scene, owner, 10., BLEND, rgba(2, 2, swatch(250)));
    let mesh = scene[barrier].mesh;
    // The visual-only role is also used by ordinary transparent meshes.
    let Positions::F32(positions) = &mut scene[mesh].primitives[0].positions else {
        unreachable!()
    };
    positions[4][2] = 1.0;
    let ordinary = scene[ImageId(4)].clone();
    scene[owner].mesh_instances = vec![b, a, barrier, d, c];
    decal(&mut scene, other, 20., BLEND, rgba(2, 2, swatch(5)));

    Pipeline::new()
        .with(PackDecalAtlas)
        .with(BatchMaterials::default())
        .with(OptimizeVertexCache)
        .with(OptimizeOverdraw::default())
        .run(&mut scene)
        .unwrap();

    let owner_draws = &scene[owner].mesh_instances;
    assert_eq!(owner_draws.len(), 3);
    let first = draw(&scene, owner_draws[0]);
    let middle = draw(&scene, owner_draws[1]);
    let last = draw(&scene, owner_draws[2]);
    assert_eq!(
        [first.face_count(), middle.face_count(), last.face_count()],
        [4, 2, 4]
    );
    let x = |draw: &Primitive, corner| draw.positions.get_f64(draw.vertex_index(corner))[0];
    assert_eq!(
        [
            x(first, 0),
            x(first, 6),
            x(middle, 0),
            x(last, 0),
            x(last, 6)
        ],
        [4., 2., 10., 8., 6.]
    );
    assert_eq!(first.material, last.material);
    assert_ne!(middle.material, first.material);
    assert_eq!(middle.positions.get_f64(4)[2], 1.0);
    let texture = scene[middle.material.unwrap()].bindings[0].texture;
    assert_eq!(scene[scene[texture].image], ordinary);
    assert_eq!(scene[other].mesh_instances.len(), 1);
    assert_eq!(draw(&scene, scene[other].mesh_instances[0]).face_count(), 2);
    scene.validate().unwrap();
}

#[test]
fn coincident_alpha_cards_keep_separate_ordered_draws_after_atlasing() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let owner = scene.add_root_node(Node::new());
    let originals = [(0., 1), (0., 2), (2., 3)]
        .map(|(x, shade)| decal(&mut scene, owner, x, BLEND, rgba(2, 2, swatch(shade))));
    Pipeline::new()
        .with(PackDecalAtlas)
        .run(&mut scene)
        .unwrap();
    let uvs = originals.map(|id| uv0(draw(&scene, id)).to_vec());
    let atlas_material = draw(&scene, originals[0]).material;
    assert!(atlas_material.is_some());
    for id in originals {
        assert_eq!(draw(&scene, id).material, atlas_material);
    }

    Pipeline::new()
        .with(BatchMaterials::default())
        .run(&mut scene)
        .unwrap();

    let &[first, second] = scene[owner].mesh_instances.as_slice() else {
        panic!("expected two ordered draws on the original root");
    };
    assert_eq!(uv0(draw(&scene, first)), uvs[0]);
    assert_eq!(
        uv0(draw(&scene, second)),
        [uvs[1].as_slice(), uvs[2].as_slice()].concat()
    );
    scene.validate().unwrap();
}

#[test]
fn failed_tile_decode_keeps_the_entire_group_unchanged() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let owner = scene.add_root_node(Node::new());
    decal(&mut scene, owner, 0., MASK, png(STORED_PNG));
    decal(&mut scene, owner, 1., MASK, png(FIXED_PNG));
    let mut damaged = FIXED_PNG.to_vec();
    // Leave the PNG header and chunk framing intact and invalidate the IDAT checksum.
    damaged[FIXED_PNG.len() - 13] ^= 1;
    decal(&mut scene, owner, 2., MASK, png(&damaged));
    let original = scene.clone();
    let mut context = PassContext::new().with_arena_remap(&scene);

    PackDecalAtlas.run(&mut scene, &mut context).unwrap();

    assert_eq!(scene, original);
    assert_eq!(context.arena_remap().unwrap().image(ImageId(0)), None);
}

#[test]
fn no_fit_ineligibility_and_cancellation_leave_the_scene_untouched() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let owner = scene.add_root_node(Node::new());
    let a = decal(&mut scene, owner, 0., MASK, rgba(2, 2, swatch(128)));
    let b = decal(&mut scene, owner, 1., MASK, rgba(2, 2, swatch(255)));
    let material = draw(&scene, b).material.unwrap();
    let texture = scene[material].bindings[0].texture;
    let image = scene[texture].image;
    let sampler = scene[texture].sampler.unwrap();
    let mesh = scene[b].mesh;
    let scenarios: [fn(&mut Scene); 5] = [
        |scene| scene[ImageId(1)].data = rgba(2048, 1, vec![255; 2048 * 4]),
        |scene| scene[MeshInstanceId(1)].collision_role = GeometryRoleFlags::STRUCTURAL_VISUAL,
        |scene| scene[SamplerId(1)].address_v = TextureAddressMode::ClampToBorder,
        |scene| scene[MaterialId(1)].alpha_mode = BLEND,
        |scene| scene[ImageId(1)].data = png(&FIXED_PNG[..FIXED_PNG.len() - 1]),
    ];
    assert_eq!(
        (a, b, material, image, sampler),
        (
            MeshInstanceId(0),
            MeshInstanceId(1),
            MaterialId(1),
            ImageId(1),
            SamplerId(1)
        )
    );
    for modify in scenarios {
        let mut attempt = scene.clone();
        modify(&mut attempt);
        let original = attempt.clone();
        PackDecalAtlas
            .run(&mut attempt, &mut PassContext::new())
            .unwrap();
        assert_eq!(attempt, original);
    }
    let mut outside = scene.clone();
    let TexcoordValues::Vec2(uv) = &mut outside[mesh].primitives[0].texcoords[0].values else {
        unreachable!()
    };
    uv[0][0] = -0.125;
    let original = outside.clone();
    PackDecalAtlas
        .run(&mut outside, &mut PassContext::new())
        .unwrap();
    assert_eq!(outside, original);

    let mut no_fit = scene.clone();
    for (image, shade) in no_fit.images.iter_mut().zip([255, 200]) {
        image.data = rgba(1024, 1024, vec![shade; 1024 * 1024 * 4]);
    }
    let original = no_fit.clone();
    PackDecalAtlas
        .run(&mut no_fit, &mut PassContext::new())
        .unwrap();
    assert_eq!(no_fit, original);

    let mut oversized = scene.clone();
    decal(
        &mut oversized,
        owner,
        2.,
        MASK,
        rgba(2049, 1, vec![255; 2049 * 4]),
    );
    let original = oversized.clone();
    PackDecalAtlas
        .run(&mut oversized, &mut PassContext::new())
        .unwrap();
    assert_eq!(oversized, original);

    let original = scene.clone();
    let token = CancellationToken::new();
    token.cancel();
    let error = PackDecalAtlas
        .run(&mut scene, &mut PassContext::new().with_cancellation(token))
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene, original);
}

#[test]
fn compaction_keeps_shared_texture_uses_and_remaps_appearance_references() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::new()
    };
    let owner = scene.add_root_node(Node::new());
    decal(&mut scene, owner, 0., MASK, rgba(2, 2, swatch(83)));
    let shared = decal(&mut scene, owner, 1., MASK, rgba(2, 2, swatch(211)));
    let source_material = draw(&scene, shared).material.unwrap();
    let source_texture = scene[source_material].bindings[0].texture;
    let source_image = scene[source_texture].image;
    let original = scene[source_image].clone();
    let mut regular = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
    regular
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, source_texture));
    let regular = scene.add_material(regular);
    let ordinary = attach(&mut scene, owner, card(regular, 9., false));
    let path = format!(
        "/materials/{}/pbrMetallicRoughness/metallicFactor",
        regular.0
    );
    scene.add_animation(AnimationClip::new(
        1.,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer(path),
            AnimationInterpolation::Linear,
            vec![0., 1.],
            AnimationValues::Scalar(vec![0., 1.]),
        )],
    ));
    let mut context = PassContext::new().with_arena_remap(&scene);

    PackDecalAtlas.run(&mut scene, &mut context).unwrap();

    let maps = context.arena_remap().unwrap();
    let material = maps.material(regular).unwrap().unwrap();
    let image = maps.image(source_image).unwrap().unwrap();
    assert_eq!(draw(&scene, ordinary).material, Some(material));
    assert_eq!(scene[scene[material].bindings[0].texture].image, image);
    assert_eq!(scene[image], original);
    assert_eq!(scene.images.len(), 2);
    assert_eq!(
        scene.animations[0].channels[0].target,
        AnimationTarget::Pointer(format!(
            "/materials/{}/pbrMetallicRoughness/metallicFactor",
            material.0
        ))
    );
    scene.validate().unwrap();
}
