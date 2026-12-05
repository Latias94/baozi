#![forbid(unsafe_code)]

use std::f64::consts::TAU;

use baozi::image_codec::{DecodeLimits, DecodedImage, decode_image_rgba8};
use baozi::model::csg::CsgControl;
use baozi::model::external::NoopAssetResolver;
use baozi::model::texture::{HeightSourceDef, TextureDef};
use baozi::model::{CompileOptions, ModelBudget, Recipe, compile_recipe};
use baozi::{
    CancellationToken, ExportMode, ExportReport, Exporter, ImportMode, ImportReport, Importer,
    Scene, Vec3,
};
use baozi_core::{
    AnimationInterpolation, AnimationTarget, AnimationValues, AttributeDomain, Image, ImageData,
    MeshInstanceId, TangentBasis, TexcoordValues, TextureChannelSwizzle, TextureRole,
};
use baozi_eval::preview::{
    PreviewLayout, PreviewTexture, PreviewTextures, VisualDiffConfig, VisualDiffMode,
    VisualDiffVerdict, compare_pose_visuals_with_textures,
};
use baozi_eval::{ClipSelector, EvaluatedPrimitive, SceneEvaluator, ScenePose, resolve_clip};
use semantic_oracle::assert_export_losses;
use semantic_oracle::generators::model_recipe::{
    M4_FRAME_TIMES, M4Profile, m4_elbow_pose, m4_scene, verify_m4_materials, verify_m4_spin,
};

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
            let (glb_export, glb) = roundtrip(&source, "showcase.glb", mode);
            let (usd_export, usdz) = roundtrip(&source, "showcase.usdz", mode);
            assert_export_losses(&glb_export, profile.gltf_losses());
            assert_export_losses(&usd_export, profile.usd_losses());
            let (glb, usdz) = (glb.scene, usdz.scene);
            let scenes = [&source, &glb, &usdz];
            let named = ClipSelector::Name(CLIP.into());
            let clips = [
                resolve_clip(&source, &named).unwrap().unwrap(),
                resolve_clip(&glb, &named).unwrap().unwrap(),
                resolve_clip(&usdz, &ClipSelector::Index(0))
                    .unwrap()
                    .unwrap(),
            ];
            for (index, (scene, clip)) in scenes.into_iter().zip(clips).enumerate() {
                assert_eq!(scene.animations.len(), 1);
                assert_eq!(scene[clip].duration, 1.0);
                verify_m4_spin(scene, direction * 360.0, index != 2).unwrap();
                verify_m4_materials(scene, profile, index == 2).unwrap();
            }
            if profile == M4Profile::Full {
                assert_blade_tangent_frame(&source, AttributeDomain::Corner);
                assert_blade_tangent_frame(&glb, AttributeDomain::Vertex);
            }
            for time in M4_FRAME_TIMES {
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

#[test]
fn signed_spin_truth_rejects_step_interpolation_and_a_reversed_last_segment() {
    let mut scene = m4_scene(M4Profile::Full, -360.0);
    let rotor = scene
        .nodes_iter()
        .find_map(|(id, node)| (node.name.as_deref() == Some("Rotor")).then_some(id))
        .unwrap();
    let channel = scene.animations[0]
        .channels
        .iter()
        .position(|channel| channel.target == AnimationTarget::NodeRotation(rotor))
        .unwrap();
    let interpolation = scene.animations[0].channels[channel].interpolation;
    scene.animations[0].channels[channel].interpolation = AnimationInterpolation::Step;
    assert!(verify_m4_spin(&scene, -360.0, true).is_err());
    scene.animations[0].channels[channel].interpolation = interpolation;
    let AnimationValues::Quat(keys) = &mut scene.animations[0].channels[channel].values else {
        unreachable!()
    };
    let (sin, cos) = (-150.0_f32).to_radians().sin_cos();
    *keys.last_mut().unwrap() = [0.0, 0.0, sin, cos];
    assert!(verify_m4_spin(&scene, -360.0, true).is_err());
}

#[test]
fn full_multi_clip_delivery_reports_loop_and_step_losses_and_preserves_key_values() {
    let budget = ModelBudget::default();
    let recipe = Recipe::from_json_bounded(br#"{
        "schema_version": 1,
        "defs": {"box": {"op": "box", "size": [2, 2, 2]}},
        "roots": [
            {"name": "Repeat", "source": "box"},
            {"name": "PingPong", "source": "box"},
            {"name": "Stepped", "source": "box"}
        ],
        "motions": [
            {"kind": "spin", "clip": "A_Loops", "target": "Repeat", "axis": [0, 0, 1],
             "start_time": 0, "duration": 1, "start_angle_deg": 0, "angle_deg": 90,
             "extrapolation": "repeat"},
            {"kind": "spin", "clip": "A_Loops", "target": "PingPong", "axis": [0, 0, 1],
             "start_time": 0, "duration": 1, "start_angle_deg": 0, "angle_deg": -90,
             "extrapolation": "ping_pong"}
        ],
        "animations": [
            {"clip": "A_Loops", "target": "Stepped", "timestamps": [0, 1], "interpolation": "step",
             "values": {"translation": [[0, 0, 0], [0, 2, 0]]}},
            {"clip": "B_Alternate", "target": "Stepped", "timestamps": [0, 1], "interpolation": "step",
             "values": {"translation": [[0, 0, 4], [0, 0, 8]]}}
        ]
    }"#, &budget).unwrap();
    let source = compile_recipe(
        &recipe,
        &budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene;
    let (glb_export, glb) = roundtrip(&source, "loops.glb", ExportMode::Lenient);
    let (usd_export, usdz) = roundtrip(&source, "loops.usdz", ExportMode::Lenient);
    // Loop modes are clamped in both formats. USD also loses Step and later clips.
    assert_export_losses(
        &glb_export,
        &["gltf.position_precision", "gltf.animation_extrapolation"],
    );
    assert_export_losses(
        &usd_export,
        &[
            "usd.animation_clips",
            "usd.animation_interpolation",
            "usd.animation_extrapolation",
        ],
    );
    for scene in [&source, &glb.scene] {
        assert_eq!(
            scene
                .animations
                .iter()
                .map(|clip| clip.name.as_deref().unwrap())
                .collect::<Vec<_>>(),
            ["A_Loops", "B_Alternate"]
        );
    }
    assert_eq!(usdz.scene.animations.len(), 1);
    assert!(resolve_clip(&usdz.scene, &ClipSelector::Name("B_Alternate".into())).is_err());

    for (scene, usd, original) in [
        (&source, false, true),
        (&glb.scene, false, false),
        (&usdz.scene, true, false),
    ] {
        let first = ClipSelector::Index(0);
        // At 1/4 s, both spin curves interpolate between authored 0 and 45-degree keys.
        let pose = sample_pose(scene, &first, 0.25);
        assert_node_point(
            scene,
            &pose,
            "Repeat",
            [1.0, 0.0, 0.0],
            rotate_z([1.0, 0.0, 0.0], 22.5_f64.to_radians()),
        );
        assert_node_point(
            scene,
            &pose,
            "PingPong",
            [1.0, 0.0, 0.0],
            rotate_z([1.0, 0.0, 0.0], -22.5_f64.to_radians()),
        );
        assert_node_point(
            scene,
            &pose,
            "Stepped",
            [0.0; 3],
            [0.0, if usd { 0.5 } else { 0.0 }, 0.0],
        );

        // After the keyed range, Repeat wraps to 1/4 and PingPong reflects to 3/4.
        let pose = sample_pose(scene, &first, 1.25);
        let repeated: f64 = if original { 22.5 } else { 90.0 };
        let reflected: f64 = if original { -67.5 } else { -90.0 };
        assert_node_point(
            scene,
            &pose,
            "Repeat",
            [1.0, 0.0, 0.0],
            rotate_z([1.0, 0.0, 0.0], repeated.to_radians()),
        );
        assert_node_point(
            scene,
            &pose,
            "PingPong",
            [1.0, 0.0, 0.0],
            rotate_z([1.0, 0.0, 0.0], reflected.to_radians()),
        );
        assert_node_point(scene, &pose, "Stepped", [0.0; 3], [0.0, 2.0, 0.0]);

        if !usd {
            let second = ClipSelector::Name("B_Alternate".into());
            for (time, z) in [(0.25, 4.0), (1.25, 8.0)] {
                let pose = sample_pose(scene, &second, time);
                assert_node_point(scene, &pose, "Stepped", [0.0; 3], [0.0, 0.0, z]);
                assert_node_point(scene, &pose, "Repeat", [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
            }
        }
    }
}

fn sample_pose(scene: &Scene, selector: &ClipSelector, time: f64) -> ScenePose {
    let mut pose = ScenePose::default();
    let clip = resolve_clip(scene, selector).unwrap().unwrap();
    SceneEvaluator::new()
        .evaluate_clip(scene, clip, time, &mut pose)
        .unwrap();
    pose
}

fn assert_node_point(
    scene: &Scene,
    pose: &ScenePose,
    name: &str,
    local: [f64; 3],
    expected: [f64; 3],
) {
    let node = scene
        .nodes_iter()
        .find_map(|(id, node)| (node.name.as_deref() == Some(name)).then_some(id))
        .unwrap();
    let actual = pose.worlds()[node].transform_point3_f64(local);
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() <= 2e-5),
        "{name}: expected {expected:?}, got {actual:?}"
    );
}

fn assert_blade_tangent_frame(scene: &Scene, domain: AttributeDomain) {
    let primitive = scene
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.primitives)
        .find(|primitive| {
            primitive.material.is_some_and(|id| {
                scene[id]
                    .pbr_metallic_roughness
                    .is_some_and(|pbr| pbr.base_color == [0.125, 0.75, 1.0, 1.0])
            })
        })
        .expect("animated blade");
    let tangents = primitive
        .tangents
        .as_ref()
        .expect("authored blade tangents");
    assert_eq!(tangents.domain, domain);
    assert_eq!(tangents.basis, TangentBasis::SignInW);
    assert_eq!(tangents.values.len(), primitive.domain_len(domain));
    let normals = primitive.normals.as_ref().unwrap();
    let uv = primitive.texcoord(0).unwrap();
    let TexcoordValues::Vec2(uvs) = &uv.values else {
        panic!("expected 2D blade UVs")
    };
    for face in 0..primitive.face_count() {
        let corners = primitive.triangle_corners(face).unwrap();
        let row = |domain, corner| match domain {
            AttributeDomain::Vertex => primitive.vertex_index(corner),
            AttributeDomain::Corner => corner,
            AttributeDomain::Face => face,
            _ => unreachable!(),
        };
        let [p0, p1, p2] = corners.map(|corner| {
            Vec3::from_array(
                primitive
                    .positions
                    .get_f64(primitive.vertex_index(corner))
                    .map(|v| v as f32),
            )
        });
        let [[u0, v0], [u1, v1], [u2, v2]] = corners.map(|corner| uvs[row(uv.domain, corner)]);
        let (du1, dv1, du2, dv2) = (u1 - u0, v1 - v0, u2 - u0, v2 - v0);
        let determinant = du1 * dv2 - du2 * dv1;
        assert!(
            determinant.abs() > 1e-6,
            "blade UV chart must be nondegenerate"
        );
        let tangent =
            (((p1 - p0) * dv2 - (p2 - p0) * dv1) * determinant.recip()).normalize_or_zero();
        // The core bitangent points image-up (opposite increasing V in glTF).
        let bitangent =
            (((p2 - p0) * du1 - (p1 - p0) * du2) * -determinant.recip()).normalize_or_zero();
        for corner in corners {
            let normal = Vec3::from_array(normals.values[row(normals.domain, corner)]);
            let [x, y, z, w] = tangents.values[row(tangents.domain, corner)];
            assert!(
                (Vec3::new(x, y, z) - tangent).length() < 1e-5,
                "blade corner {corner} tangent"
            );
            assert_eq!(
                w,
                normal.cross(tangent).dot(bitangent).signum(),
                "blade corner {corner} handedness"
            );
        }
    }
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

    let (elbow, scale) = m4_elbow_pose(profile, time);
    let [tip_x, tip_y, tip_z] = rotate_z([0.75, 0.25, 0.25].map(|v| scale * v), elbow);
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
    for corner in 0..primitive.corner_count() {
        let vertex = primitive.vertex_index(corner);
        let actual = out.positions_f64()[vertex];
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

fn roundtrip(scene: &Scene, name: &str, mode: ExportMode) -> (ExportReport, ImportReport) {
    let (bytes, export) = Exporter::default()
        .with_mode(mode)
        .export_to_bytes(name, scene)
        .unwrap();
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let report = importer.read_bytes(name, &bytes).unwrap();
    assert!(
        report.diagnostics.is_empty(),
        "{name}: {:?}",
        report.diagnostics
    );
    assert!(
        report.diagnostics.len() < importer.limits().max_diagnostics,
        "{name}: import diagnostic budget exhausted"
    );
    assert!(
        report.missing_assets().next().is_none() && report.failed_assets().next().is_none(),
        "{name}: {:?}",
        report.observed_assets
    );
    (export, report)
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
    let source = m4_scene(M4Profile::Universal, 360.0);
    let (glb_export, glb) = roundtrip(&source, "strict.glb", ExportMode::Strict);
    let (usd_export, usdz) = roundtrip(&source, "strict.usdz", ExportMode::Strict);
    assert_export_losses(&glb_export, &[]);
    assert_export_losses(&usd_export, &[]);
    for scene in [source, glb.scene, usdz.scene] {
        let material = scene
            .materials
            .iter()
            .find(|mat| mat.binding(TextureRole::MetallicRoughness).is_some())
            .unwrap();
        let mr = material.binding(TextureRole::MetallicRoughness).unwrap();
        let ao = material.binding(TextureRole::Occlusion).unwrap();
        assert_eq!(
            mr.swizzle,
            TextureChannelSwizzle::BLUE_GREEN,
            "metallic B, roughness G"
        );
        assert_eq!(ao.swizzle, TextureChannelSwizzle::RED, "occlusion R");
        assert_eq!(scene[mr.texture].image, scene[ao.texture].image);
        let image = decode(&scene[scene[mr.texture].image], &CancellationToken::new());
        assert_eq!((image.width, image.height), (1, 1));
        assert_eq!(image.bytes.as_ref(), &[51, 102, 204, 255]);
    }
}
