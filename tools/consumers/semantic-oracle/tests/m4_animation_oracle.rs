#![forbid(unsafe_code)]

use std::f64::consts::{FRAC_PI_3, TAU};

use baozi::image_codec::{DecodeLimits, DecodedImage, decode_image_rgba8};
use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::texture::{HeightSourceDef, TextureDef};
use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
use baozi::{CancellationToken, ExportMode, Exporter, ImportMode, Importer, Scene};
use baozi_core::{
    AnimationExtrapolation, AnimationTarget, Image, ImageData, MeshInstanceId, TextureRole,
};
use baozi_eval::preview::{
    PreviewLayout, PreviewTexture, PreviewTextures, VisualDiffConfig, VisualDiffMode,
    VisualDiffVerdict, compare_pose_visuals_with_textures,
};
use baozi_eval::{ClipSelector, EvaluatedPrimitive, SceneEvaluator, ScenePose, resolve_clip};
use semantic_oracle::generators::model_recipe::{M4Profile, m4_scene};

const FRAMES: [f64; 4] = [0.0, 0.25, 0.5, 0.75];
const CLIP: &str = "Showcase";
const BLADE_TIP: [f64; 3] = [1.0, 0.25, 0.25];

#[test]
fn strict_and_full_poses_match_glb_and_usdz_in_both_spin_directions() {
    let evaluator = SceneEvaluator::new();
    let cancel = CancellationToken::new();
    for (profile, mode) in [
        (M4Profile::Universal, ExportMode::Strict),
        (M4Profile::Full, ExportMode::Lenient),
    ] {
        for direction in [1.0, -1.0] {
            let source = m4_scene(profile, direction * 360.0);
            let glb = roundtrip(&source, "showcase.glb", mode);
            let usdz = roundtrip(&source, "showcase.usdz", mode);
            let scenes = [&source, &glb, &usdz];
            let named = ClipSelector::Name(CLIP.into());
            let clips = [
                resolve_clip(&source, &named).unwrap().unwrap(),
                resolve_clip(&glb, &named).unwrap().unwrap(),
                resolve_clip(&usdz, &ClipSelector::Index(0))
                    .unwrap()
                    .unwrap(),
            ];
            for (scene, clip) in scenes.into_iter().zip(clips) {
                assert_eq!(scene.animations.len(), 1);
                assert_eq!(scene[clip].duration, 1.0);
            }
            assert_f32_rotor_grid(&source);
            assert_f32_rotor_grid(&glb);
            for time in FRAMES {
                let context = format!("{profile:?}, {direction:+} revolution, {time}s");
                let [authored, glb_pose, usd_pose] = std::array::from_fn(|index| {
                    let mut pose = ScenePose::default();
                    evaluator
                        .evaluate_clip(scenes[index], clips[index], time, &mut pose)
                        .unwrap();
                    assert_world_vertices(scenes[index], &pose, profile, direction, time);
                    pose
                });
                let source_textures = decode_albedo(&source, &authored, &cancel);
                for (label, imported, pose) in
                    [("GLB", &glb, &glb_pose), ("USDZ", &usdz, &usd_pose)]
                {
                    let textures = decode_albedo(imported, pose, &cancel);
                    for mode in [VisualDiffMode::Albedo, VisualDiffMode::Normals] {
                        let mut config = VisualDiffConfig::default();
                        config.mode = mode;
                        config.layout = PreviewLayout::Quad;
                        config.width = 192;
                        config.height = 192;
                        let diff = compare_pose_visuals_with_textures(
                            (&source, &authored),
                            (imported, pose),
                            &config,
                            &source_textures,
                            &textures,
                            &cancel,
                        )
                        .unwrap();
                        assert_eq!(
                            diff.verdict,
                            VisualDiffVerdict::Match,
                            "{context}, {label} {mode:?}: {diff:?}"
                        );
                        assert!(
                            diff.panels.iter().all(|panel| panel.interior_pixels > 0),
                            "{context}, {label} {mode:?}: comparison must sample every view"
                        );
                    }
                }
            }
        }
    }
}

