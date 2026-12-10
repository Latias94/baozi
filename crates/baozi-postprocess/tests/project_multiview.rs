//! Regressions for static placement, coverage, and transactional texture baking.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use baozi_core::{
    AlphaMode, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, ColorChannel, ColorInterpretation,
    GeometryRoleFlags, Image, ImageData, LogicalMesh, Mat4, Material, MetadataValue, Node,
    PbrMetallicRoughness, PixelFormat, Primitive, Quat, Scene, SceneSpace, Skin, SkinId,
    TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind, Vec3,
};
use baozi_postprocess::passes::project_multiview::{
    MultiviewViewInput, ProjectMultiviewConfig, ProjectMultiviewPass, ProjectedViewImage,
    ProjectionView,
};
use baozi_postprocess::{
    CancellationToken, PassContext, PostProcessBudget, PostProcessErrorKind, PostProcessPass,
    PostProcessProgress, png,
};

const RESOLUTION: u32 = 128;
const RED: [u8; 4] = [227, 53, 31, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

fn image(color: [u8; 4]) -> ProjectedViewImage {
    ProjectedViewImage::from_rgba8(31, 35, color.repeat(31 * 35).into()).unwrap()
}

fn config() -> ProjectMultiviewConfig {
    ProjectMultiviewConfig::new().with_resolution(RESOLUTION)
}

fn run(scene: &mut Scene, config: ProjectMultiviewConfig) {
    ProjectMultiviewPass::new(config)
        .run(scene, &mut PassContext::new())
        .unwrap();
    scene.validate().unwrap();
}

fn front() -> MultiviewViewInput {
    MultiviewViewInput::new(ProjectionView::Front, image(RED))
}

fn triangle(z: f32) -> Primitive {
    Primitive::new(
        TopologyKind::Triangles,
        vec![[-0.5, -0.5, z], [0.5, -0.5, z], [0.0, 0.5, z]].into(),
    )
}

fn scene_with(primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.add_mesh(LogicalMesh::new(primitives));
    scene
}

fn add_uv0(primitive: &mut Primitive) {
    let values = TexcoordValues::Vec2(vec![[-0.0, 1.0], [1.0, 1.0], [0.5, 0.0]]);
    primitive
        .texcoords
        .push(TexcoordChannel::new(AttributeDomain::Vertex, values));
    primitive.texcoords[0].name = Some("original".into());
}

fn material(color: [f32; 4]) -> Material {
    Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: color,
        ..Default::default()
    })
}

fn atlas(scene: &Scene, primitive: &Primitive) -> (u32, Vec<u8>) {
    let binding = scene[primitive.material.unwrap()]
        .binding(TextureRole::BaseColor)
        .unwrap();
    let ImageData::Encoded {
        bytes, media_type, ..
    } = &scene[scene[binding.texture].image].data
    else {
        panic!("expected encoded atlas");
    };
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert_eq!(png::dimensions(bytes), Some([RESOLUTION; 2]));
    (
        binding.uv_set,
        png::decode_rgba8(bytes, 1024 * 1024, || Ok(())).unwrap(),
    )
}

fn centroid(scene: &Scene, primitive: &Primitive) -> [u8; 4] {
    let (set, pixels) = atlas(scene, primitive);
    let TexcoordValues::Vec2(uv) = &primitive.texcoord(set).unwrap().values else {
        panic!("expected two-lane projection UVs");
    };
    let [x, y] = std::array::from_fn(|axis| {
        (uv[..3].iter().map(|row| row[axis]).sum::<f32>() * RESOLUTION as f32 / 3.0) as usize
    });
    let offset = (y * RESOLUTION as usize + x) * 4;
    pixels[offset..offset + 4].try_into().unwrap()
}

#[test]
fn view_order_preserves_scene_and_png_bytes_and_blends_in_linear_light() {
    let mut primitive = triangle(0.0);
    primitive.positions = vec![[-0.5, -0.5, 0.5], [0.5, -0.5, -0.5], [0.0, 0.5, 0.0]].into();
    let mut first = scene_with(vec![primitive]);
    let mut second = first.clone();
    let front = MultiviewViewInput::new(ProjectionView::Front, image([255, 0, 0, 255]));
    let right = MultiviewViewInput::new(ProjectionView::Right, image([0, 255, 0, 255]));
    run(
        &mut first,
        config().with_views([front.clone(), right.clone()]),
    );
    run(&mut second, config().with_views([right, front]));
    assert_eq!(first, second);
    assert_eq!(
        centroid(&first, &first.meshes[0].primitives[0]),
        [188, 188, 0, 255]
    );
}

