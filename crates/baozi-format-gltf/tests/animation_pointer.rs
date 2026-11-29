use baozi_core::{AnimationPointerValue, AnimationTarget, AnimationValues, GltfAnimationPointer};
use baozi_format_gltf::GltfImporter;
use baozi_import::{FormatRegistry, ImportError, ImportMode, ImportReport, Importer};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const POINTER: &str = "KHR_animation_pointer";
const COLOR: &str = "/materials/1/pbrMetallicRoughness/baseColorFactor";
const OFFSET: &str =
    "/materials/1/pbrMetallicRoughness/baseColorTexture/extensions/KHR_texture_transform/offset";
const LIGHT: &str = "/extensions/KHR_lights_punctual/lights/2/intensity";
const CAMERA: &str = "/cameras/2/perspective/znear";

fn read(doc: &Value, mode: ImportMode) -> Result<ImportReport, ImportError> {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter).unwrap();
    Importer::new(formats)
        .with_mode(mode)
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
    assert!(
        read(&doc, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("no authored parent")
    );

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
    assert!(
        read(&doc, ImportMode::Strict)
            .unwrap_err()
            .to_string()
            .contains("same property twice")
    );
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
