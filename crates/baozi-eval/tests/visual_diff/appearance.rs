use baozi_core::{
    AlphaMode, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, CancellationToken, ColorChannel, ColorInterpretation, Image,
    ImageData, ImageId, Material, PbrMetallicRoughness, Sampler, Scene, TexcoordChannel,
    TexcoordValues, TexelFilter, Texture, TextureBinding, TextureBlendOp, TextureRole,
};
use baozi_eval::preview::{
    ComparisonPanelCapture, PreviewTexture, PreviewTextures, PreviewView, VisualDiffConfig,
    VisualDiffFailure, VisualDiffMode, VisualDiffVerdict, capture_pose_comparison_with_textures,
    capture_scene_comparison_with_textures, compare_pose_visuals_with_textures,
    compare_scene_visuals_with_textures,
};
use baozi_eval::{EvalError, SceneEvaluator, ScenePose};

use crate::{compare, config, quad, unplaced};

fn material(base_color: [f32; 4]) -> Material {
    Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color,
        ..Default::default()
    })
}

fn textured_quad() -> (Scene, ImageId) {
    let mut scene = unplaced(vec![quad(0.0)]);
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "base_color.png".into(),
        media_type: None,
    }));
    let mut sampler = Sampler::default();
    sampler.magnification = TexelFilter::Nearest;
    let mut texture = Texture::new(image);
    texture.sampler = Some(scene.add_sampler(sampler));
    let texture = scene.add_texture(texture);
    let mut paint = material([1.0; 4]);
    paint
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let paint = scene.add_material(paint);
    let quad = &mut scene.meshes[0].primitives[0];
    quad.material = Some(paint);
    quad.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 0.5], [1.0, 0.5], [1.0, 0.5], [0.0, 0.5]]),
    ));
    (scene, image)
}

fn decoded(image: ImageId, width: u32, height: u32, bytes: Vec<u8>) -> PreviewTextures {
    let mut textures = PreviewTextures::default();
    textures
        .images
        .insert(image, PreviewTexture::new(width, height, bytes).unwrap());
    textures
}

fn capture(
    scene: &Scene,
    textures: &PreviewTextures,
    cfg: &VisualDiffConfig,
) -> ComparisonPanelCapture {
    capture_scene_comparison_with_textures(scene, cfg, textures, &CancellationToken::new())
        .unwrap()
        .remove(0)
}

#[test]
fn unlit_albedo_multiplies_linear_inputs_and_opaque_ignores_alpha() {
    let (mut scene, image) = textured_quad();
    scene.materials[0]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .base_color = [0.5, 0.25, 1.0, 0.1];
    scene.meshes[0].primitives[0].colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::LinearColor,
        vec![[0.5, 1.0, 0.25, 0.1]; 4],
    ));
    let textures = decoded(image, 1, 1, vec![128, 128, 128, 0]);
    let panel = capture(&scene, &textures, &config(PreviewView::Front, 64));
    let surface = &panel.surface;
    assert_eq!(panel.coverage.uncomparable_appearance_faces, 0);
    assert!(surface.surface_mask.contains(&0));
    assert!(surface.surface_mask.contains(&1));
    // 0.25 times linearized sRGB8 128 encodes as sRGB8 66.
    for (&mask, (&rgba, &depth)) in surface
        .surface_mask
        .iter()
        .zip(surface.rgba.iter().zip(&surface.depth_m))
    {
        if mask == 0 {
            assert_eq!(rgba, surface.rgba[0]);
            assert_eq!(depth, f32::INFINITY);
        } else {
            assert_eq!(rgba, [66, 66, 66, 255]);
            assert_eq!(depth, 0.0);
        }
    }
}

#[test]
fn alpha_cutouts_reveal_the_surface_behind_them() {
    let (mut scene, image) = textured_quad();
    scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
    let mut behind = quad(-0.5);
    behind.material = Some(scene.add_material(material([0.0, 0.0, 1.0, 1.0])));
    scene.meshes[0].primitives.push(behind);
    let textures = decoded(image, 2, 1, vec![255, 0, 0, 0, 255, 0, 0, 255]);
    let panel = capture(&scene, &textures, &config(PreviewView::Front, 64));
    let surface = &panel.surface;
    let (left, right) = (32 * 64 + 20, 32 * 64 + 44);
    assert_eq!(surface.rgba[left], [0, 0, 255, 255]);
    assert_eq!(surface.rgba[right], [255, 0, 0, 255]);
    assert_eq!(surface.depth_m[left], 0.25);
    assert_eq!(surface.depth_m[right], -0.25);
    assert_eq!(panel.coverage.rendered_faces, 4);
    assert_eq!(panel.coverage.uncomparable_appearance_faces, 0);
}

