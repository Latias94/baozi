#![forbid(unsafe_code)]

#[allow(dead_code)]
mod common;

use baozi::eval::preview::{
    ComparisonPanelCapture, PreviewLayout, PreviewTexture, PreviewTextures, PreviewView,
    VisualDiffConfig, VisualDiffFailure, VisualDiffOutput, VisualDiffVerdict,
    capture_pose_comparison_with_textures, capture_scene_comparison_with_textures,
    compare_captures, compare_scene_visuals_with_textures,
};
use baozi::eval::{SceneEvaluator, ScenePose};
use baozi::scene::{
    AlphaMode, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, ColorChannel, ColorInterpretation, Image,
    ImageData, LogicalMesh, Material, MipmapFilter, Node, PbrMetallicRoughness, PixelFormat,
    Primitive, Sampler, Scene, SceneSpace, ShadingModel, TexcoordChannel, TexcoordValues,
    TexelFilter, Texture, TextureAddressMode, TextureBinding, TextureBlendOp, TextureChannel,
    TextureChannelSwizzle, TextureRole, TopologyKind,
};
use baozi::{CancellationToken, Quat, Vec3};
use baozi_asset_consumer::prepare_for_render;
use baozi_render_wgpu::{CameraInput, ExplicitOrthoCamera, RenderMode, RenderSettings};
use glam::Vec3 as FaceAxis;

const TEXELS: [u8; 16] = [
    230, 32, 48, 255, 24, 208, 64, 41, 49, 70, 232, 255, 199, 150, 40, 255,
];

#[test]
fn asymmetric_textured_cube_preserves_all_four_corners_at_a_wide_origin() {
    let (scene, textures) = textured_cube();
    let config = config(PreviewLayout::Quad);
    let cpu = cpu_capture(&scene, &textures, &config);
    assert_eq!(
        cpu[0].frustum.origin_m,
        cube_origin().to_array().map(f64::from)
    );
    let gpu = gpu_capture("textured cube", &scene, &cpu);
    let front = &gpu[0].surface;
    let (left, right) = (front.width / 3, front.width * 2 / 3);
    let (top, bottom) = (front.height / 3, front.height * 2 / 3);
    for ((x, y), dominant) in [((left, top), 0), ((right, top), 1), ((left, bottom), 2)] {
        let index = (y * front.width + x) as usize;
        let pixel = front.rgba[index];
        assert_eq!(front.surface_mask[index], 1);
        assert!((0..3).all(|lane| lane == dominant || pixel[lane] < pixel[dominant]));
    }
    let yellow = front.rgba[(bottom * front.width + right) as usize];
    assert!(
        yellow[0] > yellow[1] && yellow[1] > 2 * yellow[2],
        "{yellow:?}"
    );
    assert_match(&compare("textured cube", &cpu, &gpu, &config));
}

