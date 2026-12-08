use baozi_core::{
    AlphaMode, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, BlendMode, ClearcoatFactors, DiffuseTransmissionFactors,
    Image, ImageData, ImageId, LogicalMesh, Material, MorphDelta, MorphTargetDeltas,
    MorphTargetInfo, Node, PbrMetallicRoughness, Primitive, Sampler, Scene, ShadingModel,
    TangentAttribute, TangentBasis, TexcoordChannel, TexcoordValues, TexelFilter, Texture,
    TextureBinding, TextureRole, TopologyKind, TransmissionFactors, TypedAttribute, UvOrigin, Vec3,
};
use baozi_eval::preview::{
    PreviewConfig, PreviewError, PreviewLayout, PreviewMode, PreviewOutput, PreviewTexture,
    PreviewTextures, PreviewView, ShadingStyle, render_pose_preview_with_textures,
    render_scene_preview_with_textures,
};
use baozi_eval::{SceneEvaluator, ScenePose};

fn config(mode: PreviewMode) -> PreviewConfig {
    PreviewConfig::single(PreviewView::Front)
        .with_width(96)
        .with_height(96)
        .with_mode(mode)
        .with_show_grid(false)
        .with_show_overlay(false)
        .with_highlight_backfaces(false)
}

fn quad(depth: f32) -> Primitive {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [-1.0, -1.0, depth],
            [1.0, -1.0, depth],
            [1.0, 1.0, depth],
            [-1.0, 1.0, depth],
        ]
        .into(),
    );
    primitive.indices = Some(vec![0, 1, 2, 0, 2, 3]);
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]),
    ));
    primitive
}

fn image(scene: &mut Scene, name: &str) -> ImageId {
    scene.add_image(Image::new(ImageData::External {
        uri: format!("{name}.png"),
        media_type: None,
    }))
}

fn bind(scene: &mut Scene, material: &mut Material, role: TextureRole, image: ImageId) {
    let texture = scene.add_texture(Texture::new(image));
    material.bindings.push(TextureBinding::new(role, texture));
}

fn decoded(textures: &mut PreviewTextures, image: ImageId, rgba: [u8; 4]) {
    textures
        .images
        .insert(image, PreviewTexture::new(1, 1, rgba.to_vec()).unwrap());
}

fn nearest(scene: &mut Scene, binding: &TextureBinding) {
    let mut sampler = Sampler::default();
    sampler.magnification = TexelFilter::Nearest;
    scene.textures[binding.texture.index()].sampler = Some(scene.add_sampler(sampler));
}

fn surface(scene: &mut Scene, material: Material, mut primitive: Primitive) -> Primitive {
    primitive.material = Some(scene.add_material(material));
    primitive
}

fn pbr(base_color: [f32; 4]) -> Material {
    Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color,
        metallic: 0.0,
        roughness: 0.45,
    })
}

fn unlit(base_color: [f32; 4]) -> Material {
    let mut material = pbr(base_color);
    material.shading_model = ShadingModel::Unlit;
    material
}

fn shaded(scene: &Scene, textures: &PreviewTextures) -> PreviewOutput {
    render_scene_preview_with_textures(scene, &config(PreviewMode::Shaded), textures, None).unwrap()
}

fn pixel(output: &PreviewOutput, x: usize, y: usize) -> [u8; 4] {
    let start = (y * output.image.width as usize + x) * 4;
    output.image.rgba[start..start + 4].try_into().unwrap()
}

fn pointer(path: &str, times: &[f64], values: AnimationValues) -> AnimationChannel {
    AnimationChannel::new(
        AnimationTarget::Pointer(path.into()),
        AnimationInterpolation::Step,
        times.to_vec(),
        values,
    )
}