#[test]
fn atlas_appends_after_authored_uv_and_keeps_normal_emissive_and_material_sharing() {
    let mut mapped = triangle(0.0);
    add_uv0(&mut mapped);
    let mut materialless = triangle(0.15);
    materialless.positions = vec![[0.6, -0.5, 0.15], [1.6, -0.5, 0.15], [1.1, 0.5, 0.15]].into();
    let mut scene = scene_with(vec![mapped, materialless]);
    let source = scene.add_image(Image::new(ImageData::Pixels {
        width: 1,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: vec![128, 128, 255, 255].into(),
    }));
    let texture = scene.add_texture(Texture::new(source));
    let mut original = material([0.2, 0.4, 0.8, 0.75]);
    for role in [TextureRole::Normal, TextureRole::Emissive] {
        original.bindings.push(TextureBinding::new(role, texture));
    }
    let id = scene.add_material(original.clone());
    scene.meshes[0].primitives[0].material = Some(id);
    let uv0 = scene.meshes[0].primitives[0].texcoords[0].clone();
    run(
        &mut scene,
        config().with_preserve_emissive(false).with_view(front()),
    );
    let [mapped, materialless] = scene.meshes[0].primitives.as_slice() else {
        panic!()
    };
    assert_eq!(mapped.texcoords[0], uv0);
    assert_eq!(mapped.texcoord(0).unwrap().values, uv0.values);
    assert_eq!(materialless.texcoords.len(), 2);
    for primitive in [mapped, materialless] {
        assert_eq!(atlas(&scene, primitive).0, 1);
        assert_eq!(centroid(&scene, primitive), RED);
    }
    let replacement = &scene[mapped.material.unwrap()];
    assert_eq!(
        replacement.pbr_metallic_roughness.unwrap().base_color,
        [1.0, 1.0, 1.0, 0.75]
    );
    for role in [TextureRole::Normal, TextureRole::Emissive] {
        assert_eq!(replacement.binding(role), original.binding(role));
    }
    assert_eq!(scene[id], original);
}

#[test]
fn front_projection_does_not_cross_a_one_millimeter_gap_within_one_mesh() {
    let mut scene = scene_with(vec![triangle(0.001), triangle(0.0)]);
    let back = scene.add_material(material([0.0, 1.0, 0.0, 1.0]));
    scene.meshes[0].primitives[1].material = Some(back);
    run(&mut scene, config().with_view(front()));
    let [front, back] = scene.meshes[0].primitives.as_slice() else {
        panic!()
    };
    assert_eq!(centroid(&scene, front), RED);
    assert_eq!(centroid(&scene, back), GREEN);
    let (_, pixels) = atlas(&scene, back);
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| **pixel == GREEN)
            .count()
            > 100
    );
}

#[test]
fn opaque_black_survives_bilinear_sampling_beside_transparent_white() {
    let pixels: Vec<u8> = (0..35)
        .flat_map(|_| (0..31).flat_map(|x| if x < 15 { BLACK } else { [255, 255, 255, 127] }))
        .collect();
    let image = ProjectedViewImage::from_rgba8(31, 35, pixels.into()).unwrap();
    let mut scene = scene_with(vec![triangle(0.0)]);
    let green = scene.add_material(material([0.0, 1.0, 0.0, 1.0]));
    scene.meshes[0].primitives[0].material = Some(green);
    run(
        &mut scene,
        config()
            .with_dilation_px(0)
            .with_view(MultiviewViewInput::new(ProjectionView::Front, image)),
    );
    let (set, pixels) = atlas(&scene, &scene.meshes[0].primitives[0]);
    let TexcoordValues::Vec2(uv) = &scene.meshes[0].primitives[0].texcoord(set).unwrap().values
    else {
        panic!("expected Vec2 UVs");
    };
    let [a, b, c] =
        [uv[0], uv[1], uv[2]].map(|[u, v]| [u * RESOLUTION as f32, v * RESOLUTION as f32]);
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let mut black = 0;
    let mut fallback = 0;
    for y in 0..RESOLUTION as usize {
        for x in 0..RESOLUTION as usize {
            let offset = (y * RESOLUTION as usize + x) * 4;
            let pixel: [u8; 4] = pixels[offset..offset + 4].try_into().unwrap();
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let w0 = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) / area;
            let w1 = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                match pixel {
                    BLACK => black += 1,
                    GREEN => fallback += 1,
                    _ => panic!("transparent tap leaked into a color at {pixel:?}"),
                }
            } else {
                // Opaque meshes fill uncovered gutters with opaque black so Web delivery can use JPEG.
                assert_eq!(pixel, BLACK);
            }
        }
    }
    assert!(black > 100 && fallback > 100);
}