#[test]
fn a_meter_of_child_translation_is_visible_to_both_rasterizers_at_a_wide_origin() {
    let mut left = triangle(AlphaMode::Opaque);
    let child = left.roots.pop().unwrap();
    let translate = |x| AuthoredTransform::Trs {
        translation: Vec3::new(x, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let mut parent = Node::new();
    parent.transform = translate(2.0_f32.powi(36));
    let parent = left.add_root_node(parent);
    left[parent].children.push(child);
    left[child].parent = Some(parent);
    left[child].transform = translate(0.0);
    left.materials[0].double_sided = true;
    let mut right = left.clone();
    right[child].transform = translate(1.0);
    let cfg = config(PreviewLayout::Single(PreviewView::Front));
    let textures = PreviewTextures::default();
    let cpu = compare_scene_visuals_with_textures(
        &left,
        &right,
        &cfg,
        &textures,
        &textures,
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(cpu.verdict, VisualDiffVerdict::Different);
    assert!(cpu.panels[0].silhouette_iou < 0.7);

    let mut left_panel = cpu_capture(&left, &textures, &cfg);
    let mut right_panel = cpu_capture(&right, &textures, &cfg);
    left_panel[0].frustum = cpu.panels[0].left_frustum;
    right_panel[0].frustum = cpu.panels[0].right_frustum;
    let left = gpu_capture("wide parent rest", &left, &left_panel);
    let right = gpu_capture("wide parent shifted", &right, &right_panel);
    let gpu = compare("wide parent child translation", &left, &right, &cfg);
    assert_eq!(gpu.verdict, VisualDiffVerdict::Different);
    assert!((cpu.panels[0].silhouette_iou - gpu.panels[0].silhouette_iou).abs() < 0.01);
}

#[test]
fn far_surface_survives_the_gpu_depth_clear_with_a_wide_depth_span() {
    let primitive = |x: f32, z: f32| {
        Primitive::new(
            TopologyKind::Triangles,
            vec![[x - 0.4, -0.6, z], [x + 0.4, -0.6, z], [x, 0.6, z]].into(),
        )
    };
    let mut scene = scene_with(primitive(-0.6, -1024.0), AuthoredTransform::default());
    let mut near = primitive(0.6, 1024.0);
    near.material = scene.meshes[0].primitives[0].material;
    scene.meshes[0].primitives.push(near);
    prepare_for_render(&mut scene).unwrap();
    let cfg = config(PreviewLayout::Single(PreviewView::Front));
    let cpu = cpu_capture(&scene, &PreviewTextures::default(), &cfg);
    let frame = render_panel(&scene, &cpu[0], None, RenderMode::UnlitAlbedo).unwrap();
    let row = frame.height * 2 / 3 * frame.width;
    let far = (row + frame.width / 4) as usize;
    assert_eq!(cpu[0].surface.depth_m[far], 1024.0);
    assert_ne!(frame.draw_ids[far], 0);
    let gpu = frame
        .into_comparison_capture(cpu[0].coverage.clone())
        .unwrap();
    assert_match(&compare("near and far surfaces", &cpu, &[gpu], &cfg));
}

#[test]
fn mirrored_single_sided_triangle_preserves_corrected_winding() {
    let mut scene = triangle(AlphaMode::Opaque);
    let front_config = config(PreviewLayout::Single(PreviewView::Front));
    let cpu = cpu_capture(&scene, &PreviewTextures::default(), &front_config);
    assert_eq!(cpu[0].coverage.reflected_faces, 1);
    let gpu = gpu_capture("mirrored triangle", &scene, &cpu);
    assert_match(&compare("mirrored triangle", &cpu, &gpu, &front_config));

    let back_config = config(PreviewLayout::Single(PreviewView::Back));
    let cpu = cpu_capture(&scene, &PreviewTextures::default(), &back_config);
    let gpu = gpu_capture("culled back of mirrored triangle", &scene, &cpu);
    assert!(gpu[0].surface.surface_mask.iter().all(|&mask| mask == 0));
    scene.materials[0].double_sided = true;
    let gpu = gpu_capture("two-sided back of mirrored triangle", &scene, &cpu);
    assert!(gpu[0].surface.surface_mask.contains(&2));
    assert_match(&compare("mirrored triangle back", &cpu, &gpu, &back_config));
}

#[test]
fn albedo_masks_use_the_product_of_factor_vertex_and_texture_alpha() {
    const SAMPLE: [u8; 4] = [128, 202, 76, 215];
    let mut scene = triangle(AlphaMode::Mask { cutoff: 0.2 });
    let texture = add_texture(&mut scene, 1, 1, &SAMPLE, TexelFilter::Nearest);
    let mut binding = TextureBinding::new(TextureRole::BaseColor, texture);
    binding.swizzle = TextureChannelSwizzle::Four([
        TextureChannel::Alpha,
        TextureChannel::Green,
        TextureChannel::Blue,
        TextureChannel::Red,
    ]);
    scene.materials[0].bindings.push(binding);
    let textures = preview_textures(1, 1, &SAMPLE);
    let config = config(PreviewLayout::Single(PreviewView::Front));
    let cpu = cpu_capture(&scene, &textures, &config);
    let gpu = gpu_capture("alpha mask accepted", &scene, &cpu);
    assert_match(&compare("alpha mask accepted", &cpu, &gpu, &config));

    scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.24 };
    let rejected = cpu_capture(&scene, &textures, &config);
    let gpu = gpu_capture("alpha mask discarded", &scene, &rejected);
    assert!(
        rejected[0]
            .surface
            .surface_mask
            .iter()
            .all(|&mask| mask == 0)
            && gpu[0].surface.surface_mask.iter().all(|&mask| mask == 0)
    );
}

#[test]
fn unsupported_base_color_compositing_is_rejected_in_both_gpu_modes() {
    let mut scene = triangle(AlphaMode::Opaque);
    let texture = add_texture(&mut scene, 1, 1, &[255; 4], TexelFilter::Nearest);
    let binding = TextureBinding::new(TextureRole::BaseColor, texture);
    scene.materials[0].bindings.push(binding);
    let mut additive = scene.clone();
    additive.materials[0].bindings[0].blend_op = TextureBlendOp::Add;
    let mut diffuse = binding;
    diffuse.role = TextureRole::Diffuse;
    scene.materials[0].bindings.push(diffuse);
    let cfg = config(PreviewLayout::Single(PreviewView::Front));
    for unsupported in [additive, scene] {
        let cpu = cpu_capture(&unsupported, &preview_textures(1, 1, &[255; 4]), &cfg);
        for mode in [RenderMode::Shaded, RenderMode::UnlitAlbedo] {
            let error = render_panel(&unsupported, &cpu[0], None, mode).unwrap_err();
            assert!(
                error.to_string().contains("unsupported texture layering"),
                "{error}"
            );
        }
    }
}

#[test]
fn swizzled_srgb_mask_coverage_matches_shaded_and_diagnostic_rendering() {
    let mut scene = triangle(AlphaMode::Mask { cutoff: 0.3 });
    scene.materials[0].shading_model = ShadingModel::Unlit;
    scene.materials[0]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .base_color = [1.0; 4];
    scene.meshes[0].primitives[0].colors.clear();
    let texel = [128, 202, 76, 215];
    let texture = add_texture(&mut scene, 1, 1, &texel, TexelFilter::Nearest);
    let mut binding = TextureBinding::new(TextureRole::BaseColor, texture);
    binding.swizzle = TextureChannelSwizzle::Four([
        TextureChannel::Alpha,
        TextureChannel::Green,
        TextureChannel::Blue,
        TextureChannel::Red,
    ]);
    scene.materials[0].bindings.push(binding);
    let cfg = config(PreviewLayout::Single(PreviewView::Front));
    let cpu = cpu_capture(&scene, &preview_textures(1, 1, &texel), &cfg);
    let shaded = render_panel(&scene, &cpu[0], None, RenderMode::Shaded).unwrap();
    let diagnostic = render_panel(&scene, &cpu[0], None, RenderMode::UnlitAlbedo).unwrap();
    assert!(diagnostic.draw_ids.iter().any(|&id| id != 0));
    assert_eq!(shaded.draw_ids, diagnostic.draw_ids);
    assert_eq!(shaded.linear_rgba, diagnostic.linear_rgba);
    let gpu = diagnostic
        .into_comparison_capture(cpu[0].coverage.clone())
        .unwrap();
    assert_match(&compare("swizzled alpha coverage", &cpu, &[gpu], &cfg));
}

#[test]
fn animated_base_color_uv_offset_and_cutoff_match_the_cpu_at_the_same_sample() {
    let mut scene = triangle(AlphaMode::Mask { cutoff: 0.3 });
    scene.materials[0]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .base_color = [1.0; 4];
    let primitive = &mut scene.meshes[0].primitives[0];
    primitive.colors.clear();
    primitive.texcoords[0].values = TexcoordValues::Vec2(vec![[0.1, 0.5]; 3]);
    let texels = [255, 0, 0, 128, 0, 255, 0, 153];
    let texture = add_texture(&mut scene, 2, 1, &texels, TexelFilter::Nearest);
    scene.materials[0]
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let channel = |path: &str, times, values| {
        AnimationChannel::new(
            AnimationTarget::Pointer(path.into()),
            AnimationInterpolation::Step,
            times,
            values,
        )
    };
    let clip = scene.add_animation(AnimationClip::new(1.0, vec![
        channel("/materials/0/pbrMetallicRoughness/baseColorFactor", vec![0.0, 0.25], AnimationValues::Vec4(vec![[1.0; 4], [0.25, 1.0, 1.0, 1.0]])),
        channel("/materials/0/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform/offset", vec![0.0, 0.5], AnimationValues::Vec2(vec![[0.0, 0.0], [0.5, 0.0]])),
        channel("/materials/0/alphaCutoff", vec![0.0, 1.0], AnimationValues::Scalar(vec![0.3, 0.75])),
    ]));
    let cfg = config(PreviewLayout::Single(PreviewView::Front));
    let textures = preview_textures(2, 1, &texels);
    let cancel = CancellationToken::new();
    for (time, expected) in [
        (0.0, Some([255, 0, 0, 255])),
        (0.25, Some([137, 0, 0, 255])),
        (0.5, Some([0, 255, 0, 255])),
        (1.0, None),
    ] {
        let mut pose = ScenePose::default();
        SceneEvaluator::new()
            .evaluate_clip(&scene, clip, time, &mut pose)
            .unwrap();
        let cpu =
            capture_pose_comparison_with_textures(&scene, &pose, &cfg, &textures, &cancel).unwrap();
        let frame = render_panel(
            &scene,
            &cpu[0],
            Some((clip.index(), time)),
            RenderMode::UnlitAlbedo,
        )
        .unwrap();
        let gpu = frame
            .into_comparison_capture(cpu[0].coverage.clone())
            .unwrap();
        let center = (cfg.height / 2 * cfg.width + cfg.width / 2) as usize;
        if let Some(color) = expected {
            assert_eq!(cpu[0].surface.rgba[center], color, "{time}");
            assert_eq!(gpu.surface.rgba[center], color, "{time}");
            assert_match(&compare(
                &format!("animated appearance {time}"),
                &cpu,
                &[gpu],
                &cfg,
            ));
        } else {
            assert!(
                cpu[0]
                    .surface
                    .surface_mask
                    .iter()
                    .chain(&gpu.surface.surface_mask)
                    .all(|&mask| mask == 0)
            );
        }
    }
}

#[test]
fn m2_multi_material_solid_matches_in_all_quad_views() {
    let mut scene = m2_solid();
    let quality = baozi::eval::quality::analyze_scene_quality(&scene).unwrap();
    assert!(
        quality.is_watertight && quality.signed_volume > 0.0,
        "{quality:?}"
    );
    prepare_for_render(&mut scene).unwrap();
    let config = config(PreviewLayout::Quad);
    let cpu = cpu_capture(&scene, &PreviewTextures::default(), &config);
    let gpu = gpu_capture("M2 procedural solid", &scene, &cpu);
    assert!(
        gpu.iter()
            .flat_map(|panel| &panel.surface.rgba)
            .any(|&pixel| { pixel[0] > 200 && pixel[1] > 200 && pixel[2] < 100 })
    );
    assert_match(&compare("M2 procedural solid", &cpu, &gpu, &config));
}

#[test]
fn flipped_v_on_the_gpu_fails_the_color_comparison_without_a_silhouette_change() {
    let (mut scene, textures) = textured_cube();
    let config = config(PreviewLayout::Single(PreviewView::Front));
    let cpu = cpu_capture(&scene, &textures, &config);
    let TexcoordValues::Vec2(values) = &mut scene.meshes[0].primitives[0].texcoords[0].values
    else {
        panic!("cube must have textured faces");
    };
    for uv in values {
        uv[1] = 1.0 - uv[1];
    }
    let gpu = gpu_capture("GPU V-flip", &scene, &cpu);
    let report = compare("GPU V-flip", &cpu, &gpu, &config);
    assert_eq!(report.verdict, VisualDiffVerdict::Different);
    assert_eq!(report.panels[0].silhouette_iou, 1.0);
    assert!(
        report
            .failure_reasons
            .contains(&VisualDiffFailure::DeltaEP99(PreviewView::Front)),
        "{:?}",
        report.failure_reasons
    );
}

fn config(layout: PreviewLayout) -> VisualDiffConfig {
    let mut config = VisualDiffConfig::default();
    config.width = 321;
    config.height = 289;
    if matches!(layout, PreviewLayout::Single(_)) {
        config.width = 160;
        config.height = 144;
    }
    config.layout = layout;
    config
}

fn cpu_capture(
    scene: &Scene,
    textures: &PreviewTextures,
    config: &VisualDiffConfig,
) -> Vec<ComparisonPanelCapture> {
    assert_eq!(scene.space, SceneSpace::WGPU);
    capture_scene_comparison_with_textures(scene, config, textures, &CancellationToken::new())
        .unwrap()
}

fn gpu_capture(
    label: &str,
    scene: &Scene,
    cpu: &[ComparisonPanelCapture],
) -> Vec<ComparisonPanelCapture> {
    cpu.iter()
        .map(|panel| {
            let frame = render_panel(scene, panel, None, RenderMode::UnlitAlbedo).unwrap();
            eprintln!(
                "{label} {:?}: {} ({:?})",
                panel.view, frame.adapter.name, frame.adapter.backend
            );
            frame
                .into_comparison_capture(panel.coverage.clone())
                .unwrap()
        })
        .collect()
}

fn render_panel(
    scene: &Scene,
    panel: &ComparisonPanelCapture,
    sample: Option<(usize, f64)>,
    mode: RenderMode,
) -> baozi_render_wgpu::Result<baozi_render_wgpu::RenderedFrame> {
    let camera = ExplicitOrthoCamera::from_visual_frustum(panel.frustum).unwrap();
    common::renderer().render_with_mode(
        scene,
        sample.map(|(clip, _)| clip),
        sample.map_or(0.0, |(_, time)| time),
        RenderSettings {
            width: panel.surface.width,
            height: panel.surface.height,
            camera: CameraInput::ExplicitOrtho(camera),
        },
        mode,
    )
}

fn compare(
    label: &str,
    cpu: &[ComparisonPanelCapture],
    gpu: &[ComparisonPanelCapture],
    config: &VisualDiffConfig,
) -> VisualDiffOutput {
    let export_path = std::env::var_os("BAOZI_PARITY_VISUAL_DIR");
    let mut config = *config;
    config.heatmap = export_path.is_some();
    let report = compare_captures(cpu, gpu, &config, &CancellationToken::new()).unwrap();
    if let (Some(dir), Some(image)) = (export_path, &report.heatmap) {
        image::save_buffer(
            std::path::PathBuf::from(dir).join(format!("{label}.png")),
            &image.rgba,
            image.width,
            image.height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    for panel in &report.panels {
        eprintln!(
            "{label} {:?}: IoU={:.8}, CIEDE2000 ΔE99={:?}, depth p99={:?} m, backface XOR={}",
            panel.view,
            panel.silhouette_iou,
            panel.delta_e_p99,
            panel.depth_delta_p99_m,
            panel.backface_xor_pixels
        );
    }
    report
}

fn assert_match(report: &VisualDiffOutput) {
    assert_eq!(
        report.verdict,
        VisualDiffVerdict::Match,
        "{:?}",
        report.failure_reasons
    );
    for panel in &report.panels {
        assert!(
            panel.interior_pixels > 0 && panel.delta_e_p99.is_some(),
            "{panel:?}"
        );
        assert!(panel.depth_delta_p99_m.is_some());
    }
}

fn textured_cube() -> (Scene, PreviewTextures) {
    let mut primitive = Primitive::new(TopologyKind::Triangles, Vec::<[f32; 3]>::new().into());
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for (right, up) in [
        (FaceAxis::X, FaceAxis::Y),
        (FaceAxis::NEG_X, FaceAxis::Y),
        (FaceAxis::NEG_Z, FaceAxis::Y),
        (FaceAxis::Z, FaceAxis::Y),
        (FaceAxis::X, FaceAxis::NEG_Z),
        (FaceAxis::X, FaceAxis::Z),
    ] {
        let start = positions.len() as u32;
        let face = right.cross(up);
        for (u, v) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            positions.push((face + right * u + up * v).to_array());
            uvs.push([(u + 1.0) * 0.5, (1.0 - v) * 0.5]);
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|corner| start + corner));
    }
    primitive.positions = positions.into();
    primitive.indices = Some(indices);
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(uvs),
    ));
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::LinearColor,
        vec![[0.75, 0.85, 0.92, 0.5]; 24],
    ));
    let mut scene = scene_with(
        primitive,
        AuthoredTransform::Trs {
            translation: cube_origin(),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        },
    );
    let texture = add_texture(&mut scene, 2, 2, &TEXELS, TexelFilter::Nearest);
    scene.materials[0]
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    prepare_for_render(&mut scene).unwrap();
    (scene, preview_textures(2, 2, &TEXELS))
}