#[test]
fn image_discovery_is_mode_scoped_ordered_and_uses_sampled_visibility() {
    let mut scene = Scene::new();
    let normal = image(&mut scene, "normal");
    let emission = image(&mut scene, "emission");
    let orm = image(&mut scene, "orm");
    let color = image(&mut scene, "color");
    let skipped = image(&mut scene, "skipped");
    let mut material = pbr([1.0; 4]);
    bind(&mut scene, &mut material, TextureRole::BaseColor, color);
    bind(&mut scene, &mut material, TextureRole::Occlusion, orm);
    bind(&mut scene, &mut material, TextureRole::Normal, normal);
    bind(
        &mut scene,
        &mut material,
        TextureRole::MetallicRoughness,
        orm,
    );
    bind(&mut scene, &mut material, TextureRole::Emissive, emission);
    let active = surface(&mut scene, material, quad(0.0));
    let mut skipped_material = pbr([1.0; 4]);
    bind(
        &mut scene,
        &mut skipped_material,
        TextureRole::BaseColor,
        skipped,
    );
    let skipped_surface = surface(&mut scene, skipped_material, quad(0.0));
    let mut point = Primitive::new(TopologyKind::Points, vec![[0.0_f32; 3]].into());
    point.material = skipped_surface.material;
    let mesh = scene.add_mesh(LogicalMesh::new(vec![active, point]));
    let skipped_mesh = scene.add_mesh(LogicalMesh::new(vec![skipped_surface]));
    let parent = scene.add_root_node(Node::new());
    let owner = scene.add_child_node(parent, Node::new()).unwrap();
    scene.add_mesh_instance(owner, mesh).unwrap();
    let empty = scene.add_mesh_instance(owner, skipped_mesh).unwrap();
    scene[empty].instance_transforms = Some(Vec::new());
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer("/nodes/0/extensions/KHR_node_visibility/visible".into()),
            AnimationInterpolation::Step,
            vec![0.0, 1.0],
            AnimationValues::Bool(vec![true, false]),
        )],
    ));
    let discover = |mode, pose: Option<&ScenePose>| {
        PreviewTextures::required_image_ids_for_mode(&scene, pose, mode, None)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert_eq!(discover(PreviewMode::Albedo, None), vec![color]);
    assert_eq!(
        PreviewTextures::required_image_ids(&scene, None, None).unwrap(),
        [color].into_iter().collect()
    );
    assert_eq!(
        discover(PreviewMode::Shaded, None),
        vec![normal, emission, orm, color]
    );
    for mode in [PreviewMode::Clay, PreviewMode::Contact] {
        assert!(discover(mode, None).is_empty());
    }
    let mut pose = ScenePose::default();
    SceneEvaluator::new()
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert!(discover(PreviewMode::Shaded, Some(&pose)).is_empty());

    scene.mesh_instances.clear();
    assert_eq!(
        PreviewTextures::required_image_ids_for_mode(&scene, None, PreviewMode::Albedo, None)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        vec![color, skipped]
    );
}

#[test]
fn shaded_unlit_masks_before_depth_and_reports_unavailable_textures() {
    let mut scene = Scene::new();
    let color = image(&mut scene, "mask");
    let emission = image(&mut scene, "fallback_emission");
    let mut front = unlit([0.5, 1.0, 0.0, 1.0]);
    front.alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
    front.source_index = Some(0);
    front.emissive = [1.0; 3];
    bind(&mut scene, &mut front, TextureRole::BaseColor, color);
    bind(&mut scene, &mut front, TextureRole::Emissive, emission);
    let front = surface(&mut scene, front, quad(1.0));
    let back = surface(&mut scene, unlit([0.0, 0.0, 1.0, 1.0]), quad(0.0));
    scene.add_mesh(LogicalMesh::new(vec![front, back]));
    assert_eq!(
        PreviewTextures::required_image_ids_for_mode(&scene, None, PreviewMode::Shaded, None)
            .unwrap(),
        [color].into_iter().collect()
    );
    let mut textures = PreviewTextures::default();
    decoded(&mut textures, color, [255, 128, 255, 0]);
    let masked = shaded(&scene, &textures);
    assert_eq!(pixel(&masked, 48, 48), [0, 0, 255, 255]);
    assert_eq!(masked.report.coverage.textured_triangles, 2);
    assert_eq!(masked.report.coverage.fallback_texture_triangles, 0);

    decoded(&mut textures, color, [255, 128, 255, 128]);
    let covered = shaded(&scene, &textures);
    assert_eq!(pixel(&covered, 48, 48), [188, 128, 0, 255]);
    assert_eq!(
        masked.report.coverage.covered_pixel_count,
        covered.report.coverage.covered_pixel_count
    );

    textures.unsupported_images.insert(color);
    let fallback = shaded(&scene, &textures);
    assert_eq!(pixel(&fallback, 48, 48), [188, 255, 0, 255]);
    assert_eq!(fallback.report.coverage.textured_triangles, 0);
    assert_eq!(fallback.report.coverage.fallback_texture_triangles, 2);

    textures.unsupported_images.clear();
    scene.materials[0].bindings[0].uv_set = 9;
    let bad_uv = shaded(&scene, &textures);
    assert_eq!(bad_uv, fallback);
}