#[test]
fn uncovered_texels_resample_original_color_and_bake_the_vertex_multiplier_once() {
    let mut primitive = triangle(0.0);
    add_uv0(&mut primitive);
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::LinearColor,
        vec![[1.0, 0.5, 1.0, 0.5]; 3],
    ));
    let mut scene = scene_with(vec![primitive]);
    let original = scene.add_image(Image::new(ImageData::Pixels {
        width: 1,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: vec![128, 255, 255, 180].into(),
    }));
    let texture = scene.add_texture(Texture::new(original));
    let mut material = material([0.25, 1.0, 0.0, 0.8]);
    material.alpha_mode = AlphaMode::Mask { cutoff: 0.1 };
    material
        .bindings
        .extend([TextureBinding::new(TextureRole::BaseColor, texture); 2]);
    let material = scene.add_material(material);
    scene.meshes[0].primitives[0].material = Some(material);
    run(
        &mut scene,
        config().with_view(MultiviewViewInput::new(
            ProjectionView::Front,
            image([0, 0, 0, 0]),
        )),
    );
    let primitive = &scene.meshes[0].primitives[0];
    let replacement = &scene[primitive.material.unwrap()];
    assert_eq!(
        replacement
            .bindings
            .iter()
            .filter(|binding| binding.role == TextureRole::BaseColor)
            .count(),
        1
    );
    assert_eq!(
        replacement.pbr_metallic_roughness.unwrap().base_color,
        [1.0, 1.0, 1.0, 0.8]
    );
    assert_eq!(primitive.colors[0].values, vec![[1.0, 1.0, 1.0, 0.5]; 3]);
    assert_eq!(centroid(&scene, primitive), [66, 188, 0, 180]);
}

#[test]
fn a_preserved_emitter_occludes_and_a_conventional_material_still_projects() {
    let mut scene = scene_with(vec![triangle(0.001), triangle(0.0)]);
    let mut emitter = material([1.0, 0.0, 1.0, 1.0]);
    emitter.emissive = [0.0, 0.2, 0.0];
    let id = scene.add_material(emitter);
    let ordinary = material([0.0, 1.0, 0.0, 1.0]);
    assert_eq!(ordinary.emissive_strength, 1.0);
    let green = scene.add_material(ordinary);
    scene.meshes[0].primitives[0].material = Some(id);
    scene.meshes[0].primitives[1].material = Some(green);
    let original = scene.meshes[0].primitives[0].clone();
    run(&mut scene, config().with_view(front()));
    let [emitter, back] = scene.meshes[0].primitives.as_slice() else {
        panic!()
    };
    assert_eq!(*emitter, original);
    assert_ne!(back.material, Some(green));
    assert_eq!(centroid(&scene, back), GREEN);

    scene[id].alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
    scene[id]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .base_color[3] = 0.0;
    run(&mut scene, config().with_view(front()));
    let [emitter, back] = scene.meshes[0].primitives.as_slice() else {
        panic!()
    };
    assert_eq!(*emitter, original);
    assert_eq!(centroid(&scene, back), RED);
}