fn assert_f32_rotor_grid(scene: &Scene) {
    let rotor = scene
        .nodes_iter()
        .find_map(|(id, node)| (node.name.as_deref() == Some("Rotor")).then_some(id))
        .unwrap();
    let clip = &scene.animations[0];
    let channel = clip
        .channels
        .iter()
        .find(|channel| channel.target == AnimationTarget::NodeRotation(rotor))
        .expect("rotor quaternion channel");
    assert_eq!(
        channel.timestamps,
        (0..=8)
            .map(|step| f64::from(step) / 8.0)
            .collect::<Vec<_>>()
    );
    assert!(clip.channels.iter().all(|channel| {
        channel.extrapolation == AnimationExtrapolation::Clamp
            && channel
                .timestamps
                .iter()
                .all(|&time| f64::from(time as f32) == time)
    }));
}

fn assert_world_vertices(
    scene: &Scene,
    pose: &ScenePose,
    profile: M4Profile,
    direction: f64,
    time: f64,
) {
    let spin = direction * TAU * time;
    let [blade_x, blade_y, blade_z] = rotate_z([2.0, 0.25, 0.25], spin);
    assert_vertex(
        scene,
        pose,
        "Blade",
        BLADE_TIP,
        [blade_x, blade_y, blade_z + 2.0],
        false,
    );

    let quarter_scale = if time == 0.25 || time == 0.75 {
        1.25
    } else {
        1.0
    };
    let elbow = if profile == M4Profile::Full {
        FRAC_PI_3 * (TAU * time).sin()
    } else {
        0.0
    };
    let [tip_x, tip_y, tip_z] = rotate_z([0.75, 0.25, 0.25].map(|v| quarter_scale * v), elbow);
    let tip = [
        -3.0 + (1.0 + 0.25 + tip_x) * 0.5,
        (0.25 + tip_y) * 0.5,
        (0.25 + tip_z) * 0.5,
    ];
    assert_vertex(scene, pose, "Sleeve", BLADE_TIP, tip, true);
    assert_vertex(
        scene,
        pose,
        "Sleeve",
        [-1.0, -0.25, 0.25],
        [-4.0, -0.25, 0.25],
        true,
    );

    if profile == M4Profile::Full {
        let (sin, cos) = (TAU * time / 4.0).sin_cos();
        assert_vertex(
            scene,
            pose,
            "Beacon",
            [0.25; 3],
            [2.25 + cos, 0.25, 0.25 - sin],
            false,
        );
    }
}

fn rotate_z([x, y, z]: [f64; 3], angle: f64) -> [f64; 3] {
    let (sin, cos) = angle.sin_cos();
    [cos * x - sin * y, sin * x + cos * y, z]
}

fn assert_vertex(
    scene: &Scene,
    pose: &ScenePose,
    material: &str,
    local: [f64; 3],
    expected: [f64; 3],
    skinned: bool,
) {
    let base_color = match material {
        "Blade" => [0.125, 0.75, 1.0, 1.0],
        "Sleeve" => [1.0, 0.25, 0.125, 1.0],
        "Beacon" => [0.25, 1.0, 0.25, 1.0],
        _ => panic!("unknown material probe {material}"),
    };
    let mut matches = scene
        .mesh_instances
        .iter()
        .enumerate()
        .flat_map(|(index, instance)| {
            scene[instance.mesh]
                .primitives
                .iter()
                .enumerate()
                .filter_map(move |(primitive_index, primitive)| {
                    let id = primitive.material?;
                    (scene[id].pbr_metallic_roughness?.base_color == base_color).then_some((
                        index,
                        instance,
                        primitive_index,
                        primitive,
                    ))
                })
        });
    let (index, instance, primitive_index, primitive) = matches.next().expect(material);
    assert!(
        matches.next().is_none(),
        "ambiguous material probe {material}"
    );
    assert_eq!(instance.skin.is_some(), skinned, "{material}");
    let mut out = EvaluatedPrimitive::default();
    SceneEvaluator::new()
        .deform_positions_f64_at(
            scene,
            pose,
            MeshInstanceId::try_from(index).unwrap(),
            0,
            primitive_index,
            &mut out,
        )
        .unwrap();
    let mut found = false;
    for (vertex, &actual) in out.positions_f64().iter().enumerate() {
        if primitive.positions.get_f64(vertex) == local {
            found = true;
            assert!(
                actual
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() <= 2e-5),
                "{material} vertex {local:?}: {actual:?} != {expected:?}"
            );
        }
    }
    assert!(found, "missing {material} vertex at {local:?}");
}

fn roundtrip(scene: &Scene, name: &str, mode: ExportMode) -> Scene {
    let (bytes, _) = Exporter::default()
        .with_mode(mode)
        .export_to_bytes(name, scene)
        .unwrap();
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes(name, &bytes)
        .unwrap();
    assert!(
        report.diagnostics.is_empty(),
        "{name}: {:?}",
        report.diagnostics
    );
    report.scene
}

