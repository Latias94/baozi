use baozi_core::{
    AnimationInterpolation, AnimationTarget, AnimationValues, AuthoredTransform, Axis, CameraId,
    CameraProjection, LightId, LightKind, Mat4, MeshInstanceId, MetadataValue, NodeId,
};
use baozi_import::{ImportLimits, ImportMode};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;

use super::{importer, point_document, read};

#[test]
fn skin_references_stay_inside_the_declared_scene() {
    let mut doc = point_document();
    doc["scene"] = json!(1);
    doc["scenes"] = json!([{"nodes":[1]}, {"nodes":[0]}]);
    doc["nodes"] = json!([{"mesh":0, "skin":0, "children":[2]}, {}, {}]);
    doc["skins"] = json!([{"joints":[2], "skeleton":2}]);

    let scene = read(&importer(), &doc).unwrap().scene;
    assert_eq!(scene.nodes.len(), 2);
    assert_eq!(scene.nodes[1].parent, Some(NodeId(0)));
    assert_eq!(scene.skins[0].joints, [NodeId(1)]);
    assert_eq!(scene.skins[0].skeleton, Some(NodeId(1)));
    assert_eq!(scene.skins[0].inverse_bind_matrices, [Mat4::IDENTITY]);

    for skin in [json!({"joints":[1]}), json!({"joints":[2], "skeleton":1})] {
        doc["skins"][0] = skin;
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            let error = read(&importer().with_mode(mode), &doc).unwrap_err();
            assert!(
                error.to_string().contains("outside the selected scene"),
                "{error}"
            );
        }
    }
}

#[test]
fn graph_checks_omitted_nodes_and_bounds_projection_depth() {
    let mut doc = json!({"asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}]});
    for nodes in [
        json!([{}, {"children":[2]}, {"children":[1]}]),
        json!([{}, {"children":[3]}, {"children":[3]}, {}]),
        json!([{}, {"children":[2,2]}, {}]),
    ] {
        doc["nodes"] = nodes;
        assert!(read(&importer(), &doc).is_err());
    }
    doc["nodes"] = json!([{}, {"children":[2]}, {"children":[3]}, {}]);
    let limited = importer().with_limits(ImportLimits {
        max_depth: 2,
        ..Default::default()
    });
    assert!(read(&limited, &doc).is_ok());
    doc.as_object_mut().unwrap().remove("scene");
    doc.as_object_mut().unwrap().remove("scenes");
    assert!(read(&limited, &doc).is_err());
    let scene = read(&importer(), &doc).unwrap().scene;
    assert_eq!(scene.roots, [NodeId(0), NodeId(1)]);
    assert_eq!(scene.nodes[3].parent, Some(NodeId(2)));
}

#[test]
fn mixed_animation_keeps_declared_duration_without_reading_omitted_payload() {
    let mut doc = json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[2]}, {"nodes":[0]}],
        "nodes":[{}, {}, {}],
        "buffers":[{"uri":"omitted.bin", "byteLength":32}],
        "bufferViews":[{"buffer":0,"byteLength":8}, {"buffer":0,"byteOffset":8,"byteLength":24}],
        "accessors":[
            {"count":1,"type":"SCALAR","componentType":5126,"min":[0],"max":[0]},
            {"count":1,"type":"VEC3","componentType":5126},
            {"bufferView":0,"count":2,"type":"SCALAR","componentType":5126,"min":[0],"max":[9]},
            {"bufferView":1,"count":2,"type":"VEC3","componentType":5126}
        ],
        "animations":[
            {"name":"mixed", "samplers":[{"input":0,"output":1,"interpolation":"STEP"}, {"input":2,"output":3}],
             "channels":[{"sampler":1,"target":{"node":0,"path":"translation"}}, {"sampler":0,"target":{"node":2,"path":"translation"}}]},
            {"name":"omitted", "samplers":[{"input":2,"output":3}],
             "channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}
        ]
    });
    let strict = importer().with_mode(ImportMode::Strict);
    let error = read(&strict, &doc).unwrap_err();
    assert!(
        error.to_string().contains("outside the selected scene"),
        "{error}"
    );

    let report = read(&importer(), &doc).unwrap();
    assert_eq!(report.loaded_assets.len(), 1);
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf-animation-scope");
    let [clip] = report.scene.animations.as_slice() else {
        panic!("expected one retained clip")
    };
    assert_eq!(clip.duration, 9.0);
    let [channel] = clip.channels.as_slice() else {
        panic!("expected one retained channel")
    };
    assert_eq!(channel.target, AnimationTarget::NodeTranslation(NodeId(0)));
    assert_eq!(channel.interpolation, AnimationInterpolation::Step);
    assert_eq!(channel.timestamps, [0.0]);

    doc["animations"].as_array_mut().unwrap().remove(0);
    let report = read(&strict, &doc).unwrap();
    assert!(report.scene.animations.is_empty());
    assert!(report.diagnostics.is_empty());
}