#[test]
fn shared_instanced_geometry_is_split_with_transforms_and_roles_intact() {
    let mut scene = scene_with(vec![triangle(0.0)]);
    let mesh = scene.meshes_iter().next().unwrap().0;
    let root = scene.add_root_node(Node::new());
    let instance = scene.add_mesh_instance(root, mesh).unwrap();
    let locals = vec![trs(-1.0, 1.0), trs(1.0, -2.0)];
    scene[instance].instance_transforms = Some(locals.clone());
    scene[instance]
        .metadata
        .insert("source".into(), MetadataValue::Uint(23));
    let role = scene[instance].collision_role;
    let empty = scene.add_mesh_instance(root, mesh).unwrap();
    scene[empty].instance_transforms = Some(Vec::new());
    let collider = scene.add_mesh_instance(root, mesh).unwrap();
    scene[collider].collision_role = GeometryRoleFlags::COLLIDER_ONLY;
    let mut hidden = Node::new();
    hidden.visible = false;
    hidden.transform = trs(500.0, 1.0);
    let hidden = scene.add_child_node(root, hidden).unwrap();
    let leaf = scene.add_child_node(hidden, Node::new()).unwrap();
    let invisible = scene.add_mesh_instance(leaf, mesh).unwrap();
    let original = scene.clone();
    run(&mut scene, config().with_view(front()));
    assert_eq!(scene[mesh], original[mesh]);
    assert_eq!(scene[invisible], original[invisible]);
    assert_eq!(scene[collider], original[collider]);
    assert_eq!(scene[empty], original[empty]);
    assert_eq!(scene[root].mesh_instances, vec![empty, collider]);
    let [retained, left, mirrored] = scene[root].children[..] else {
        panic!()
    };
    assert_eq!(retained, hidden);
    let mut mesh_ids = Vec::new();
    for (node, local) in [left, mirrored].into_iter().zip(locals) {
        assert_eq!(scene[node].parent, Some(root));
        assert_eq!(scene[node].transform, local);
        let attached = &scene[scene[node].mesh_instances[0]];
        assert_eq!(attached.collision_role, role);
        assert_eq!(attached.metadata, original[instance].metadata);
        assert!(attached.instance_transforms.is_none());
        mesh_ids.push(attached.mesh);
        assert_eq!(centroid(&scene, &scene[attached.mesh].primitives[0]), RED);
    }
    assert_ne!(mesh_ids[0], mesh_ids[1]);
}

fn trs(x: f32, sx: f32) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: Vec3::new(x, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(sx, 1.0, 1.0),
    }
}

#[test]
fn late_cancellation_and_budget_errors_leave_the_scene_unchanged() {
    let original = scene_with(vec![triangle(0.0)]);
    let configured = config().with_view(front());
    let token = CancellationToken::new();
    let cancel = |event: PostProcessProgress<'_>| {
        if event.fraction >= 0.99 {
            token.cancel();
        }
    };
    let mut scene = original.clone();
    let mut context = PassContext::new()
        .with_cancellation(token.clone())
        .with_progress(&cancel);
    let error = ProjectMultiviewPass::new(configured.clone())
        .run(&mut scene, &mut context)
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert!(token.is_cancelled());
    assert_eq!(scene, original);

    let memory = PostProcessBudget::default().with_max_memory_bytes(32 * 1024);
    for (config, mut context, budget) in [
        (
            configured.clone().with_max_peak_bytes(32 * 1024),
            PassContext::new(),
            "memory",
        ),
        (
            configured.clone(),
            PassContext::new().with_budget(memory),
            "memory",
        ),
        (
            configured.with_max_raster_pixels(30_000),
            PassContext::new(),
            "raster-pixel",
        ),
    ] {
        let error = ProjectMultiviewPass::new(config)
            .run(&mut scene, &mut context)
            .unwrap_err();
        assert!(error.to_string().contains(budget), "{error}");
        assert_eq!(scene, original);
    }
}

#[test]
fn static_scope_rejects_skin_active_morphs_and_animated_ancestors() {
    let mut base = scene_with(vec![triangle(0.0)]);
    let mesh = base.meshes_iter().next().unwrap().0;
    let root = base.add_root_node(Node::new());
    let leaf = base.add_child_node(root, Node::new()).unwrap();
    let instance = base.add_mesh_instance(leaf, mesh).unwrap();
    let mut skinned = base.clone();
    skinned
        .skins
        .push(Skin::new(vec![root], vec![Mat4::IDENTITY]));
    skinned[instance].skin = Some(SkinId(0));
    let mut morphed = base.clone();
    morphed[mesh].default_morph_weights.push(0.5);
    morphed[mesh].morph_targets.push(Default::default());
    let mut animated = base.clone();
    animated[root].transform = trs(0.0, 1.0);
    animated.animations.push(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(root),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]),
        )],
    ));
    let mut material_animation = base;
    let id = material_animation.add_material(material([1.0; 4]));
    material_animation[mesh].primitives[0].material = Some(id);
    material_animation.animations.push(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer("/materials/0/pbrMetallicRoughness/baseColorFactor".into()),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec4(vec![[1.0; 4], [0.2; 4]]),
        )],
    ));
    for (mut scene, expected) in [
        (skinned, "skins"),
        (morphed, "morph"),
        (animated, "animation"),
        (material_animation, "animation"),
    ] {
        let original = scene.clone();
        let error = ProjectMultiviewPass::new(config().with_view(front()))
            .run(&mut scene, &mut PassContext::new())
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
        assert_eq!(scene, original);
    }
}

