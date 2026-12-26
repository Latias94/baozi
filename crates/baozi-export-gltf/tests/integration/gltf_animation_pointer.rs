use crate::common;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationExtrapolation, AnimationInterpolation,
    AnimationPointerValue, AnimationTarget, AnimationValues, Camera, CameraId, CameraProjection,
    GltfAnimationPointer, Image, ImageData, Light, LightId, LightKind, LogicalMesh, Material,
    MaterialId, Node, PbrMetallicRoughness, Primitive, Scene, SceneSpace, ShadingModel, Texture,
    TextureBinding, TextureRole, TopologyKind, UvOrigin,
};
use baozi_eval::{SceneEvaluator, ScenePose};
use baozi_export::{ExportErrorKind, ExportMode, ExportOptions};
use baozi_postprocess::{ConvertSpace, PassContext, PostProcessPass};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const EXTENSION: &str = "KHR_animation_pointer";
const ROUGHNESS: &str = "/materials/0/pbrMetallicRoughness/roughnessFactor";
const UV_OFFSET: &str =
    "/materials/0/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform/offset";
const UV_SCALE: &str =
    "/materials/0/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform/scale";
const IOR: &str = "/materials/0/extensions/KHR_materials_ior/ior";

fn pointer(path: &str, values: AnimationValues) -> AnimationChannel {
    AnimationChannel::new(
        AnimationTarget::Pointer(path.into()),
        AnimationInterpolation::Linear,
        vec![0.0, 2.0],
        values,
    )
}

fn scene() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness::default(),
    ));
    scene.add_camera(Camera::new(CameraProjection::default()));
    scene.add_light(Light::new(LightKind::Point { range: None }, [1.0; 3], 1.0));
    scene
}

fn scalar(path: &str) -> AnimationChannel {
    pointer(path, AnimationValues::Scalar(vec![0.25, 0.75]))
}

#[test]
fn strict_writes_pointer_targets_without_node_and_declares_the_extension() {
    let mut scene = scene();
    let paths = [
        ROUGHNESS,
        "/cameras/0/perspective/yfov",
        "/extensions/KHR_lights_punctual/lights/0/color",
    ];
    scene.add_animation(AnimationClip::new(
        2.0,
        vec![
            scalar(paths[0]),
            scalar(paths[1]),
            pointer(
                paths[2],
                AnimationValues::Vec3(vec![[1.0, 0.0, 0.0], [0.0, 1.0, 1.0]]),
            ),
        ],
    ));
    let (bytes, report) = common::exporter()
        .export_to_bytes_with(
            "pointers.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        )
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        doc["extensionsUsed"]
            .as_array()
            .unwrap()
            .contains(&json!(EXTENSION))
    );
    for (index, path) in paths.into_iter().enumerate() {
        let channel = &doc["animations"][0]["channels"][index];
        assert_eq!(
            channel["target"],
            json!({"path": "pointer", "extensions": {
                EXTENSION: {"pointer": path}
            }})
        );
        assert!(doc.pointer(path).is_some());
    }
}

#[test]
fn strict_rejects_invalid_targets_lenient_reports_and_omits_them() {
    let exporter = common::exporter();
    for invalid_channel in [
        scalar("/materials/12/pbrMetallicRoughness/roughnessFactor"),
        scalar("/materials/0/emissiveFactor"),
    ] {
        let mut invalid_scene = scene();
        invalid_scene.add_animation(AnimationClip::new(2.0, vec![invalid_channel]));
        for mode in [ExportMode::Strict, ExportMode::Lenient] {
            let error = exporter
                .export_to_bytes_with(
                    "pointers.gltf",
                    &invalid_scene,
                    &ExportOptions::new().with_mode(mode),
                )
                .unwrap_err();
            assert!(
                matches!(error.kind(), ExportErrorKind::Validation(_)),
                "expected Validation error for mode {mode:?}, got {error}"
            );
        }
    }

    let out_of_range = AnimationChannel::new(
        AnimationTarget::Pointer("/materials/0/pbrMetallicRoughness/metallicFactor".into()),
        AnimationInterpolation::Linear,
        vec![0.0, 1.0],
        AnimationValues::Scalar(vec![0.5, 2.0]),
    );
    let mut scene = scene();
    scene.add_animation(AnimationClip::new(
        2.0,
        vec![
            scalar(ROUGHNESS),
            scalar("/cameras/0/perspective/zfar"),
            scalar("/materials/0/extras/customFactor"),
            out_of_range,
        ],
    ));
    let error = exporter
        .export_to_bytes_with(
            "pointers.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        )
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "gltf.animation_pointer",
            ..
        }
    ));
    let (bytes, report) = exporter
        .export_to_bytes_with(
            "pointers.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Lenient),
        )
        .unwrap();
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        doc["animations"][0]["channels"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|item| item.code == "gltf.animation_pointer")
            .count(),
        3
    );
}