#[test]
fn shaded_authored_unlit_preserves_base_emission_and_blending_in_pbr_and_toon() {
    let mut scene = Scene::new();
    let emission = image(&mut scene, "emission");
    let mut front = unlit([0.5, 0.0, 0.0, 0.5]);
    front.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    front.emissive = [0.25, 0.25, 0.0];
    front.emissive_strength = 3.0;
    bind(&mut scene, &mut front, TextureRole::Emissive, emission);
    front.bindings[0].strength = 0.5;
    let front = surface(&mut scene, front, quad(1.0));
    let back = surface(&mut scene, unlit([0.0, 0.0, 1.0, 1.0]), quad(0.0));
    scene.add_mesh(LogicalMesh::new(vec![front, back]));
    assert_eq!(
        PreviewTextures::required_image_ids_for_mode(&scene, None, PreviewMode::Shaded, None)
            .unwrap(),
        [emission].into_iter().collect()
    );
    let mut textures = PreviewTextures::default();
    decoded(&mut textures, emission, [0, 255, 0, 255]);

    let pbr = shaded(&scene, &textures);
    // Over the blue backing, the linear result is [0.25, 0.1875, 0.5].
    assert_eq!(pixel(&pbr, 48, 48), [137, 120, 188, 255]);
    let toon = render_scene_preview_with_textures(
        &scene,
        &config(PreviewMode::Shaded).with_shading_style(ShadingStyle::Toon),
        &textures,
        None,
    )
    .unwrap();
    assert_eq!(toon, pbr);
}

#[test]
fn shaded_matcap_uses_clay_for_unlit_emissive_surfaces() {
    let mut scene = Scene::new();
    let mut cyan = unlit([0.0, 1.0, 1.0, 1.0]);
    cyan.emissive = [0.0, 1.0, 1.0];
    let surface = surface(&mut scene, cyan, quad(0.0));
    scene.add_mesh(LogicalMesh::new(vec![surface]));
    let textures = PreviewTextures::default();
    assert_eq!(
        pixel(&shaded(&scene, &textures), 48, 48),
        [0, 255, 255, 255]
    );

    let matcap = config(PreviewMode::Shaded).with_shading_style(ShadingStyle::Matcap);
    let render = |scene: &Scene| {
        render_scene_preview_with_textures(scene, &matcap, &textures, None).unwrap()
    };
    let cyan = render(&scene);
    scene.materials[0] = pbr([1.0; 4]);
    let clay = render(&scene);
    assert_ne!(pixel(&clay, 48, 48), [0, 255, 255, 255]);
    assert_eq!(cyan.image, clay.image);
}

#[test]
fn shaded_maps_and_coating_affect_distinct_lighting_terms() {
    let mut scene = Scene::new();
    let orm = image(&mut scene, "orm");
    let emission = image(&mut scene, "emission");
    let mut material = pbr([0.36, 0.32, 0.26, 1.0]);
    material.pbr_metallic_roughness.as_mut().unwrap().metallic = 1.0;
    material.emissive = [0.0, 0.5, 0.0];
    material.emissive_strength = 2.0;
    bind(
        &mut scene,
        &mut material,
        TextureRole::MetallicRoughness,
        orm,
    );
    bind(&mut scene, &mut material, TextureRole::Occlusion, orm);
    bind(&mut scene, &mut material, TextureRole::Emissive, emission);
    let primitive = surface(&mut scene, material, quad(0.0));
    scene.add_mesh(LogicalMesh::new(vec![primitive]));

    let mut textures = PreviewTextures::default();
    decoded(&mut textures, orm, [255, 255, 0, 255]);
    decoded(&mut textures, emission, [255, 0, 255, 255]);
    let lit = shaded(&scene, &textures);
    assert_eq!(lit.report.coverage.textured_triangles, 2);
    let lit = pixel(&lit, 48, 48);
    assert!(lit[0] > 100 && lit[0] > lit[2], "{lit:?}");

    decoded(&mut textures, orm, [0, 255, 0, 255]);
    let occluded = pixel(&shaded(&scene, &textures), 48, 48);
    assert!(occluded[0] < lit[0] && occluded[2] > 50, "{occluded:?}");

    decoded(&mut textures, orm, [0, 255, 255, 255]);
    let metallic = pixel(&shaded(&scene, &textures), 48, 48);
    assert!(metallic[0] < occluded[0], "{metallic:?} vs {occluded:?}");
    decoded(&mut textures, orm, [0, 96, 255, 255]);
    let smoother = pixel(&shaded(&scene, &textures), 48, 48);
    assert_ne!(smoother[0], metallic[0]);

    scene.materials[0].clearcoat = Some(ClearcoatFactors {
        factor: 1.0,
        roughness: 0.72,
    });
    let coated = pixel(&shaded(&scene, &textures), 48, 48);
    assert_ne!(coated[0], smoother[0]);

    decoded(&mut textures, emission, [0, 128, 0, 255]);
    let emissive = pixel(&shaded(&scene, &textures), 48, 48);
    assert_eq!([emissive[0], emissive[2]], [coated[0], coated[2]]);
    assert!(emissive[1] > coated[1] + 30, "{emissive:?}");
}