#[test]
fn shelf_packer_handles_over_256_islands_deterministically() {
    let mut base = Scene::new();
    base.space = SceneSpace::GLTF;
    let blue = base.add_material(material([0.0, 0.0, 1.0, 1.0]));
    let mut prim = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0, 0.0, 0.0], [0.04, 0.0, 0.0], [0.02, 0.04, 0.0]].into(),
    );
    prim.material = Some(blue);
    let mesh = base.add_mesh(LogicalMesh::new(vec![prim]));
    let root = base.add_root_node(Node::new());
    // 280 distinct front-facing triangles -> 280 islands (> MAX_RECTS_ISLAND_LIMIT = 256).
    for index in 0..280usize {
        let col = (index % 20) as f32;
        let row = (index / 20) as f32;
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::new(col * 0.05, row * 0.05, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        let child = base.add_child_node(root, node).unwrap();
        base.add_mesh_instance(child, mesh).unwrap();
    }
    let view = MultiviewViewInput::new(
        ProjectionView::Front,
        ProjectedViewImage::from_rgba8(256, 256, RED.repeat(256 * 256).into()).unwrap(),
    );
    let cfg = ProjectMultiviewConfig::new()
        .with_resolution(512)
        .with_view(view);
    let mut first = base.clone();
    let mut second = base;
    run(&mut first, cfg.clone());
    run(&mut second, cfg);
    assert_eq!(first, second);
    // Spot-check a middle and last placement to verify projected red color landed on the shelf atlas.
    for check in [0usize, 140, 279] {
        let mesh_id = first.mesh_instances[check].mesh;
        let prim = &first[mesh_id].primitives[0];
        let binding = first[prim.material.unwrap()]
            .binding(TextureRole::BaseColor)
            .unwrap();
        let ImageData::Encoded { bytes, .. } = &first[first[binding.texture].image].data else {
            panic!("expected encoded atlas");
        };
        let pixels = png::decode_rgba8(bytes, 4 * 1024 * 1024, || Ok(())).unwrap();
        let TexcoordValues::Vec2(uv) = &prim.texcoord(binding.uv_set).unwrap().values else {
            panic!("expected Vec2 UVs");
        };
        let [x, y] = std::array::from_fn(|axis| {
            (uv[..3].iter().map(|row| row[axis]).sum::<f32>() * 512.0 / 3.0) as usize
        });
        let offset = (y * 512 + x) * 4;
        assert_eq!(&pixels[offset..offset + 4], &RED);
    }
}

#[test]
fn coplanar_midline_zero_depth_preserves_bilinear_sampling() {
    let mut prim = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [-0.5, -0.5, 0.0],
            [0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, 0.5, 0.0],
        ]
        .into(),
    );
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let blue = scene.add_material(material([0.0, 0.0, 1.0, 1.0]));
    prim.material = Some(blue);
    scene.add_mesh(LogicalMesh::new(vec![prim]));
    let view = MultiviewViewInput::new(
        ProjectionView::Front,
        ProjectedViewImage::from_rgba8(64, 64, RED.repeat(64 * 64).into()).unwrap(),
    );
    run(&mut scene, config().with_view(view));
    let prim = &scene.meshes[0].primitives[0];
    let (set, pixels) = atlas(&scene, prim);
    let TexcoordValues::Vec2(uv) = &prim.texcoord(set).unwrap().values else {
        panic!("expected Vec2 UVs");
    };
    // Sample directly along the shared diagonal between triangles 0 and 1 at z = 0 (recentered depth = 0).
    let diag_u = (uv[0][0] + uv[2][0]) * 0.5;
    let diag_v = (uv[0][1] + uv[2][1]) * 0.5;
    let x = (diag_u * RESOLUTION as f32).floor() as usize;
    let y = (diag_v * RESOLUTION as f32).floor() as usize;
    let offset = (y * RESOLUTION as usize + x) * 4;
    assert_eq!(&pixels[offset..offset + 4], &RED);
}
