#![forbid(unsafe_code)]

#[allow(dead_code)]
mod common;

use baozi::eval::preview::{
    ComparisonPanelCapture, PreviewLayout, PreviewTexture, PreviewTextures, PreviewView,
    VisualDiffConfig, VisualDiffFailure, VisualDiffOutput, VisualDiffVerdict,
    capture_scene_comparison_with_textures, compare_captures,
};
use baozi::scene::{
    AlphaMode, AttributeDomain, AuthoredTransform, ColorChannel, ColorInterpretation, Image,
    ImageData, LogicalMesh, Material, MipmapFilter, Node, PbrMetallicRoughness, PixelFormat,
    Primitive, Sampler, Scene, SceneSpace, TexcoordChannel, TexcoordValues, TexelFilter, Texture,
    TextureAddressMode, TextureBinding, TextureChannel, TextureChannelSwizzle, TextureRole,
    TopologyKind,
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

    scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.3 };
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
            let camera = ExplicitOrthoCamera::from_visual_frustum(panel.frustum).unwrap();
            let frame = common::renderer()
                .render_with_mode(
                    scene,
                    None,
                    0.0,
                    RenderSettings {
                        width: panel.surface.width,
                        height: panel.surface.height,
                        camera: CameraInput::ExplicitOrtho(camera),
                    },
                    RenderMode::UnlitAlbedo,
                )
                .unwrap();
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

    let material = |base_color| MaterialDef {
        base_color,
        ..Default::default()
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