#[test]
fn shaded_blends_in_linear_light_behind_depth_and_ignores_zero_alpha() {
    let mut scene = Scene::new();
    let mut near = unlit([1.0, 0.0, 0.0, 0.5]);
    let mut far = unlit([0.0, 1.0, 0.0, 0.5]);
    near.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    far.alpha_mode = near.alpha_mode;
    let near = surface(&mut scene, near, quad(2.0));
    let far = surface(&mut scene, far, quad(1.0));
    let back = surface(&mut scene, unlit([0.0, 0.0, 1.0, 1.0]), quad(0.0));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![near, back, far]));
    let textures = PreviewTextures::default();
    let forward = shaded(&scene, &textures);
    assert_eq!(pixel(&forward, 48, 48), [188, 137, 137, 255]);
    assert_eq!(forward.report.coverage.approximated_material_triangles, 4);
    scene[mesh].primitives.reverse();
    assert_eq!(forward, shaded(&scene, &textures));

    scene[mesh].primitives[1].positions = quad(3.0).positions;
    let blocked = shaded(&scene, &textures);
    assert_eq!(pixel(&blocked, 48, 48), [0, 0, 255, 255]);

    scene[mesh].primitives.truncate(1);
    scene.materials[1]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .base_color[3] = 0.0;
    let empty = shaded(&scene, &textures);
    assert_eq!(empty.report.coverage.rendered_triangles, 2);
    assert_eq!(empty.report.coverage.covered_pixel_count, 0);
    assert_eq!(pixel(&empty, 48, 48), [26, 31, 41, 255]);
}

#[test]
fn shaded_transmission_reveals_the_already_rendered_surface() {
    let mut scene = Scene::new();
    let front = surface(&mut scene, pbr([1.0, 0.0, 0.0, 1.0]), quad(1.0));
    let back = surface(&mut scene, unlit([0.0, 0.0, 1.0, 1.0]), quad(0.0));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![front, back]));
    let textures = PreviewTextures::default();
    let opaque = pixel(&shaded(&scene, &textures), 48, 48);
    scene.materials[0].transmission = Some(TransmissionFactors { factor: 0.86 });
    let transmission = shaded(&scene, &textures);
    assert_eq!(
        transmission.report.coverage.approximated_material_triangles,
        2
    );
    let transmitted = pixel(&transmission, 48, 48);
    assert!(transmitted[2] > 220 && transmitted[0] < opaque[0]);
    scene[mesh].primitives.reverse();
    assert_eq!(transmission, shaded(&scene, &textures));
}

#[test]
fn shaded_uses_corner_normals() {
    let mut scene = Scene::new();
    scene.space.uv_origin = Some(UvOrigin::TopLeft);
    let normal = image(&mut scene, "directional_normal");
    let mut material = pbr([0.70, 0.70, 0.70, 1.0]);
    bind(&mut scene, &mut material, TextureRole::Normal, normal);
    let mut primitive = quad(0.0);
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Corner,
        vec![[0.0, 0.0, 1.0]; 6],
    ));
    let primitive = surface(&mut scene, material, primitive);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let mut textures = PreviewTextures::default();
    decoded(&mut textures, normal, [128, 235, 196, 255]);
    let derived = shaded(&scene, &textures);
    assert_eq!(pixel(&derived, 65, 65), pixel(&derived, 30, 30));

    scene.materials[0].bindings.clear();
    let flat = shaded(&scene, &textures);
    assert_eq!(pixel(&flat, 65, 65), pixel(&flat, 30, 30));
    scene[mesh].primitives[0].normals.as_mut().unwrap().values[3..].fill([0.0, 0.8, 0.6]);
    let tilted = shaded(&scene, &textures);
    assert_eq!(pixel(&tilted, 65, 65), pixel(&flat, 65, 65));
    assert_ne!(pixel(&tilted, 30, 30), pixel(&flat, 30, 30));
}