fn decode_albedo(scene: &Scene, pose: &ScenePose, cancel: &CancellationToken) -> PreviewTextures {
    let mut textures = PreviewTextures::default();
    for id in PreviewTextures::required_image_ids(scene, Some(pose), Some(cancel)).unwrap() {
        let image = decode(&scene[id], cancel);
        textures.images.insert(
            id,
            PreviewTexture::new(image.width, image.height, image.bytes.to_vec()).unwrap(),
        );
    }
    assert_eq!(
        textures.images.len(),
        1,
        "albedo uses exactly one embedded image"
    );
    textures
}

fn decode(image: &Image, cancel: &CancellationToken) -> DecodedImage {
    assert!(matches!(&image.data, ImageData::Encoded { media_type, .. }
        if media_type.as_deref() == Some("image/png")));
    decode_image_rgba8(image, DecodeLimits::default(), cancel).unwrap()
}

#[test]
fn procedural_pngs_decode_pixel_exactly_on_both_sides_of_the_stored_block_boundary() {
    const EVEN: [u8; 4] = [137, 188, 255, 128];
    const ODD: [u8; 4] = [255, 0, 0, 255];
    let mut recipe = Recipe::default();
    for (name, height) in [("single", 255), ("split", 256)] {
        recipe.textures.insert(
            name.into(),
            TextureDef::Checker {
                width: 64,
                height,
                color_a: [0.25, 0.5, 1.0, 0.5],
                color_b: [1.0, 0.0, 0.0, 1.0],
                tiles: [2, 2],
            },
        );
    }
    recipe.textures.insert(
        "normal".into(),
        TextureDef::NormalMap {
            width: 1,
            height: 4,
            height_source: HeightSourceDef::Sine { cycles: [0, 1] },
            strength: 0.5,
        },
    );
    let scene = compile_recipe(
        &recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene;
    let cancel = CancellationToken::new();
    assert_eq!(scene.images.len(), 3);
    for image in &scene.images {
        let decoded = decode(image, &cancel);
        let (width, height, expected) = match image.name.as_deref().unwrap() {
            "normal" => (
                1,
                4,
                vec![
                    128, 170, 248, 255, 128, 85, 248, 255, 128, 85, 248, 255, 128, 170, 248, 255,
                ],
            ),
            name => {
                let height = match name {
                    "single" => 255,
                    "split" => 256,
                    _ => panic!("unexpected PNG {name}"),
                };
                let expected = (0..height)
                    .flat_map(|row| {
                        (0..64).flat_map(move |column| {
                            if (column >= 32) == (2 * row + 1 >= height) {
                                EVEN
                            } else {
                                ODD
                            }
                        })
                    })
                    .collect();
                (64, height, expected)
            }
        };
        assert_eq!((decoded.width, decoded.height), (width, height));
        assert_eq!(decoded.bytes.as_ref(), expected);
        let mut truncated = image.clone();
        let ImageData::Encoded { bytes, .. } = &mut truncated.data else {
            unreachable!()
        };
        *bytes = bytes[..bytes.len() / 2].to_vec().into();
        assert!(decode_image_rgba8(&truncated, DecodeLimits::default(), &cancel).is_err());
    }
}

#[test]
fn packed_orm_remains_pixel_exact_through_both_delivery_formats() {
    for scene in [
        m4_scene(M4Profile::Universal, 360.0),
        roundtrip(
            &m4_scene(M4Profile::Universal, 360.0),
            "strict.glb",
            ExportMode::Strict,
        ),
        roundtrip(
            &m4_scene(M4Profile::Universal, 360.0),
            "strict.usdz",
            ExportMode::Strict,
        ),
    ] {
        let material = scene
            .materials
            .iter()
            .find(|mat| mat.binding(TextureRole::MetallicRoughness).is_some())
            .unwrap();
        let mr = scene[material
            .binding(TextureRole::MetallicRoughness)
            .unwrap()
            .texture]
            .image;
        let ao = scene[material.binding(TextureRole::Occlusion).unwrap().texture].image;
        assert_eq!(mr, ao);
        let image = decode(&scene[mr], &CancellationToken::new());
        assert_eq!((image.width, image.height), (1, 1));
        assert_eq!(image.bytes.as_ref(), &[51, 102, 204, 255]);
    }
}
