use baozi_core::{
    AnimationInterpolation, AnimationPointerValue, AnimationTarget, AnimationValues,
    GltfAnimationPointer, MeshInstanceId, MetadataValue, NodeId,
};
use baozi_format_gltf::GltfImporter;
use baozi_import::{
    DiagnosticSubject, FormatRegistry, ImageLoadPolicy, ImportError, ImportMode, ImportReport,
    Importer,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

#[path = "../animation_pointer/rules.rs"]
mod rules;

const POINTER: &str = "KHR_animation_pointer";
const VISIBILITY: &str = "KHR_node_visibility";
const VISIBLE: &str = "/nodes/1/extensions/KHR_node_visibility/visible";
const COLOR: &str = "/materials/1/pbrMetallicRoughness/baseColorFactor";
const OFFSET: &str =
    "/materials/1/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform/offset";
const NORMAL_SCALE: &str = "/materials/1/normalTexture/scale";
const OCCLUSION_STRENGTH: &str = "/materials/1/occlusionTexture/strength";
const CLEARCOAT_NORMAL_SCALE: &str =
    "/materials/1/extensions/KHR_materials_clearcoat/clearcoatNormalTexture/scale";
const LIGHT: &str = "/extensions/KHR_lights_punctual/lights/2/intensity";
const CAMERA: &str = "/cameras/2/perspective/znear";

fn read(doc: &Value, mode: ImportMode) -> Result<ImportReport, ImportError> {
    read_with_policy(doc, mode, ImageLoadPolicy::Load)
}

fn read_with_policy(
    doc: &Value,
    mode: ImportMode,
    policy: ImageLoadPolicy,
) -> Result<ImportReport, ImportError> {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
    Importer::new(formats)
        .with_mode(mode)
        .with_image_load_policy(policy)
        .read_bytes("pointers.gltf", &serde_json::to_vec(doc).unwrap())
}

fn channel(pointer: &str, sampler: usize) -> Value {
    json!({"sampler": sampler, "target": {"path": "pointer", "extensions": {
        POINTER: {"pointer": pointer}
    }}})
}

fn document() -> Value {
    let bytes: Vec<_> = [0.0f32, 2.0, 0.25, 0.75]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .chain([0, 128, 255, 255, 255, 64, 0, 255, 0, 2, 4, 6])
        .collect();
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(bytes)
    );
    json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": [POINTER, "KHR_lights_punctual", "KHR_texture_transform"],
        "extensionsRequired": [POINTER],
        "scene": 0,
        "scenes": [{"nodes": [1]}, {"nodes": [0]}],
        "nodes": [
            {"mesh": 0, "camera": 0, "extensions": {"KHR_lights_punctual": {"light": 0}}},
            {"mesh": 1, "camera": 2, "extensions": {"KHR_lights_punctual": {"light": 2}}}
        ],
        "cameras": [
            {"type": "perspective", "perspective": {"yfov": 0.8, "znear": 0.1}},
            {"type": "perspective", "perspective": {"yfov": 0.8, "znear": 0.1}},
            {"type": "perspective", "perspective": {"yfov": 1.0, "znear": 0.25}}
        ],
        "extensions": {"KHR_lights_punctual": {"lights": [
            {"type": "point"}, {"type": "point"}, {"type": "point", "name": "animated"}
        ]}},
        "meshes": ([0, 1].map(|material| json!({"primitives": [
            {"mode": 0, "attributes": {"POSITION": 0, "TEXCOORD_0": 5}, "material": material}
        ]}))),
        "materials": [{}, {"pbrMetallicRoughness": {"baseColorTexture": {
            "index": 0, "extensions": {"KHR_texture_transform": {}}
        }}}],
        "textures": [{"source": 0}],
        "images": [{"uri": concat!("data:image/png;base64,",
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGP4DwQACfsD/fteaysAAAAASUVORK5CYII=")}],
        "accessors": [
            {"type": "VEC3", "componentType": 5126, "count": 1, "min": [0, 0, 0], "max": [0, 0, 0]},
            {"type": "SCALAR", "componentType": 5126, "count": 2, "bufferView": 0, "min": [0], "max": [2]},
            {"type": "SCALAR", "componentType": 5126, "count": 2, "bufferView": 1},
            {"type": "VEC4", "componentType": 5121, "count": 2, "bufferView": 2, "normalized": true},
            {"type": "VEC2", "componentType": 5121, "count": 2, "bufferView": 3},
            {"type": "VEC2", "componentType": 5126, "count": 1}
        ],
        "bufferViews": ([0, 8, 16, 24].into_iter().zip([8, 8, 8, 4])
            .map(|(offset, length)| json!({"buffer": 0, "byteOffset": offset, "byteLength": length}))
            .collect::<Vec<_>>()),
        "buffers": [{"uri": uri, "byteLength": 28}],
        "animations": [{"samplers": [
            {"input": 1, "output": 2}, {"input": 1, "output": 3}, {"input": 1, "output": 4}
        ], "channels": [channel(COLOR, 1), channel(OFFSET, 2), channel(LIGHT, 0), channel(CAMERA, 0)]}]
    })
}

#[test]
fn strict_projects_all_four_hosts_and_decodes_float_pointer_accessors() {
    let report = read(&document(), ImportMode::Strict).unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    assert_eq!(
        (
            scene.materials.len(),
            scene.cameras.len(),
            scene.lights.len()
        ),
        (1, 1, 1)
    );
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 2.0);
    let expected = [
        (
            COLOR.replacen("/1/", "/0/", 1),
            AnimationValues::Vec4(vec![
                [0.0, 128.0 / 255.0, 1.0, 1.0],
                [1.0, 64.0 / 255.0, 0.0, 1.0],
            ]),
        ),
        (
            OFFSET.replacen("/1/", "/0/", 1),
            AnimationValues::Vec2(vec![[0.0, 2.0], [4.0, 6.0]]),
        ),
        (
            LIGHT.replacen("/2/", "/0/", 1),
            AnimationValues::Scalar(vec![0.25, 0.75]),
        ),
        (
            CAMERA.replacen("/2/", "/0/", 1),
            AnimationValues::Scalar(vec![0.25, 0.75]),
        ),
    ];
    assert_eq!(clip.channels.len(), expected.len());
    for (channel, (target, values)) in clip.channels.iter().zip(expected) {
        assert_eq!(channel.target, AnimationTarget::Pointer(target));
        assert_eq!(channel.values, values);
    }
}

