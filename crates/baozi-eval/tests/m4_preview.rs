use baozi_core::{
    AlphaMode, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, BlendMode, ClearcoatFactors, Image, ImageData, ImageId,
    LogicalMesh, Material, Node, PbrMetallicRoughness, Primitive, Scene, ShadingModel,
    TangentAttribute, TangentBasis, TexcoordChannel, TexcoordValues, Texture, TextureBinding,
    TextureRole, TopologyKind, TransmissionFactors, TypedAttribute, UvOrigin,
};
use baozi_eval::preview::{
    PreviewConfig, PreviewMode, PreviewOutput, PreviewTexture, PreviewTextures, PreviewView,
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
    let mut front = unlit([0.5, 1.0, 0.0, 1.0]);
    front.alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
    front.emissive = [1.0; 3];
    bind(&mut scene, &mut front, TextureRole::BaseColor, color);
    let front = surface(&mut scene, front, quad(1.0));
    let back = surface(&mut scene, unlit([0.0, 0.0, 1.0, 1.0]), quad(0.0));
    scene.add_mesh(LogicalMesh::new(vec![front, back]));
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
fn shaded_uses_corner_normals_and_mirrored_signed_tangents() {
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
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Corner,
        [[1.0, 0.0, 0.0, 1.0]; 3]
            .into_iter()
            .chain([[1.0, 0.0, 0.0, -1.0]; 3])
            .collect(),
        TangentBasis::MikkTSpace(0),
    ));
    let primitive = surface(&mut scene, material, primitive);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let mut textures = PreviewTextures::default();
    decoded(&mut textures, normal, [128, 235, 196, 255]);
    let signed = shaded(&scene, &textures);
    let lower = pixel(&signed, 65, 65);
    let upper = pixel(&signed, 30, 30);
    assert!(lower[0] > upper[0] + 45, "{lower:?} vs {upper:?}");

    scene[mesh].primitives[0].tangents = None;
    let derived = shaded(&scene, &textures);
    assert_eq!(pixel(&derived, 65, 65), pixel(&derived, 30, 30));
    assert_eq!(pixel(&derived, 65, 65), lower);

    scene.materials[0].bindings.clear();
    let flat = shaded(&scene, &textures);
    assert_eq!(pixel(&flat, 65, 65), pixel(&flat, 30, 30));
    scene[mesh].primitives[0].normals.as_mut().unwrap().values[3..].fill([0.0, 0.8, 0.6]);
    let tilted = shaded(&scene, &textures);
    assert_eq!(pixel(&tilted, 65, 65), pixel(&flat, 65, 65));
    assert_ne!(pixel(&tilted, 30, 30), pixel(&flat, 30, 30));
}