fn cube_origin() -> Vec3 {
    Vec3::new(2.0_f32.powi(36), -2.0_f32.powi(34), 2.0_f32.powi(32))
}

fn triangle(alpha_mode: AlphaMode) -> Scene {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[-1.1_f32, -0.9, 0.25], [0.6, -0.5, -0.2], [-0.23, 1.3, 0.4]].into(),
    );
    primitive.indices = Some(vec![0, 1, 2]);
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::SrgbColor,
        vec![[0.8, 0.55, 0.45, 0.5]; 3],
    ));
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 1.0], [1.0, 1.0], [0.2, 0.0]]),
    ));
    let mut scene = scene_with(
        primitive,
        AuthoredTransform::Trs {
            translation: Vec3::new(14.0, -3.0, 5.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::new(-1.0, 1.0, 1.0),
        },
    );
    scene.materials[0].alpha_mode = alpha_mode;
    prepare_for_render(&mut scene).unwrap();
    scene
}

fn scene_with(mut primitive: Primitive, transform: AuthoredTransform) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.8, 0.7, 0.65, 0.9],
        ..Default::default()
    });
    material.emissive = [0.9, 0.0, 0.9];
    primitive.material = Some(scene.add_material(material));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let mut node = Node::new();
    node.transform = transform;
    let node = scene.add_root_node(node);
    scene.add_mesh_instance(node, mesh).unwrap();
    scene
}