#[test]
fn skip_images_omits_only_texture_pointer_channels_without_reading_their_sidecars() {
    let mut doc = document();
    doc["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!("KHR_materials_clearcoat"));
    doc["materials"][1]["normalTexture"] = json!({"index": 0});
    doc["materials"][1]["occlusionTexture"] = json!({"index": 0});
    doc["materials"][1]["extensions"] =
        json!({"KHR_materials_clearcoat": {"clearcoatNormalTexture": {"index": 0}}});
    let channels = doc["animations"][0]["channels"].as_array_mut().unwrap();
    channels.extend([
        channel(NORMAL_SCALE, 0),
        channel(OCCLUSION_STRENGTH, 0),
        channel(CLEARCOAT_NORMAL_SCALE, 0),
    ]);
    let loaded = read(&doc, ImportMode::Strict).unwrap();
    assert!(loaded.diagnostics.is_empty());
    assert_eq!(loaded.scene.animations[0].channels.len(), 7);
    assert_eq!(loaded.scene.materials[0].bindings.len(), 4);

    doc["images"][0]["uri"] = json!("unopened.png");
    doc["buffers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"byteLength": 8, "uri": "unopened.bin"}));
    doc["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer": 1, "byteLength": 8}));
    doc["accessors"].as_array_mut().unwrap().push(json!({
        "type": "SCALAR", "componentType": 5126, "count": 2, "bufferView": 4, "min": [0], "max": [4]
    }));
    doc["animations"][0]["samplers"][2]["input"] = json!(6);
    let texture_only = json!({
        "samplers": [doc["animations"][0]["samplers"][2].clone()],
        "channels": [channel(OFFSET, 0)]
    });
    doc["animations"].as_array_mut().unwrap().push(texture_only);

    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = read_with_policy(&doc, mode, ImageLoadPolicy::Skip).unwrap();
        assert!(report.diagnostics.is_empty());
        let scene = report.scene;
        assert!(scene.images.is_empty());
        assert!(scene.textures.is_empty());
        assert!(scene.materials[0].bindings.is_empty());
        assert_eq!(scene.animations.len(), 1);
        let clip = &scene.animations[0];
        assert_eq!(clip.duration, 4.0);
        let expected = [
            COLOR.replacen("/1/", "/0/", 1),
            LIGHT.replacen("/2/", "/0/", 1),
            CAMERA.replacen("/2/", "/0/", 1),
        ];
        assert_eq!(
            clip.channels
                .iter()
                .map(|channel| channel.target.clone())
                .collect::<Vec<_>>(),
            expected.map(AnimationTarget::Pointer)
        );
        scene.validate().unwrap();
    }
}