#[test]
fn unavailable_texture_uvs_and_blend_cannot_establish_an_albedo_match() {
    let (mut scene, image) = textured_quad();
    let cfg = config(PreviewView::Front, 32);
    let cancel = CancellationToken::new();
    let mut missing = PreviewTextures::default();
    missing.unsupported_images.insert(image);
    let valid = decoded(image, 1, 1, vec![255; 4]);
    let result =
        compare_scene_visuals_with_textures(&scene, &scene, &cfg, &missing, &valid, &cancel)
            .unwrap();
    assert_eq!(result.verdict, VisualDiffVerdict::Inconclusive);
    assert_eq!(result.left_coverage.missing_texture_faces, 2);
    assert_eq!(result.right_coverage.missing_texture_faces, 0);
    assert_eq!(
        result.failure_reasons,
        [VisualDiffFailure::UncomparableAppearance]
    );

    scene.materials[0].bindings[0].uv_set = 1;
    let compare_albedo = |scene: &Scene| {
        compare_scene_visuals_with_textures(scene, scene, &cfg, &valid, &valid, &cancel).unwrap()
    };
    let result = compare_albedo(&scene);
    assert_eq!(result.verdict, VisualDiffVerdict::Inconclusive);
    assert!(!result.equal);
    assert_eq!(result.left_coverage.missing_texture_faces, 2);
    assert_eq!(result.left_coverage.uncomparable_appearance_faces, 2);

    scene.materials[0].bindings[0].uv_set = 0;
    scene.materials[0].alpha_mode = AlphaMode::Blend(Default::default());
    let result = compare_albedo(&scene);
    assert_eq!(result.verdict, VisualDiffVerdict::Inconclusive);
    assert_eq!(result.left_coverage.blend_faces, 2);
    assert_eq!(result.left_coverage.missing_texture_faces, 0);
    assert_eq!(result.left_coverage.uncomparable_appearance_faces, 2);

    let mut clay = cfg;
    clay.mode = VisualDiffMode::Clay;
    let geometry = compare(&scene, &scene, &clay);
    assert!(geometry.equal);
    assert_eq!(geometry.left_coverage.uncomparable_appearance_faces, 0);
}

#[test]
fn unsupported_base_color_texture_compositing_is_inconclusive() {
    let (scene, image) = textured_quad();
    let cfg = config(PreviewView::Front, 32);
    let textures = decoded(image, 1, 1, vec![255; 4]);
    let cancel = CancellationToken::new();
    let mut additive = scene.clone();
    additive.materials[0].bindings[0].blend_op = TextureBlendOp::Add;
    let mut layered = scene.clone();
    let mut second = layered.materials[0].bindings[0];
    second.role = TextureRole::Diffuse;
    layered.materials[0].bindings.push(second);
    for unsupported in [additive, layered] {
        let result = compare_scene_visuals_with_textures(
            &scene,
            &unsupported,
            &cfg,
            &textures,
            &textures,
            &cancel,
        )
        .unwrap();
        assert_eq!(result.verdict, VisualDiffVerdict::Inconclusive);
        assert_eq!(result.left_coverage.uncomparable_appearance_faces, 0);
        assert_eq!(result.right_coverage.uncomparable_appearance_faces, 2);
        assert_eq!(result.right_coverage.missing_texture_faces, 0);
        assert_eq!(
            result.failure_reasons,
            [VisualDiffFailure::UncomparableAppearance]
        );
    }
}

fn channel(path: &str, times: Vec<f64>, values: AnimationValues) -> AnimationChannel {
    AnimationChannel::new(
        AnimationTarget::Pointer(path.into()),
        AnimationInterpolation::Step,
        times,
        values,
    )
}