#[test]
fn shaded_unlit_morph_frame_attributes_do_not_raise_the_budget() {
    let mut scene = Scene::new();
    let vertices = 256;
    let mut points = vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]];
    points.resize(vertices, [0.0; 3]);
    let mut primitive = Primitive::new(TopologyKind::Triangles, points.into());
    primitive.indices = Some(vec![0, 1, 2]);
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Corner,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]]),
    ));
    primitive.morph_deltas.push(
        MorphTargetDeltas::default()
            .with_positions(Some(MorphDelta::Dense(vec![[0.0, 0.0, 0.25]; vertices]))),
    );
    let map = image(&mut scene, "morph_budget_normal");
    let mut material = unlit([1.0, 0.0, 0.0, 1.0]);
    bind(&mut scene, &mut material, TextureRole::Normal, map);
    let primitive = surface(&mut scene, material, primitive);
    let mut mesh = LogicalMesh::new(vec![primitive]);
    mesh.morph_targets.push(MorphTargetInfo::default());
    mesh.default_morph_weights.push(1.0);
    let mesh = scene.add_mesh(mesh);
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    let config = config(PreviewMode::Shaded).with_width(16).with_height(16);
    let config = config.with_budget(config.budget.with_max_memory_bytes(30 * 1024));
    let mut textures = PreviewTextures::default();
    decoded(&mut textures, map, [128, 235, 196, 255]);
    let render = |scene: &Scene, textures: &PreviewTextures| {
        let pose = ScenePose::from_rest(scene).unwrap();
        render_pose_preview_with_textures(scene, &pose, &config, textures, None)
    };
    let baseline = render(&scene, &textures).unwrap();
    assert_eq!(baseline.report.coverage.rendered_triangles, 1);
    let primitive = &mut scene[mesh].primitives[0];
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0]; vertices],
    ));
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![[1.0, 0.0, 0.0, 1.0]; vertices],
        TangentBasis::MikkTSpace(0),
    ));
    primitive.morph_deltas[0].normals = Some(MorphDelta::Dense(vec![[0.0, 0.5, 0.0]; vertices]));
    primitive.morph_deltas[0].tangents = Some(MorphDelta::Dense(vec![[0.0, 0.1, 0.0]; vertices]));
    assert_eq!(render(&scene, &textures).unwrap(), baseline);

    scene.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    assert!(matches!(
        render(&scene, &textures),
        Err(PreviewError::BudgetExceeded {
            resource: "memory_bytes",
            ..
        })
    ));
    assert!(render(&scene, &PreviewTextures::default()).is_ok());
    scene[mesh].default_morph_weights[0] = 0.0;
    assert!(render(&scene, &textures).is_ok());
}

#[test]
fn shaded_samples_animated_alpha_cutoff_before_depth() {
    let mut scene = Scene::new();
    let mut front = unlit([1.0, 0.0, 0.0, 0.5]);
    front.alpha_mode = AlphaMode::Mask { cutoff: 0.3 };
    let front = surface(&mut scene, front, quad(1.0));
    let back = surface(&mut scene, unlit([0.0, 0.0, 1.0, 1.0]), quad(0.0));
    scene.add_mesh(LogicalMesh::new(vec![front, back]));
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![pointer(
            "/materials/0/alphaCutoff",
            &[0.0, 1.0],
            AnimationValues::Scalar(vec![0.3, 0.75]),
        )],
    ));
    let mut pose = ScenePose::default();
    for (time, expected) in [(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])] {
        SceneEvaluator::new()
            .evaluate_clip(&scene, clip, time, &mut pose)
            .unwrap();
        let output = render_pose_preview_with_textures(
            &scene,
            &pose,
            &config(PreviewMode::Shaded),
            &PreviewTextures::default(),
            None,
        )
        .unwrap();
        assert_eq!(pixel(&output, 48, 48), expected, "time {time}");
    }
}

#[test]
fn shaded_samples_animated_base_color_and_uv_transform() {
    let mut scene = Scene::new();
    let color = image(&mut scene, "animated_color");
    let mut material = unlit([1.0; 4]);
    bind(&mut scene, &mut material, TextureRole::BaseColor, color);
    nearest(&mut scene, &material.bindings[0]);
    let mut primitive = quad(0.0);
    primitive.texcoords[0].values = TexcoordValues::Vec2(vec![[0.25; 2]; 4]);
    let primitive = surface(&mut scene, material, primitive);
    scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let times = [0.0, 0.25, 0.5, 0.75];
    let transform =
        "/materials/0/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform";
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![
            pointer(
                "/materials/0/pbrMetallicRoughness/baseColorFactor",
                &times,
                AnimationValues::Vec4(vec![
                    [1.0; 4],
                    [0.25, 1.0, 1.0, 1.0],
                    [1.0, 0.25, 1.0, 1.0],
                    [1.0, 1.0, 0.25, 1.0],
                ]),
            ),
            pointer(
                &format!("{transform}/offset"),
                &times,
                AnimationValues::Vec2(vec![[0.0; 2], [0.5, 0.0], [0.0; 2], [0.0; 2]]),
            ),
            pointer(
                &format!("{transform}/rotation"),
                &times,
                AnimationValues::Scalar(vec![0.0, 0.0, std::f32::consts::PI, 0.0]),
            ),
            pointer(
                &format!("{transform}/scale"),
                &times,
                AnimationValues::Vec2(vec![[1.0; 2], [1.0; 2], [1.0; 2], [1.0, 3.0]]),
            ),
        ],
    ));
    let mut textures = PreviewTextures::default();
    textures.images.insert(
        color,
        PreviewTexture::new(
            2,
            2,
            [
                [255, 255, 255, 255],
                [255, 0, 255, 255],
                [0, 255, 255, 255],
                [255, 255, 0, 255],
            ]
            .concat(),
        )
        .unwrap(),
    );
    let mut pose = ScenePose::default();
    for (time, expected) in times.into_iter().zip([
        [255, 255, 255, 255],
        [137, 0, 255, 255],
        [255, 137, 0, 255],
        [0, 255, 137, 255],
    ]) {
        SceneEvaluator::new()
            .evaluate_clip(&scene, clip, time, &mut pose)
            .unwrap();
        let output = render_pose_preview_with_textures(
            &scene,
            &pose,
            &config(PreviewMode::Shaded),
            &textures,
            None,
        )
        .unwrap();
        assert_eq!(pixel(&output, 48, 48), expected, "time {time}");
    }
}