#[test]
fn skip_images_still_validates_missing_texture_parents_and_surviving_targets() {
    for (path, sampler, message) in [
        (NORMAL_SCALE, 0, "no supported authored or default value"),
        (
            OCCLUSION_STRENGTH,
            0,
            "no supported authored or default value",
        ),
        (
            CLEARCOAT_NORMAL_SCALE,
            0,
            "no supported authored or default value",
        ),
        (
            "/cameras/2/perspective/zfar",
            0,
            "no supported authored or default value",
        ),
        (COLOR, 0, "incompatible format"),
    ] {
        let mut doc = document();
        doc["animations"][0]["channels"] = json!([channel(OFFSET, 2), channel(path, sampler)]);
        let error = read_with_policy(&doc, ImportMode::Strict, ImageLoadPolicy::Skip).unwrap_err();
        let expected_path = if path == COLOR {
            COLOR.replacen("/1/", "/0/", 1)
        } else {
            path.to_owned()
        };
        assert!(
            error.to_string().contains(&expected_path),
            "{path}: {error}"
        );
        assert!(error.to_string().contains(message), "{path}: {error}");
    }
}

#[test]
fn pointer_must_be_a_defined_whole_property_and_use_a_canonical_index() {
    for (path, sampler) in [
        ("/materials/01/emissiveFactor", 1),
        ("/materials/1/pbrMetallicRoughness/baseColorFactor/0", 0),
        ("/materials/1/pbrMetallicRoughness~1baseColorFactor", 1),
        ("/materials/1/emissiveFactor~2", 1),
        ("/materials/9/emissiveFactor", 1),
        ("/cameras/2/perspective/zfar", 0),
        ("/cameras/2/perspective/aspectRatio", 0),
        ("/extensions/KHR_lights_punctual/lights/2/range", 0),
        ("/extensions/KHR_lights_punctual/lights/9/intensity", 0),
    ] {
        let mut doc = document();
        doc["animations"][0]["channels"][0] = channel(path, sampler);
        let error = read(&doc, ImportMode::Strict).unwrap_err();
        assert!(
            error.to_string().contains("animation pointer"),
            "{path}: {error}"
        );
    }

    let mut doc = document();
    doc["materials"][1] = json!({});
    doc["animations"][0]["channels"] = json!([channel(COLOR, 1)]);
    assert!(
        read(&doc, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("no authored parent")
    );

    let mut doc = document();
    doc["materials"][1]["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": 0});
    for policy in [ImageLoadPolicy::Load, ImageLoadPolicy::Skip] {
        assert!(
            read_with_policy(&doc, ImportMode::Strict, policy)
                .unwrap_err()
                .to_string()
                .contains("no authored parent")
        );
    }

    let mut doc = document();
    doc["animations"][0]["channels"][0] = channel(COLOR, 0);
    assert!(
        read(&doc, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("incompatible format")
    );
}

#[test]
fn outside_and_optional_opaque_channels_preserve_duration_without_opening_their_buffers() {
    let mut doc = document();
    doc.as_object_mut().unwrap().remove("extensionsRequired");
    doc["buffers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"byteLength": 8, "uri": "unopened.bin"}));
    doc["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer": 1, "byteLength": 8}));
    doc["accessors"].as_array_mut().unwrap().push(json!({
        "type": "SCALAR", "componentType": 5126, "count": 2, "bufferView": 4, "min": [0], "max": [4]
    }));
    doc["animations"][0]["samplers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"input": 6, "output": 6}));
    doc["animations"][0]["channels"] = json!([
        channel(LIGHT, 0),
        channel("/cameras/0/perspective/znear", 3)
    ]);
    let error = read(&doc, ImportMode::Strict).unwrap_err();
    assert!(error.to_string().contains("outside the selected scene"));
    let report = read(&doc, ImportMode::Lenient).unwrap();
    assert_eq!(report.diagnostics[0].code, "gltf-animation-scope");
    assert_eq!(report.scene.animations[0].duration, 4.0);
    assert_eq!(report.scene.animations[0].channels.len(), 1);

    doc["animations"][0]["channels"][1] = channel("/materials/1/extras/name~1with~0escapes", 3);
    let report = read(&doc, ImportMode::Lenient).unwrap();
    assert_eq!(report.diagnostics[0].code, "gltf-animation-pointer");
    assert_eq!(
        report.diagnostics[0].subject,
        Some(DiagnosticSubject::Animation {
            clip: 0,
            channel: Some(1)
        })
    );
    assert_eq!(report.scene.animations[0].duration, 4.0);
    assert_eq!(report.scene.animations[0].channels.len(), 1);

    doc["extensionsRequired"] = json!([POINTER]);
    assert!(read(&doc, ImportMode::Lenient).is_err());
}

#[test]
fn target_requires_the_extension_and_cannot_also_name_a_node_or_duplicate_a_property() {
    let mut doc = document();
    let first = doc["animations"][0]["channels"][0].clone();
    for bad_target in [
        json!({"path": "pointer"}),
        json!({"node": 1, "path": "pointer", "extensions": {POINTER: {"pointer": COLOR}}}),
        json!({"path": "rotation", "extensions": {POINTER: {"pointer": COLOR}}}),
    ] {
        doc["animations"][0]["channels"][0]["target"] = bad_target;
        assert!(
            read(&doc, ImportMode::Strict)
                .unwrap_err()
                .to_string()
                .contains("animation pointer")
        );
    }
    doc["animations"][0]["channels"][0] = first.clone();
    doc["animations"][0]["channels"]
        .as_array_mut()
        .unwrap()
        .push(first);
    doc.as_object_mut().unwrap().remove("extensionsRequired");
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        assert!(
            read(&doc, mode)
                .unwrap_err()
                .to_string()
                .contains("same property twice")
        );
    }
}