#[test]
fn sampled_pose_applies_base_color_factor_without_resampling_geometry() {
    let mut scene = unplaced(vec![quad(0.0)]);
    let red = [1.0, 0.0, 0.0, 1.0];
    let blue = [0.0, 0.0, 1.0, 1.0];
    scene.meshes[0].primitives[0].material = Some(scene.add_material(material(red)));
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![channel(
            "/materials/0/pbrMetallicRoughness/baseColorFactor",
            vec![0.0, 1.0],
            AnimationValues::Vec4(vec![red, blue]),
        )],
    ));
    let sample = |seconds| {
        let mut pose = ScenePose::default();
        SceneEvaluator::new()
            .evaluate_clip(&scene, clip, seconds, &mut pose)
            .unwrap();
        pose
    };
    let (left, right) = (sample(0.0), sample(1.0));
    let empty = PreviewTextures::default();
    let cfg = config(PreviewView::Front, 32);
    let cancel = CancellationToken::new();
    let result = compare_pose_visuals_with_textures(
        (&scene, &left),
        (&scene, &right),
        &cfg,
        &empty,
        &empty,
        &cancel,
    )
    .unwrap();
    assert_eq!(result.verdict, VisualDiffVerdict::Different);
    assert!(
        result
            .failure_reasons
            .contains(&VisualDiffFailure::DeltaEP99(PreviewView::Front))
    );
    assert_eq!(result.panels[0].depth_delta_max_m, Some(0.0));
    assert_eq!(result.panels[0].silhouette_iou, 1.0);
    assert_eq!(
        result.left_coverage.visible_bounds_m,
        result.right_coverage.visible_bounds_m
    );
}

#[test]
fn sampled_pose_applies_base_color_uv_offset_and_alpha_cutoff() {
    let (mut scene, image) = textured_quad();
    scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.3 };
    scene.meshes[0].primitives[0].texcoords[0].values = TexcoordValues::Vec2(vec![[0.1, 0.5]; 4]);
    let clip = scene.add_animation(AnimationClip::new(1.0, vec![
        channel(
            "/materials/0/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform/offset",
            vec![0.0, 0.5], AnimationValues::Vec2(vec![[0.0, 0.0], [0.5, 0.0]]),
        ),
        channel("/materials/0/alphaCutoff", vec![0.0, 1.0], AnimationValues::Scalar(vec![0.3, 0.75])),
    ]));
    let cfg = config(PreviewView::Front, 32);
    let textures = decoded(image, 2, 1, vec![255, 0, 0, 128, 0, 255, 0, 153]);
    let cancel = CancellationToken::new();
    let sampled = |time| {
        let mut pose = ScenePose::default();
        SceneEvaluator::new()
            .evaluate_clip(&scene, clip, time, &mut pose)
            .unwrap();
        capture_pose_comparison_with_textures(&scene, &pose, &cfg, &textures, &cancel).unwrap()
    };
    let center = 16 * 32 + 16;
    assert_eq!(sampled(0.0)[0].surface.rgba[center], [255, 0, 0, 255]);
    assert_eq!(sampled(0.5)[0].surface.rgba[center], [0, 255, 0, 255]);
    let masked = sampled(1.0);
    assert_eq!(masked[0].surface.surface_mask[center], 0);
    assert_eq!(masked[0].coverage.uncomparable_appearance_faces, 0);
    assert_eq!(masked[0].coverage.rendered_faces, 2);
    let result = baozi_eval::preview::compare_captures(&masked, &masked, &cfg, &cancel).unwrap();
    assert_eq!(result.verdict, VisualDiffVerdict::Inconclusive);
    assert_eq!(
        result.failure_reasons,
        [VisualDiffFailure::InconclusiveCoverage]
    );
}

#[test]
fn memory_budget_charges_both_sets_of_decoded_textures_together() {
    let (scene, image) = textured_quad();
    let left = decoded(image, 128, 128, vec![255; 128 * 128 * 4]);
    let right = left.clone();
    let mut cfg = config(PreviewView::Front, 16);
    cfg.budget = cfg.budget.with_max_memory_bytes(100_000);
    let cancel = CancellationToken::new();
    for textures in [&left, &right] {
        let panel = capture(&scene, textures, &cfg);
        assert_eq!(panel.coverage.missing_texture_faces, 0);
    }
    let result = compare_scene_visuals_with_textures(&scene, &scene, &cfg, &left, &right, &cancel);
    assert!(matches!(
        result,
        Err(EvalError::LimitExceeded("visual comparison memory_bytes"))
    ));
}