#[test]
fn emissive_strength_animation_cannot_add_the_extension_to_unlit_materials() {
    let mut scene = scene();
    scene.materials[0].shading_model = ShadingModel::Unlit;
    scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness::default(),
    ));
    let path = "/materials/0/extensions/KHR_materials_emissive_strength/emissiveStrength";
    let pbr_path = "/materials/1/extensions/KHR_materials_emissive_strength/emissiveStrength";
    scene.add_animation(AnimationClip::new(
        2.0,
        vec![scalar(path), scalar(pbr_path)],
    ));
    let exporter = common::exporter();
    let error = exporter
        .export_to_bytes_with(
            "unlit.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        )
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::UnsupportedFeature {
        code: "gltf.animation_pointer", message
    } if message.contains("KHR_materials_unlit")));

    let (bytes, report) = exporter
        .export_to_bytes_with(
            "unlit.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Lenient),
        )
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf.animation_pointer");
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(
        doc.pointer("/materials/0/extensions/KHR_materials_unlit")
            .is_some()
    );
    assert!(
        doc.pointer("/materials/0/extensions/KHR_materials_emissive_strength")
            .is_none()
    );
    assert_eq!(doc.pointer(pbr_path), Some(&json!(1.0)));
    let channels = doc["animations"][0]["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(
        channels[0]["target"]["extensions"][EXTENSION]["pointer"],
        pbr_path
    );
}

#[test]
fn assumed_gltf_axes_preserve_orthographic_magnification_animation() {
    let mut scene = scene();
    scene.space = SceneSpace::UNKNOWN;
    scene.cameras[0].projection = CameraProjection::Orthographic {
        xmag: 2.0,
        ymag: 3.0,
        znear: 0.1,
        zfar: 100.0,
    };
    let mut node = Node::new();
    node.cameras.push(CameraId(0));
    scene.add_root_node(node);
    let paths = [
        "/cameras/0/orthographic/xmag",
        "/cameras/0/orthographic/ymag",
    ];
    scene.add_animation(AnimationClip::new(2.0, paths.map(scalar).into()));
    let exporter = common::exporter();
    let (bytes, report) = exporter
        .export_to_bytes_with(
            "orthographic.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Lenient),
        )
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1, "{:?}", report.diagnostics);
    assert_eq!(report.diagnostics[0].code, "gltf.unknown_space");
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    let channels = doc["animations"][0]["channels"].as_array().unwrap();
    assert_eq!(channels.len(), paths.len());
    for ((channel, path), base) in channels.iter().zip(paths).zip([2.0, 3.0]) {
        assert_eq!(channel["target"]["extensions"][EXTENSION]["pointer"], path);
        assert_eq!(doc.pointer(path), Some(&json!(base)));
    }

    scene.space = SceneSpace::DIRECTX;
    let (_, report) = exporter
        .export_to_bytes_with(
            "orthographic.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Lenient),
        )
        .unwrap();
    assert!(
        report.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "gltf.animation_pointer"
                && diagnostic
                    .message
                    .contains("requires animation value conversion")
        }),
        "{:?}",
        report.diagnostics
    );
}