#[test]
fn material_extension_defaults_and_non_normalized_u32_tracks_are_resolved() {
    let mut doc = document();
    let strength = "KHR_materials_emissive_strength";
    let clearcoat = "KHR_materials_clearcoat";
    doc["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .extend([json!(strength), json!(clearcoat)]);
    doc["materials"][1]["extensions"] = json!({strength: {}, clearcoat: {}});
    let bytes: Vec<_> = [1u32, 8].into_iter().flat_map(u32::to_le_bytes).collect();
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(bytes)
    );
    doc["buffers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"uri": uri, "byteLength": 8}));
    doc["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({"buffer": 1, "byteLength": 8}));
    doc["accessors"].as_array_mut().unwrap().push(json!({
        "type": "SCALAR", "count": 2, "componentType": 5125, "bufferView": 4
    }));
    doc["animations"][0]["samplers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"input": 1, "output": 6}));
    doc["animations"][0]["channels"] = json!([
        channel(
            "/materials/1/extensions/KHR_materials_emissive_strength/emissiveStrength",
            3
        ),
        channel(
            "/materials/1/extensions/KHR_materials_clearcoat/clearcoatFactor",
            0
        ),
    ]);
    let scene = read(&doc, ImportMode::Strict).unwrap().scene;
    let keys = &scene.animations[0].channels;
    assert_eq!(keys[0].values, AnimationValues::Scalar(vec![1.0, 8.0]));
    let AnimationTarget::Pointer(path) = &keys[1].target else {
        panic!("expected an animation pointer")
    };
    assert_eq!(
        GltfAnimationPointer::parse(path)
            .unwrap()
            .base_value(&scene),
        Some(AnimationPointerValue::Scalar(0.0))
    );

    doc["animations"][0]["samplers"][0]["output"] = json!(6);
    assert!(
        read(&doc, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("outside the valid range")
    );
}

fn output(doc: &mut Value, bytes: &[u8], shape: &str, component: u16, count: usize) -> usize {
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(bytes)
    );
    let buffers = doc["buffers"].as_array_mut().unwrap();
    let buffer = buffers.len();
    buffers.push(json!({"uri": uri, "byteLength": bytes.len()}));
    let views = doc["bufferViews"].as_array_mut().unwrap();
    let view = views.len();
    views.push(json!({"buffer": buffer, "byteLength": bytes.len()}));
    let accessors = doc["accessors"].as_array_mut().unwrap();
    let output = accessors.len();
    accessors.push(
        json!({"type": shape, "componentType": component, "count": count, "bufferView": view}),
    );
    output
}

fn visibility_document() -> Value {
    let mut doc = document();
    doc["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!(VISIBILITY));
    doc["nodes"][1]["extensions"][VISIBILITY] = json!({});
    doc["nodes"][1]["children"] = json!([2]);
    doc["nodes"].as_array_mut().unwrap().push(json!({}));
    let output = output(&mut doc, &[0, 255], "SCALAR", 5121, 2);
    doc["animations"][0] = json!({
        "samplers": [{"input": 1, "output": output, "interpolation": "STEP"}],
        "channels": [channel(VISIBLE, 0)]
    });
    doc
}

#[test]
fn visibility_pointer_resolves_default_and_remaps_node_while_preserving_extras() {
    let mut doc = visibility_document();
    let readback = read(&doc, ImportMode::Strict).unwrap();
    assert!(readback.diagnostics.is_empty());
    assert_eq!(readback.scene.compute_effective_visibility(), [true, true]);
    let channel = &readback.scene.animations[0].channels[0];
    let path = VISIBLE.replacen("/1/", "/0/", 1);
    assert_eq!(channel.target, AnimationTarget::Pointer(path.clone()));
    assert_eq!(channel.interpolation, AnimationInterpolation::Step);
    assert_eq!(channel.values, AnimationValues::Bool(vec![false, true]));
    assert_eq!(
        GltfAnimationPointer::parse(&path)
            .unwrap()
            .base_value(&readback.scene),
        Some(AnimationPointerValue::Bool(true))
    );

    doc["nodes"][1]["extensions"][VISIBILITY] = json!({"visible": false, "extras": {"tag": null}});
    doc["nodes"][1]["extras"] = json!("node metadata");
    let scene = read(&doc, ImportMode::Strict).unwrap().scene;
    assert_eq!(scene.compute_effective_visibility(), [false, false]);
    assert!(scene.nodes[1].visible);
    assert_eq!(scene.nodes[0].cameras.len(), 1);
    assert_eq!(scene.nodes[0].lights.len(), 1);
    assert_eq!(
        scene.nodes[0].metadata["extras"],
        MetadataValue::String("node metadata".into())
    );
    assert_eq!(
        scene.nodes[0].metadata["gltf.node_visibility.extras"],
        MetadataValue::Map([("tag".to_owned(), MetadataValue::Null)].into())
    );
    assert!(!scene.nodes[0].metadata.contains_key(VISIBILITY));
}

#[test]
fn visibility_extension_checks_payload_types_hosts_and_strict_fields() {
    for payload in [
        json!(null),
        json!([true]),
        json!(true),
        json!({"visible": 0}),
    ] {
        let mut doc = visibility_document();
        doc["nodes"][1]["extensions"][VISIBILITY] = payload;
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            assert!(
                read(&doc, mode)
                    .unwrap_err()
                    .to_string()
                    .contains(VISIBILITY)
            );
        }
    }
    for (payload, expected) in [
        (json!({"visible": null}), "must be omitted instead of null"),
        (json!({"typo": false}), "unknown KHR_node_visibility field"),
    ] {
        let mut doc = visibility_document();
        doc["nodes"][1]["extensions"][VISIBILITY] = payload;
        let error = read(&doc, ImportMode::Strict).unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
        assert!(read(&doc, ImportMode::Lenient).unwrap().scene.nodes[0].visible);
    }
    let mut doc = visibility_document();
    doc["extensions"][VISIBILITY] = json!({"visible": false});
    assert!(
        read(&doc, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("invalid host")
    );
    assert!(
        read(&doc, ImportMode::Lenient)
            .unwrap()
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "gltf-extension-host")
    );
}

#[test]
fn visibility_pointer_checks_authored_parent_interpolation_and_accessor_encoding() {
    let mut doc = visibility_document();
    doc["nodes"][1]["extensions"]
        .as_object_mut()
        .unwrap()
        .remove(VISIBILITY);
    assert!(
        read(&doc, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("no authored parent object")
    );

    for interpolation in [Some("LINEAR"), Some("CUBICSPLINE"), None] {
        let mut doc = visibility_document();
        let sampler = doc["animations"][0]["samplers"][0].as_object_mut().unwrap();
        sampler.remove("interpolation");
        if let Some(interpolation) = interpolation {
            sampler.insert("interpolation".into(), json!(interpolation));
        }
        assert!(
            read(&doc, ImportMode::Strict)
                .unwrap_err()
                .to_string()
                .contains("require STEP")
        );
    }
    for (key, value) in [
        ("componentType", json!(5120)),
        ("componentType", json!(5126)),
        ("type", json!("VEC2")),
        ("count", json!(1)),
    ] {
        let mut doc = visibility_document();
        let accessor = doc["accessors"].as_array_mut().unwrap().last_mut().unwrap();
        accessor[key] = value;
        assert!(
            read(&doc, ImportMode::Strict)
                .unwrap_err()
                .to_string()
                .contains("SCALAR UNSIGNED_BYTE")
        );
    }
}

fn core_node_pointer_document() -> Value {
    let mut doc = document();
    doc["meshes"][1]["primitives"][0]["targets"] = json!([{"POSITION": 0}, {"POSITION": 0}]);
    let translation = output(&mut doc, &[0, 127, 129, 127, 0, 0], "VEC3", 5120, 2);
    let rotation = output(&mut doc, &[0, 0, 0, 255, 0, 0, 180, 180], "VEC4", 5121, 2);
    let scale = output(&mut doc, &[1, 1, 1, 2, 2, 2], "VEC3", 5121, 2);
    let weights = output(&mut doc, &[0, 0, 255, 255, 0, 128, 0, 0], "SCALAR", 5123, 4);
    for accessor in [translation, rotation, weights] {
        doc["accessors"][accessor]["normalized"] = json!(true);
    }
    let channels: Vec<_> = ["translation", "rotation", "scale", "weights"]
        .into_iter()
        .enumerate()
        .map(|(sampler, path)| channel(&format!("/nodes/1/{path}"), sampler))
        .collect();
    doc["animations"][0] = json!({
        "samplers": ([translation, rotation, scale, weights].map(|output| json!({"input": 1, "output": output}))),
        "channels": channels
    });
    doc
}

#[test]
fn core_node_pointers_project_to_native_channels_and_decode_integer_values() {
    let mut doc = core_node_pointer_document();
    let report = read(&doc, ImportMode::Strict).unwrap();
    assert!(report.diagnostics.is_empty());
    let keys = &report.scene.animations[0].channels;
    let node = NodeId(0);
    assert_eq!(
        keys.iter()
            .map(|key| key.target.clone())
            .collect::<Vec<_>>(),
        [
            AnimationTarget::NodeTranslation(node),
            AnimationTarget::NodeRotation(node),
            AnimationTarget::NodeScale(node),
            AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0)),
        ]
    );
    assert_eq!(
        keys[0].values,
        AnimationValues::Vec3(vec![[0.0, 1.0, -1.0], [1.0, 0.0, 0.0]])
    );
    assert_eq!(
        keys[1].values,
        AnimationValues::Quat(vec![
            [0.0, 0.0, 0.0, 1.0],
            [
                0.0,
                0.0,
                std::f32::consts::FRAC_1_SQRT_2,
                std::f32::consts::FRAC_1_SQRT_2
            ]
        ])
    );
    assert_eq!(
        keys[2].values,
        AnimationValues::Vec3(vec![[1.0; 3], [2.0; 3]])
    );
    assert_eq!(
        keys[3].values,
        AnimationValues::MorphWeights {
            target_count: 2,
            values: vec![0.0, 1.0, 32768.0 / 65535.0, 0.0]
        }
    );

    let weights = doc["animations"][0]["samplers"][3]["output"]
        .as_u64()
        .unwrap() as usize;
    doc["accessors"][weights]["count"] = json!(2);
    assert!(
        read(&doc, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("incompatible format or count")
    );
    doc["accessors"][weights]["count"] = json!(4);
    doc["nodes"][1]["matrix"] = json!([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
    assert!(
        read(&doc, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("matrix-authored node")
    );
}

#[test]
fn core_node_and_pointer_aliases_are_duplicates_in_both_orders_and_modes() {
    for (sampler, path) in ["translation", "rotation", "scale", "weights"]
        .into_iter()
        .enumerate()
    {
        let mut doc = core_node_pointer_document();
        doc.as_object_mut().unwrap().remove("extensionsRequired");
        let core = json!({"sampler": sampler, "target": {"node": 1, "path": path}});
        let pointer = channel(&format!("/nodes/1/{path}"), sampler);
        for channels in [
            json!([core, pointer]),
            json!([pointer, core]),
            json!([pointer, pointer]),
        ] {
            doc["animations"][0]["channels"] = channels;
            for mode in [ImportMode::Strict, ImportMode::Lenient] {
                assert!(
                    read(&doc, mode)
                        .unwrap_err()
                        .to_string()
                        .contains("same property twice")
                );
            }
        }
    }
}