#[test]
fn shaded_admits_transparency_using_sampled_transmission() {
    let mut scene = Scene::new();
    let mut front = pbr([1.0, 0.0, 0.0, 1.0]);
    front.transmission = Some(TransmissionFactors { factor: 0.0 });
    let front = surface(&mut scene, front, quad(1.0));
    let back = surface(&mut scene, unlit([0.0, 0.0, 1.0, 1.0]), quad(0.0));
    scene.add_mesh(LogicalMesh::new(vec![front, back]));
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![pointer(
            "/materials/0/extensions/KHR_materials_transmission/transmissionFactor",
            &[0.0, 1.0],
            AnimationValues::Scalar(vec![0.0, 1.0]),
        )],
    ));
    let textures = PreviewTextures::default();
    let roomy = config(PreviewMode::Shaded);
    let tight = roomy.with_budget(roomy.budget.with_max_memory_bytes(100_000));
    let render = |scene: &Scene, pose: &ScenePose, config: &PreviewConfig| {
        render_pose_preview_with_textures(scene, pose, config, &textures, None)
    };
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    evaluator
        .evaluate_clip(&scene, clip, 0.0, &mut pose)
        .unwrap();
    let opaque = render(&scene, &pose, &tight).unwrap();
    assert!(pixel(&opaque, 48, 48)[2] < 64);
    evaluator
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert!(matches!(
        render(&scene, &pose, &tight),
        Err(PreviewError::BudgetExceeded {
            resource: "memory_bytes",
            ..
        })
    ));
    let transmitted = render(&scene, &pose, &roomy).unwrap();
    assert_eq!(
        transmitted.report.coverage.approximated_material_triangles,
        2
    );
    assert!(pixel(&transmitted, 48, 48)[2] >= 249);
}

#[test]
fn shaded_rotated_normal_uv_preserves_surface_scale() {
    let mut scene = Scene::new();
    scene.space.uv_origin = Some(UvOrigin::BottomLeft);
    let normal = image(&mut scene, "rotated_x_normal");
    let mut material = pbr([0.7, 0.7, 0.7, 1.0]);
    bind(&mut scene, &mut material, TextureRole::Normal, normal);
    material.bindings[0].transform.rotation = std::f32::consts::FRAC_PI_4;
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    ));
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Corner,
        vec![[0.0, 0.0, 1.0]; 3],
    ));
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Corner,
        vec![[1.0, 0.0, 0.0, 1.0]; 3],
        TangentBasis::MikkTSpace(0),
    ));
    let primitive = surface(&mut scene, material, primitive);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let mut textures = PreviewTextures::default();
    decoded(&mut textures, normal, [255, 184, 196, 255]);
    let tangent = Vec3::new(10.0, -1.0, 0.0).normalize_or_zero();
    let geometric = Vec3::new(0.0, 0.0, 1.0);
    let bitangent = geometric.cross(tangent);
    let probe = |output: &PreviewOutput| pixel(output, 34, 48);
    for normal in [geometric, -geometric] {
        let set_normals = |scene: &mut Scene, normal: Vec3| {
            scene[mesh].primitives[0]
                .normals
                .as_mut()
                .unwrap()
                .values
                .fill(normal.to_array());
        };
        set_normals(&mut scene, normal);
        let authored = shaded(&scene, &textures);
        let tangents = scene[mesh].primitives[0].tangents.take();
        let derived = shaded(&scene, &textures);
        let bindings = std::mem::take(&mut scene.materials[0].bindings);
        let expected_normal =
            (tangent + (113.0 / 255.0) * bitangent + (137.0 / 255.0) * normal).normalize_or_zero();
        set_normals(&mut scene, expected_normal);
        let expected = shaded(&scene, &textures);
        assert_eq!(probe(&derived), probe(&expected), "normal {normal:?}");
        assert_eq!(probe(&authored), probe(&expected), "normal {normal:?}");
        scene[mesh].primitives[0].tangents = tangents;
        scene.materials[0].bindings = bindings;
    }
}