fn preview_textures(width: u32, height: u32, bytes: &[u8]) -> PreviewTextures {
    let mut textures = PreviewTextures::default();
    textures.images.insert(
        baozi::scene::ImageId(0),
        PreviewTexture::new(width, height, bytes.to_vec()).unwrap(),
    );
    textures
}

fn add_texture(
    scene: &mut Scene,
    width: u32,
    height: u32,
    bytes: &[u8],
    mag_filter: TexelFilter,
) -> baozi::scene::TextureId {
    let mut sampler = Sampler::default();
    sampler.address_u = TextureAddressMode::ClampToEdge;
    sampler.address_v = TextureAddressMode::ClampToEdge;
    sampler.magnification = mag_filter;
    sampler.minification = TexelFilter::Linear;
    sampler.mipmap = MipmapFilter::Linear;
    let sampler = scene.add_sampler(sampler);
    let image = scene.add_image(Image::new(ImageData::Pixels {
        width,
        height,
        format: PixelFormat::Rgba8,
        bytes: bytes.to_vec().into(),
    }));
    let mut texture = Texture::new(image);
    texture.sampler = Some(sampler);
    scene.add_texture(texture)
}

fn m2_solid() -> Scene {
    use baozi::model::csg::{BooleanOp, CsgControl};
    use baozi::model::external::NoopAssetResolver;
    use baozi::model::material::MaterialDef;
    use baozi::model::ops::{Axis, DeformKind, ShellDirection};
    use baozi::model::profile::Profile2D;
    use baozi::model::recipe::{InstanceNode, NodeDef, TransformDef};
    use baozi::model::selector::{EdgeSelector, FaceSelector, SelectorAssertion};
    use baozi::model::{
        CompileOptions, LoftSection, ModelBudget, Path3D, RecipeBuilder, compile_recipe,
    };

    let material = |base_color| {
        let mut material = MaterialDef::default();
        material.base_color = base_color;
        material
    };
    let paint = |source: &str, material: &str| NodeDef::PaintMaterial {
        source: source.into(),
        selector: FaceSelector::All,
        material: material.into(),
        assertion: SelectorAssertion::default(),
    };
    let translate = |translate| TransformDef {
        translate,
        ..Default::default()
    };
    let moved = |source: &str, offset| NodeDef::Transform {
        source: source.into(),
        transform: translate(offset),
    };
    let boolean = |op, left: &str, right: &str| NodeDef::Boolean {
        op,
        left: left.into(),
        right: right.into(),
        engine: None,
    };
    let mut path = Path3D::polyline(vec![[0.0; 3], [0.0, 2.5, 0.0]], false).unwrap();
    path.up_hint = Some([1.0, 0.0, 0.0]);
    let sections = [0.0, 1.0].map(|height| LoftSection {
        profile: Profile2D::rect(1.5, 1.125).unwrap(),
        transform: translate([0.0, height, 0.0]),
        seam_index: Some(0),
    });
    let recipe = RecipeBuilder::new()
        .material("blue", material([0.0, 0.0, 1.0, 1.0]))
        .material("red", material([1.0, 0.0, 0.0, 1.0]))
        .material("yellow", material([1.0, 1.0, 0.0, 1.0]))
        .sweep("sweep", Profile2D::rect(4.0, 3.0).unwrap(), path, None)
        .shell(
            "shell",
            "sweep",
            0.3125,
            ShellDirection::Inward,
            Some(FaceSelector::Facing {
                dir: [0.0, 1.0, 0.0],
                angle_tol_deg: 1.0,
            }),
            SelectorAssertion::ExactCount(2),
        )
        .define("body", paint("shell", "blue"))
        .loft("loft", sections.to_vec(), false, Some(4))
        .deform(
            "deform",
            "loft",
            DeformKind::Taper {
                axis: Axis::Y,
                scale_start: [1.0; 2],
                scale_end: [0.75, 0.875],
            },
            None,
        )
        .define("painted_foot", paint("deform", "red"))
        .define("foot", moved("painted_foot", [0.375, -0.75, 0.25]))
        .box_part("stock", [1.5, 1.25, 0.75])
        .bevel_edges(
            "bevel",
            "stock",
            EdgeSelector::All,
            0.0625,
            1,
            SelectorAssertion::ExactCount(12),
        )
        .define("painted_cutter", paint("bevel", "yellow"))
        .define("cutter", moved("painted_cutter", [2.0625, 1.75, -0.125]))
        .define("with_foot", boolean(BooleanOp::Union, "body", "foot"))
        .define(
            "tray",
            boolean(BooleanOp::Difference, "with_foot", "cutter"),
        )
        .root(InstanceNode::new("tray"))
        .build()
        .unwrap();
    let compiled = compile_recipe(
        &recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap();
    assert_eq!(compiled.scene.meshes[0].primitives.len(), 3);
    compiled.scene
}