#[test]
fn cubic_quaternions_repair_samples_and_keep_derivatives_and_morph_groups() {
    let mut doc = point_document();
    doc["meshes"][0]["primitives"][0]["targets"] = json!([{"POSITION":0}, {"POSITION":0}]);
    let rotation: [[f32; 4]; 6] = [
        [2.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 2.0],
        [0.0, 3.0, 0.0, 0.0],
        [4.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, -2.0, 0.0],
        [0.0, 0.0, 5.0, 0.0],
    ];
    let weights: [f32; 12] = [
        -1.0, 2.0, 0.0, 1.0, -4.0, 3.0, -6.0, 5.0, 1.0, 0.0, -8.0, 7.0,
    ];
    let binary: Vec<_> = [0.0f32, 2.0]
        .into_iter()
        .chain(rotation.into_iter().flatten())
        .chain(weights)
        .flat_map(f32::to_le_bytes)
        .collect();
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(&binary)
    );
    doc["buffers"] = json!([{"uri":uri, "byteLength":binary.len()}]);
    doc["bufferViews"] = json!([
        {"buffer":0,"byteLength":8}, {"buffer":0,"byteOffset":8,"byteLength":96},
        {"buffer":0,"byteOffset":104,"byteLength":48}
    ]);
    doc["accessors"].as_array_mut().unwrap().extend([
        json!({"bufferView":0,"count":2,"type":"SCALAR","componentType":5126,"min":[0],"max":[2]}),
        json!({"bufferView":1,"count":6,"type":"VEC4","componentType":5126}),
        json!({"bufferView":2,"count":12,"type":"SCALAR","componentType":5126}),
    ]);
    doc["animations"] = json!([{
        "samplers":[{"input":1,"output":2,"interpolation":"CUBICSPLINE"}, {"input":1,"output":3,"interpolation":"CUBICSPLINE"}],
        "channels":[{"sampler":0,"target":{"node":0,"path":"rotation"}}, {"sampler":1,"target":{"node":0,"path":"weights"}}]
    }]);
    let report = read(&importer(), &doc).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diag| diag.code == "gltf-animation-rotation")
    );
    let clip = &report.scene.animations[0];
    assert_eq!(clip.duration, 2.0);
    let [rotation_channel, morph_channel] = clip.channels.as_slice() else {
        panic!("expected rotation and morph channels")
    };
    let mut expected = rotation;
    expected[1][3] = 1.0;
    expected[4][2] = -1.0;
    assert_eq!(
        rotation_channel.interpolation,
        AnimationInterpolation::CubicSpline
    );
    assert_eq!(
        rotation_channel.values,
        AnimationValues::Quat(expected.into())
    );
    assert_eq!(
        morph_channel.target,
        AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0))
    );
    assert_eq!(
        morph_channel.values,
        AnimationValues::MorphWeights {
            target_count: 2,
            values: weights.into()
        }
    );
    let error = read(&importer().with_mode(ImportMode::Strict), &doc).unwrap_err();
    assert!(
        error.to_string().contains("finite unit quaternion"),
        "{error}"
    );
}

#[test]
fn selected_camera_and_light_preserve_authored_values_and_share_definitions() {
    let doc = json!({
        "asset":{"version":"2.0"}, "extensionsUsed":["KHR_lights_punctual"],
        "scenes":[{"nodes":[1,0]}],
        "nodes":[
            {"camera":1,"rotation":[-0.0,0,0,0.9999],"extensions":{"KHR_lights_punctual":{"light":1},"VENDOR_node":{"label":"camera"}}},
            {"camera":1,"extensions":{"KHR_lights_punctual":{"light":1}}}
        ],
        "cameras":[{"type":"orthographic"}, {"type":"perspective","perspective":{"yfov":0.75,"znear":0.25}}],
        "extensions":{"KHR_lights_punctual":{"lights":[{"type":"unused"},
            {"type":"spot","spot":{"innerConeAngle":0.25,"outerConeAngle":0.75},"color":[0.125,0.5,1],"range":12,"intensity":3}
        ]}}
    });
    let scene = read(&importer(), &doc).unwrap().scene;
    assert_eq!(scene.roots, [NodeId(1), NodeId(0)]);
    assert_eq!(scene.cameras.len(), 1);
    assert_eq!(scene.lights.len(), 1);
    for node in &scene.nodes {
        assert_eq!(node.cameras, [CameraId(0)]);
        assert_eq!(node.lights, [LightId(0)]);
    }
    let AuthoredTransform::Trs { rotation, .. } = scene.nodes[0].transform else {
        panic!("expected authored TRS")
    };
    assert_eq!(
        rotation.to_array().map(f32::to_bits),
        [-0.0f32, 0.0, 0.0, 0.9999].map(f32::to_bits)
    );
    assert!(
        matches!(scene.nodes[0].metadata.get("VENDOR_node"), Some(MetadataValue::String(raw)) if raw.contains("camera"))
    );
    assert_eq!(scene.cameras[0].local_axes.forward, Axis::NegZ);
    assert_eq!(
        scene.cameras[0].projection,
        CameraProjection::Perspective {
            yfov: 0.75,
            znear: 0.25,
            aspect_ratio: None,
            zfar: None,
        }
    );
    assert_eq!(
        scene.lights[0].kind,
        LightKind::Spot {
            range: Some(12.0),
            inner_cone_angle: 0.25,
            outer_cone_angle: 0.75,
        }
    );
    assert_eq!(scene.lights[0].color, [0.125, 0.5, 1.0]);
    assert_eq!(scene.lights[0].intensity, 3.0);
}

#[test]
fn signed_orthographic_magnification_preserves_reflected_axes() {
    let doc = json!({
        "asset":{"version":"2.0"}, "nodes":[{"camera":0}],
        "cameras":[{"type":"orthographic", "orthographic":{"xmag":-2,"ymag":-3,"znear":-0.0,"zfar":10}}]
    });
    let scene = read(&importer(), &doc).unwrap().scene;
    let camera = &scene.cameras[0];
    let CameraProjection::Orthographic {
        xmag,
        ymag,
        znear,
        zfar,
    } = camera.projection
    else {
        panic!("expected an orthographic camera");
    };
    assert_eq!([xmag, ymag, zfar], [2.0, 3.0, 10.0]);
    assert_eq!(znear.to_bits(), 0.0f32.to_bits());
    assert_eq!(camera.local_axes.right, Axis::NegX);
    assert_eq!(camera.local_axes.up, Axis::NegY);
    assert_eq!(camera.local_axes.forward, Axis::NegZ);
}