#[test]
fn shaded_mirrored_islands_agree_with_and_without_mikk_tangents_at_four_poses() {
    let mut scene = Scene::new();
    let normal = image(&mut scene, "mirrored_normal");
    let mut material = pbr([0.7, 0.7, 0.7, 1.0]);
    bind(&mut scene, &mut material, TextureRole::Normal, normal);
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [-2.0, -1.0, 0.0],
            [-0.15, -1.0, 0.0],
            [-2.0, 1.0, 0.0],
            [0.2, -0.5, 0.0],
            [2.0, -0.5, 0.0],
            [0.2, 1.5, 0.0],
        ]
        .into(),
    );
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Corner,
        TexcoordValues::Vec2(vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [0.0, 1.0],
            [0.0, 1.0],
            [1.0, 1.0],
            [0.0, 0.0],
        ]),
    ));
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Corner,
        vec![[0.0, 0.0, 1.0]; 6],
    ));
    let primitive = surface(&mut scene, material, primitive);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    let keys = [0.0, 0.25, 0.5, 0.75, 1.0];
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeRotation(node),
            AnimationInterpolation::Linear,
            keys.to_vec(),
            AnimationValues::Quat(
                keys.map(|t| {
                    let (sine, cosine) = ((t * std::f64::consts::PI) as f32).sin_cos();
                    [0.0, 0.0, sine, cosine]
                })
                .to_vec(),
            ),
        )],
    ));
    let mut textures = PreviewTextures::default();
    decoded(&mut textures, normal, [128, 235, 196, 255]);
    let options = config(PreviewMode::Shaded);
    let mut top_left = Vec::new();
    let x_axis = Vec3::new(1.0, 0.0, 0.0);
    for origin in [UvOrigin::TopLeft, UvOrigin::BottomLeft] {
        scene.space.uv_origin = Some(origin);
        if origin == UvOrigin::BottomLeft {
            let TexcoordValues::Vec2(uv) = &mut scene[mesh].primitives[0].texcoords[0].values
            else {
                unreachable!();
            };
            for [_, v] in uv {
                *v = 1.0 - *v;
            }
        }
        for (frame, time) in [0.0, 0.19, 0.48, 0.83].into_iter().enumerate() {
            let mut pose = ScenePose::default();
            SceneEvaluator::new()
                .evaluate_clip(&scene, clip, time, &mut pose)
                .unwrap();
            let (sine, cosine) = (time * std::f64::consts::TAU).sin_cos();
            let direction = Vec3::new(cosine as f32, sine as f32, 0.0);
            let actual_direction = pose.worlds().get(node).unwrap().transform_vector3(x_axis);
            assert!(
                (actual_direction - direction).length() < 1e-5,
                "time {time}: {actual_direction:?}"
            );
            let render = |scene: &Scene| {
                render_pose_preview_with_textures(scene, &pose, &options, &textures, None).unwrap()
            };
            scene[mesh].primitives[0].tangents = None;
            let derived = render(&scene);
            assert_eq!(derived.report.coverage.fallback_tangent_triangles, 2);
            let raw_top_left =
                (origin == UvOrigin::TopLeft).then_some((TangentBasis::MikkTSpace(0), 1.0));
            for (basis, sign) in [
                (TangentBasis::MikkTSpace(0), -1.0),
                (TangentBasis::SignInW, -1.0),
            ]
            .into_iter()
            .chain(raw_top_left)
            {
                scene[mesh].primitives[0].tangents = Some(TangentAttribute::new(
                    AttributeDomain::Corner,
                    [[1.0, 0.0, 0.0, sign]; 3]
                        .into_iter()
                        .chain([[1.0, 0.0, 0.0, -sign]; 3])
                        .collect(),
                    basis,
                ));
                let authored = render(&scene);
                assert_eq!(authored.report.coverage.fallback_tangent_triangles, 0);
                let different = authored
                    .image
                    .rgba
                    .iter()
                    .zip(&derived.image.rgba)
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(different, 0, "{origin:?} at {time}, {basis:?}, sign {sign}");
            }
            if frame == 0 {
                let left = pixel(&derived, 21, 59);
                let right = pixel(&derived, 65, 55);
                assert!(right[0] > left[0] + 45, "{origin:?}: {right:?} vs {left:?}");
            }
            if origin == UvOrigin::TopLeft {
                assert!(!top_left.contains(&derived.image));
                top_left.push(derived.image);
            } else {
                assert!(
                    derived.image == top_left[frame],
                    "UV origin changed frame {frame}"
                );
            }
        }
    }
}