#[test]
fn pointer_and_pose_are_sampled_independently() {
    let mut scene = scene();
    let node = scene.add_root_node(Node::new());
    let mut roughness = scalar(ROUGHNESS);
    roughness.interpolation = AnimationInterpolation::CubicSpline;
    roughness.values = AnimationValues::Scalar(vec![0.0, 0.25, 0.5, 0.0, 0.75, 0.0]);
    roughness.extrapolation = AnimationExtrapolation::SourceDefault;
    let clip = scene.add_animation(AnimationClip::new(
        2.0,
        vec![
            roughness,
            pointer(
                "/extensions/KHR_lights_punctual/lights/0/color",
                AnimationValues::Vec3(vec![[1.0, 0.0, 0.0], [0.0, 1.0, 1.0]]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(node),
                AnimationInterpolation::Linear,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![[0.0; 3], [8.0, 0.0, 0.0]]),
            ),
        ],
    ));
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    evaluator
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert_eq!(
        pose.worlds()[node].transform_point3_f64([0.0; 3]),
        [4.0, 0.0, 0.0]
    );
    let sampled = evaluator.evaluate_pointers_at(&scene, clip, 1.0).unwrap();
    assert_eq!(sampled.len(), 2);
    assert_eq!(sampled[0].0.to_string(), ROUGHNESS);
    assert_eq!(sampled[0].1, AnimationPointerValue::Scalar(0.625));
    assert_eq!(sampled[1].1, AnimationPointerValue::Vec3([0.5; 3]));
    let base = evaluator.evaluate_pointers_at(&scene, clip, -1.0).unwrap();
    assert_eq!(base[0].1, AnimationPointerValue::Scalar(1.0));
    assert_eq!(base[1].1, AnimationPointerValue::Vec3([1.0, 0.0, 0.0]));
}

fn textured_scene() -> Scene {
    let mut scene = scene();
    let image = scene.add_image(Image::new(ImageData::Encoded {
        bytes: STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGP4DwQACfsD/fteaysAAAAASUVORK5CYII=").unwrap().into(),
        uri: None,
        media_type: Some("image/png".into()),
    }));
    let texture = scene.add_texture(Texture::new(image));
    scene.materials[0]
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    scene.add_animation(AnimationClip::new(
        2.0,
        vec![pointer(
            UV_OFFSET,
            AnimationValues::Vec2(vec![[0.0; 2], [1.0; 2]]),
        )],
    ));
    scene
}

#[test]
fn exported_target_materializes_identity_texture_transform_and_its_default_factor() {
    let scene = textured_scene();
    let (bytes, report) = common::exporter()
        .export_to_bytes_with(
            "identity.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        )
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc.pointer(UV_OFFSET), Some(&json!([0.0, 0.0])));
    assert_eq!(
        doc["extensionsUsed"],
        json!([EXTENSION, "KHR_lights_punctual", "KHR_texture_transform"])
    );
}

#[test]
fn direct_uv_origin_conversion_matches_explicit_space_conversion() {
    for channel in [
        textured_scene().animations[0].channels[0].clone(),
        pointer(
            UV_SCALE,
            AnimationValues::Vec2(vec![[1.0, 0.5], [1.0, 1.5]]),
        ),
    ] {
        let mut scene = textured_scene();
        scene.space.uv_origin = Some(UvOrigin::BottomLeft);
        scene.animations[0].channels = vec![channel];
        let mut converted = scene.clone();
        let mut ctx = PassContext::new();
        ConvertSpace::gltf().run(&mut converted, &mut ctx).unwrap();
        assert!(ctx.diagnostics().is_empty());
        let exporter = common::exporter();
        let options = ExportOptions::new().with_mode(ExportMode::Strict);
        let (direct, report) = exporter
            .export_to_bytes_with("uv.gltf", &scene, &options)
            .unwrap();
        assert!(report.diagnostics.is_empty());
        let (explicit, report) = exporter
            .export_to_bytes_with("uv.gltf", &converted, &options)
            .unwrap();
        assert!(report.diagnostics.is_empty());
        assert_eq!(direct, explicit);
        let doc: Value = serde_json::from_slice(&direct).unwrap();
        let channels = doc["animations"][0]["channels"].as_array().unwrap();
        assert_eq!(channels.len(), converted.animations[0].channels.len());
        assert!(doc.pointer(UV_OFFSET).is_some());
    }
}