#[test]
fn shaded_transmission_uses_metallic_from_each_orm_texel() {
    let mut scene = Scene::new();
    let orm = image(&mut scene, "metal_dielectric_orm");
    let mut front = pbr([1.0, 0.0, 0.0, 1.0]);
    front.pbr_metallic_roughness.as_mut().unwrap().metallic = 1.0;
    front.ior = Some(1.5);
    bind(&mut scene, &mut front, TextureRole::MetallicRoughness, orm);
    nearest(&mut scene, &front.bindings[0]);
    bind(&mut scene, &mut front, TextureRole::Occlusion, orm);
    let front = surface(&mut scene, front, quad(1.0));
    let back = surface(&mut scene, unlit([0.0, 0.0, 1.0, 1.0]), quad(0.0));
    scene.add_mesh(LogicalMesh::new(vec![front, back]));
    let mut textures = PreviewTextures::default();
    textures.images.insert(
        orm,
        PreviewTexture::new(2, 1, vec![255, 255, 255, 255, 255, 255, 0, 255]).unwrap(),
    );
    let opaque = shaded(&scene, &textures);
    scene.materials[0].transmission = Some(TransmissionFactors { factor: 1.0 });
    let blue_back = shaded(&scene, &textures);
    assert_eq!(pixel(&blue_back, 25, 48), pixel(&opaque, 25, 48));
    assert!(pixel(&blue_back, 70, 48)[2] >= 249);
    scene.materials[1]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .base_color = [0.0, 1.0, 0.0, 1.0];
    let green_back = shaded(&scene, &textures);
    assert_eq!(pixel(&green_back, 25, 48), pixel(&opaque, 25, 48));
    assert!(pixel(&green_back, 70, 48)[1] >= 249);
    assert!(pixel(&green_back, 70, 48)[2] < 32);
}

#[test]
fn shaded_reports_nonzero_factor_only_diffuse_transmission() {
    let mut scene = Scene::new();
    let primitive = surface(&mut scene, pbr([0.7, 0.7, 0.7, 1.0]), quad(0.0));
    scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let textures = PreviewTextures::default();
    scene.materials[0].diffuse_transmission = Some(DiffuseTransmissionFactors::default());
    let inactive = shaded(&scene, &textures);
    assert_eq!(inactive.report.coverage.approximated_material_triangles, 0);
    scene.materials[0].diffuse_transmission = Some(DiffuseTransmissionFactors::new(0.55, [1.0; 3]));
    let active = shaded(&scene, &textures);
    assert!(active.image == inactive.image);
    assert_eq!(active.report.coverage.approximated_material_triangles, 2);
}

#[test]
fn shaded_counts_fragment_tangent_fallback_once_across_views() {
    let mut scene = Scene::new();
    scene.space.uv_origin = Some(UvOrigin::BottomLeft);
    let normal = image(&mut scene, "fragment_fallback_normal");
    let mut material = pbr([0.7, 0.7, 0.7, 1.0]);
    bind(&mut scene, &mut material, TextureRole::Normal, normal);
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[-1.0, -1.0, 1.0], [1.0, -1.0, -1.0], [0.0, 1.0, 0.0]].into(),
    );
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Corner,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]]),
    ));
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Corner,
        vec![[1.0, 0.0, 1.0]; 3],
    ));
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Corner,
        vec![
            [1.0, 0.0, -1.0, 1.0],
            [1.0, 0.0, -1.0, 1.0],
            [-1.0, 0.0, 1.0, 1.0],
        ],
        TangentBasis::MikkTSpace(0),
    ));
    let primitive = surface(&mut scene, material, primitive);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let mut textures = PreviewTextures::default();
    decoded(&mut textures, normal, [255, 128, 196, 255]);
    let options = config(PreviewMode::Shaded)
        .with_layout(PreviewLayout::Quad)
        .with_width(195)
        .with_height(195);
    let render = |scene: &Scene| {
        render_scene_preview_with_textures(scene, &options, &textures, None).unwrap()
    };
    let mixed = render(&scene);
    scene[mesh].primitives[0].tangents = None;
    let derived = render(&scene);
    for view in &mixed.report.panels[..2] {
        assert!(view.covered_pixels > 1_000);
        let x = (view.x + view.width / 2) as usize;
        let y = (view.y + view.height / 2) as usize;
        // The two lower corners together have weight 0.5 on this row, canceling the upper tangent.
        for x in x - 2..=x + 2 {
            assert_eq!(pixel(&mixed, x, y), pixel(&derived, x, y));
        }
        assert_ne!(pixel(&mixed, x, y - 5), pixel(&derived, x, y - 5));
    }
    assert_eq!(derived.report.coverage.fallback_tangent_triangles, 1);
    assert_eq!(mixed.report.coverage.fallback_tangent_triangles, 1);
}