#[test]
fn uv_origin_conversion_diagnoses_only_tracks_with_inexact_conversion() {
    let mut scene = textured_scene();
    scene.space.uv_origin = Some(UvOrigin::BottomLeft);
    let mut inexact = scene.animations[0].clone();
    inexact.channels.push(scalar(
        "/materials/0/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform/rotation",
    ));
    inexact.channels.push(scalar(ROUGHNESS));
    scene.add_animation(inexact);
    let exporter = common::exporter();
    let error = exporter
        .export_to_bytes_with(
            "uv.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        )
        .unwrap_err();
    assert!(matches!(error.kind(), ExportErrorKind::UnsupportedFeature {
        code: "gltf.animation_pointer", message
    } if message.contains("requires animation value conversion")));
    let (bytes, report) = exporter
        .export_to_bytes_with(
            "uv.gltf",
            &scene,
            &ExportOptions::new()
                .with_mode(ExportMode::Lenient)
                .with_max_diagnostics(1),
        )
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf.animation_pointer");
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    let exact = doc["animations"][0]["channels"].as_array().unwrap();
    assert_eq!(exact.len(), 1);
    assert_eq!(
        exact[0]["target"]["extensions"][EXTENSION]["pointer"],
        UV_OFFSET
    );
    let channels = doc["animations"][1]["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(
        channels[0]["target"]["extensions"][EXTENSION]["pointer"],
        ROUGHNESS
    );
}

#[test]
fn static_zero_ior_disables_sampling_but_does_not_discard_valid_keys() {
    for (base, first, valid) in [
        (0.0, 1.0, true),
        (0.0, 0.0, false),
        (1.5, 0.0, false),
        (1.0, 1.0, true),
    ] {
        let mut scene = scene();
        scene.materials[0].ior = Some(base);
        scene.add_animation(AnimationClip::new(
            2.0,
            vec![
                pointer(IOR, AnimationValues::Scalar(vec![first, 1.5])),
                scalar(ROUGHNESS),
            ],
        ));
        let samples =
            SceneEvaluator::new().evaluate_pointers_at(&scene, baozi_core::AnimationClipId(0), 0.0);
        if valid {
            let roughness = (
                GltfAnimationPointer::parse(ROUGHNESS).unwrap(),
                AnimationPointerValue::Scalar(0.25),
            );
            let expected = if base == 0.0 {
                vec![roughness]
            } else {
                vec![
                    (
                        GltfAnimationPointer::parse(IOR).unwrap(),
                        AnimationPointerValue::Scalar(first),
                    ),
                    roughness,
                ]
            };
            assert_eq!(samples.unwrap(), expected);
        } else {
            assert!(samples.is_err());
        }
        let exporter = common::exporter();
        let strict = exporter.export_to_bytes_with(
            "ior.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Strict),
        );
        if valid {
            assert!(strict.unwrap().1.diagnostics.is_empty());
        } else {
            assert_eq!(strict.unwrap_err().code(), "gltf.animation_pointer");
        }
        let (bytes, report) = exporter.export_to_bytes("ior.gltf", &scene).unwrap();
        assert_eq!(report.diagnostics.len(), usize::from(!valid));
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(doc.pointer(IOR), Some(&json!(base)));
        assert_eq!(
            doc["animations"][0]["channels"].as_array().unwrap().len(),
            1 + usize::from(valid)
        );
    }
}

#[test]
fn lenient_material_clone_keeps_factor_animation_on_the_visible_material() {
    let mut scene = textured_scene();
    scene.animations[0].channels.push(scalar(ROUGHNESS));
    let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0; 3]].into());
    primitive.material = Some(MaterialId(0));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    let (bytes, report) = common::exporter()
        .export_to_bytes_with(
            "material.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Lenient),
        )
        .unwrap();
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["meshes"][0]["primitives"][0]["material"], 1);
    let channels = doc["animations"][0]["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(
        channels[0]["target"]["extensions"][EXTENSION]["pointer"],
        "/materials/1/pbrMetallicRoughness/roughnessFactor"
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|item| item.code == "gltf.animation_pointer")
    );
}

#[test]
fn lenient_light_omission_remaps_surviving_pointers_to_their_exported_definition() {
    let mut scene = scene();
    scene
        .lights
        .insert(0, Light::new(LightKind::Ambient, [1.0; 3], 1.0));
    let mut node = Node::new();
    node.lights.push(LightId(1));
    scene.add_root_node(node);
    let valid = "/extensions/KHR_lights_punctual/lights/1/intensity";
    let invalid = "/extensions/KHR_lights_punctual/lights/0/intensity";
    scene.add_animation(AnimationClip::new(
        2.0,
        vec![scalar(valid), scalar(invalid)],
    ));
    let (bytes, report) = common::exporter()
        .export_to_bytes_with(
            "light.gltf",
            &scene,
            &ExportOptions::new().with_mode(ExportMode::Lenient),
        )
        .unwrap();
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        doc["nodes"][0]["extensions"]["KHR_lights_punctual"]["light"],
        0
    );
    let channels = doc["animations"][0]["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1);
    assert_eq!(
        channels[0]["target"]["extensions"][EXTENSION]["pointer"],
        invalid
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|item| item.code == "gltf.animation_pointer")
    );
}
