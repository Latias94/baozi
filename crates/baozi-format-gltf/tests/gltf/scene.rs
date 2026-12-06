use baozi_core::{
    AnimationClipId, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AnimationValues, AuthoredTransform, Axis, CameraId, CameraProjection, LightId, LightKind, Mat4,
    MeshInstanceId, MetadataValue, NodeId, Quat,
};
use baozi_format_gltf::{
    GltfOptions, GltfSceneSelection, GltfStrictPreset, GltfStrictTolerances,
    animation_source_index, unique_animation_name,
};
use baozi_import::{DiagnosticSubject, ImportErrorKind, ImportLimits, ImportMode};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::{exact_importer, importer, point_document, read};

#[test]
fn strict_rejects_sheared_node_matrices_and_lenient_preserves_them() {
    let matrix = [
        1.0, 0.0, 0.0, 0.0, 0.5, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 7.0, 8.0, 9.0, 1.0,
    ];
    let doc = json!({
        "asset":{"version":"2.0"}, "scenes":[{"nodes":[0]}], "nodes":[{"matrix":matrix}]
    });
    let error = read(&importer().with_mode(ImportMode::Strict), &doc).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    assert!(error.to_string().contains("not decomposable to TRS"));

    let report = read(&importer().with_mode(ImportMode::Lenient), &doc).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf-node-matrix-non-trs");
    assert_eq!(
        report.scene.nodes[0].transform,
        AuthoredTransform::Matrix(Mat4::from(matrix))
    );
    report.scene.validate().unwrap();

    let mut doc = doc;
    doc["nodes"] = json!([{}, {"matrix": matrix}]);
    doc["scenes"][0]["nodes"] = json!([1]);
    let report = read(&importer().with_mode(ImportMode::Lenient), &doc).unwrap();
    assert_eq!(report.scene.nodes.len(), 1);
    assert_eq!(
        report.diagnostics[0].subject,
        Some(DiagnosticSubject::Node { node: 1 })
    );
    let error = read(&importer().with_mode(ImportMode::Strict), &doc).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("node 1 matrix is not decomposable to TRS")
    );
}

#[test]
fn zero_scale_matrix_is_rejected_in_strict_and_retained_in_lenient() {
    let matrix = [
        0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.0, 7.0, 8.0, 9.0, 1.0,
    ];
    let doc = json!({
        "asset":{"version":"2.0"}, "scenes":[{"nodes":[0]}], "nodes":[{"matrix":matrix}]
    });
    let strict = importer().with_mode(ImportMode::Strict);
    let error = read(&strict, &doc).unwrap_err();
    assert!(error.to_string().contains("zero scale column"), "{error}");
    let report = read(&importer().with_mode(ImportMode::Lenient), &doc).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf-node-matrix-non-trs");
    assert_eq!(
        report.scene.nodes[0].transform,
        AuthoredTransform::Matrix(Mat4::from(matrix))
    );

    let mut unselected = doc;
    unselected["nodes"] = json!([{}, {"matrix": matrix}]);
    let error = read(&strict, &unselected).unwrap_err();
    assert!(error.to_string().contains("node 1 matrix"), "{error}");
}

#[test]
fn strict_matrix_orthogonality_override_preserves_bounded_authored_shear() {
    let mut matrix = [
        100.0_f32, 0.0, 0.0, 0.0, 1e-4, 10.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 7.0, 8.0, 9.0, 1.0,
    ];
    let document = |matrix| json!({"asset":{"version":"2.0"}, "nodes":[{"matrix":matrix}]});
    let strict = importer().with_mode(ImportMode::Strict);
    for configured in [&strict, &exact_importer()] {
        let error = read(configured, &document(matrix)).unwrap_err();
        assert!(
            error.to_string().contains("not decomposable to TRS"),
            "{error}"
        );
    }
    let configured = strict.with_option(GltfOptions::default().with_strict_tolerances(
        GltfStrictTolerances::exact().with_matrix_orthogonality_tolerance(2e-5),
    ));
    let report = read(&configured, &document(matrix)).unwrap();
    assert_eq!(
        report.scene.nodes[0].transform,
        AuthoredTransform::Matrix(Mat4::from(matrix))
    );
    assert_eq!(report.diagnostics[0].code, "gltf-node-matrix-non-trs");

    matrix[4] = 0.5;
    assert!(read(&configured, &document(matrix)).is_err());
    matrix[4..8].fill(0.0);
    let error = read(&configured, &document(matrix)).unwrap_err();
    assert!(error.to_string().contains("zero scale column"), "{error}");
    matrix[5] = 1.0;
    matrix[7] = 1e-7;
    let error = read(&configured, &document(matrix)).unwrap_err();
    assert!(error.to_string().contains("finite and affine"), "{error}");
}

#[test]
fn khronos_node_rotation_uses_bounded_length_repair_and_authored_component_limits() {
    let doc = |w: f64| json!({"asset":{"version":"2.0"}, "nodes":[{"rotation":[0,0,0,w]}]});
    let exact = exact_importer();
    let strict = importer().with_mode(ImportMode::Strict);
    assert!(read(&exact, &doc(0.994)).is_err());
    let report = read(&strict, &doc(0.994)).unwrap();
    let AuthoredTransform::Trs { rotation, .. } = report.scene.nodes[0].transform else {
        panic!("expected node TRS");
    };
    assert_eq!(rotation, Quat::IDENTITY);
    assert_eq!(report.diagnostics[0].code, "gltf-node-rotation");
    assert_eq!(
        report.diagnostics[0].subject,
        Some(DiagnosticSubject::Node { node: 0 })
    );
    for w in [0.992, 0.0] {
        let error = read(&strict, &doc(w)).unwrap_err();
        assert!(
            error.to_string().contains("finite unit quaternion"),
            "{error}"
        );
    }

    let bounds_only = importer().with_mode(ImportMode::Strict).with_option(
        GltfOptions::default().with_strict_tolerances(
            GltfStrictTolerances::exact().with_node_rotation_component_bounds(true),
        ),
    );
    for w in [1.000_000_1, -1.000_000_01] {
        assert!(read(&exact, &doc(w)).is_ok());
        for configured in [&strict, &bounds_only] {
            let error = read(configured, &doc(w)).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("rotation components must be in [-1, 1]"),
                "{error}"
            );
        }
    }
    assert!(read(&exact, &doc(1e39)).is_err());
}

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
fn skin_decodes_only_the_required_inverse_bind_prefix() {
    let mut doc = point_document();
    doc["scenes"][0]["nodes"] = json!([0, 1, 2]);
    doc["nodes"] = json!([{"mesh":0, "skin":0}, {}, {}]);
    doc["skins"] = json!([{"joints":[1], "inverseBindMatrices":1}]);

    let mut bind = [0.0f32; 16];
    for diagonal in [0, 5, 10, 15] {
        bind[diagonal] = 1.0;
    }
    bind[12] = 2.0;
    let binary: Vec<_> = bind
        .into_iter()
        .chain([f32::NAN; 16])
        .flat_map(f32::to_le_bytes)
        .chain([0, 1, 0, 2])
        .collect();
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(&binary)
    );
    doc["buffers"] = json!([{"uri":uri, "byteLength":binary.len()}]);
    doc["bufferViews"] = json!([
        {"buffer":0,"byteLength":128}, {"buffer":0,"byteOffset":128,"byteLength":4}
    ]);
    let dense = json!({"bufferView":0,"componentType":5126,"type":"MAT4","count":2});
    let sparse = json!({
        "componentType":5126,"type":"MAT4","count":2,
        "sparse":{"count":2,"indices":{"bufferView":1,"componentType":5121},"values":{"bufferView":0}}
    });
    doc["accessors"].as_array_mut().unwrap().push(dense.clone());
    let strict = importer().with_mode(ImportMode::Strict);
    for accessor in [&dense, &sparse] {
        doc["accessors"][1] = accessor.clone();
        let scene = read(&strict, &doc).unwrap().scene;
        assert_eq!(scene.skins[0].inverse_bind_matrices, [Mat4::from(bind)]);
    }

    doc["accessors"][1]["sparse"]["indices"]["byteOffset"] = json!(2);
    let error = read(&strict, &doc).unwrap_err();
    assert!(error.to_string().contains("sparse indices"), "{error}");

    doc["accessors"][1] = dense;
    doc["accessors"][1]["count"] = json!(3);
    let error = read(&strict, &doc).unwrap_err();
    assert!(error.to_string().contains("accessor span"), "{error}");

    doc["accessors"][1]["count"] = json!(1);
    doc["skins"][0]["joints"] = json!([1, 2]);
    let error = read(&strict, &doc).unwrap_err();
    assert!(
        error.to_string().contains("fewer inverse bind matrices"),
        "{error}"
    );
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
    let limited = importer().with_limits(ImportLimits::default().with_max_depth(2));
    assert!(read(&limited, &doc).is_ok());
    doc.as_object_mut().unwrap().remove("scene");
    doc.as_object_mut().unwrap().remove("scenes");
    assert!(read(&limited, &doc).is_err());
    let scene = read(&importer(), &doc).unwrap().scene;
    assert_eq!(scene.roots, [NodeId(0), NodeId(1)]);
    assert_eq!(scene.nodes[3].parent, Some(NodeId(2)));
}

#[test]
fn animation_decode_limits_precede_opening_external_buffers() {
    let count = 128;
    let timestamp_bytes = count * size_of::<f64>();
    let value_bytes = count * size_of::<[f32; 3]>();
    let doc = json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}], "nodes":[{}],
        "buffers":[{"uri":"unavailable.bin","byteLength":value_bytes}],
        "bufferViews":[{"buffer":0,"byteLength":value_bytes}],
        "accessors":[
            {"bufferView":0,"count":count,"type":"SCALAR","componentType":5126,"min":[0],"max":[count-1]},
            {"bufferView":0,"count":count,"type":"VEC3","componentType":5126}
        ],
        "animations":[{"samplers":[{"input":0,"output":1}],
                       "channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}]
    });
    let times: Vec<_> = (0..count)
        .flat_map(|index| (index as f32).to_le_bytes())
        .collect();
    let mut inline_input = doc.clone();
    inline_input["buffers"].as_array_mut().unwrap().push(json!({
        "uri":format!("data:application/octet-stream;base64,{}", STANDARD.encode(&times)),
        "byteLength":times.len()
    }));
    inline_input["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "buffer":1,"byteLength":times.len()
        }));
    inline_input["accessors"][0]["bufferView"] = json!(1);

    for (input, allocated) in [
        (&doc, timestamp_bytes),
        (&inline_input, times.len() + timestamp_bytes + value_bytes),
    ] {
        let total = (serde_json::to_vec(input).unwrap().len() + allocated) as u64;
        let maximum = total - 1;
        let limited = importer()
            .with_mode(ImportMode::Strict)
            .with_limits(ImportLimits::default().with_max_total_bytes(maximum));
        let error = read(&limited, input).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded {
                resource: "glTF decoded bytes", maximum: limit, actual
            } if *limit == maximum && *actual == total),
            "{error}"
        );
    }
}

#[test]
fn animation_sampler_input_bounds_are_required_in_strict_mode() {
    let source = json!({
        "asset":{"version":"2.0"}, "scenes":[{"nodes":[0]}], "nodes":[{}, {}],
        "accessors":[
            {"count":1,"type":"SCALAR","componentType":5126,"min":[0],"max":[0]},
            {"count":1,"type":"VEC3","componentType":5126}
        ],
        "animations":[{"samplers":[{"input":0,"output":1}],
            "channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]}]
    });
    let strict = importer().with_mode(ImportMode::Strict);
    let report = read(&strict, &source).unwrap();
    assert!(report.diagnostics.is_empty());
    for missing in ["min", "max"] {
        let mut doc = source.clone();
        doc["accessors"][0].as_object_mut().unwrap().remove(missing);
        let error = read(&strict, &doc).unwrap_err();
        assert!(error.to_string().contains("missing min/max"), "{error}");
        let report = read(&importer(), &doc).unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "gltf-animation-input-bounds");
        assert_eq!(
            report.diagnostics[0].subject,
            Some(DiagnosticSubject::Animation {
                clip: 0,
                channel: None
            })
        );
        assert_eq!(report.scene.animations[0].channels[0].timestamps, [0.0]);

        doc["animations"][0]["channels"][0]["target"]["node"] = json!(1);
        let error = read(&strict, &doc).unwrap_err();
        assert!(error.to_string().contains("missing min/max"), "{error}");
    }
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
    assert_eq!(report.loaded_assets().count(), 1);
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
    assert_eq!(channel.extrapolation, AnimationExtrapolation::Clamp);
    assert_eq!(channel.timestamps, [0.0]);

    doc["animations"].as_array_mut().unwrap().remove(0);
    let report = read(&strict, &doc).unwrap();
    assert!(report.scene.animations.is_empty());
    assert!(report.diagnostics.is_empty());
}

#[test]
fn animation_name_uniqueness_counts_clips_outside_the_selected_scene() {
    let clip = |node, name: Option<&str>| {
        let mut animation = json!({
            "samplers":[{"input":0,"output":1}],
            "channels":[{"sampler":0,"target":{"node":node,"path":"translation"}}]
        });
        if let Some(name) = name {
            animation["name"] = json!(name);
        }
        animation
    };
    let doc = json!({
        "asset":{"version":"2.0"}, "scene":0,
        "scenes":[{"nodes":[0]}, {"nodes":[1]}], "nodes":[{}, {}],
        "accessors":[
            {"count":1,"type":"SCALAR","componentType":5126,"min":[0],"max":[0]},
            {"count":1,"type":"VEC3","componentType":5126}
        ],
        "animations":[
            clip(1, Some("Duplicate")), clip(0, Some("Unique")), clip(0, Some("Duplicate")),
            clip(0, Some("")), clip(0, None)
        ]
    });
    let importer = importer().with_mode(ImportMode::Strict);
    let mut scene = read(&importer, &doc).unwrap().scene;
    let clips: Vec<_> = scene
        .animations_iter()
        .map(|(id, clip)| {
            (
                animation_source_index(&scene, id),
                clip.name.as_deref(),
                unique_animation_name(&scene, id),
            )
        })
        .collect();
    assert_eq!(
        clips,
        [
            (Some(1), Some("Unique"), Some("Unique")),
            (Some(2), Some("Duplicate"), None),
            (Some(3), Some(""), None),
            (Some(4), None, None),
        ]
    );
    scene.animations[0].name = Some("Edited display name".into());
    assert_eq!(
        unique_animation_name(&scene, AnimationClipId(0)),
        Some("Unique")
    );
    scene.animations[0].source_index = None;
    assert_eq!(unique_animation_name(&scene, AnimationClipId(0)), None);
    assert_eq!(
        unique_animation_name(&scene, AnimationClipId(u32::MAX)),
        None
    );

    let other_scene = read(
        &importer
            .with_option(GltfOptions::default().with_scene_selection(GltfSceneSelection::Index(1))),
        &doc,
    )
    .unwrap()
    .scene;
    assert_eq!(other_scene.animations.len(), 1);
    assert_eq!(
        animation_source_index(&other_scene, AnimationClipId(0)),
        Some(0)
    );
    assert_eq!(
        unique_animation_name(&other_scene, AnimationClipId(0)),
        None
    );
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
        [0.0, 0.0, -1.0 + f32::EPSILON, 0.0],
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

fn quantized_rotation(
    component_type: u16,
    width: usize,
    interpolation: &str,
    rows: &[[i32; 4]],
) -> Value {
    rotation_animation(
        component_type,
        true,
        interpolation,
        rows.len(),
        rows.iter()
            .flatten()
            .flat_map(|value| value.to_le_bytes().into_iter().take(width)),
    )
}

fn rotation_animation(
    component_type: u16,
    normalized: bool,
    interpolation: &str,
    count: usize,
    bytes: impl IntoIterator<Item = u8>,
) -> Value {
    let binary: Vec<_> = [0.0f32, 1.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .chain(bytes)
        .collect();
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(&binary)
    );
    json!({
        "asset":{"version":"2.0"}, "nodes":[{}],
        "buffers":[{"uri":uri,"byteLength":binary.len()}],
        "bufferViews":[{"buffer":0,"byteLength":8},
            {"buffer":0,"byteOffset":8,"byteLength":binary.len()-8}],
        "accessors":[
            {"bufferView":0,"componentType":5126,"type":"SCALAR","count":2,"min":[0],"max":[1]},
            {"bufferView":1,"componentType":component_type,"type":"VEC4","count":count,"normalized":normalized}
        ],
        "animations":[{"samplers":[{"input":0,"output":1,"interpolation":interpolation}],
            "channels":[{"sampler":0,"target":{"node":0,"path":"rotation"}}]}]
    })
}

#[test]
fn khronos_animation_rotation_repairs_only_bounded_keys() {
    let exact = exact_importer();
    let strict = importer().with_mode(ImportMode::Strict);
    let build = |w, derivative| {
        let rows = [
            derivative,
            [0.0, 0.0, 0.0, w],
            [0.0; 4],
            [0.0; 4],
            [0.0, 0.0, 0.0, 1.0],
            derivative,
        ];
        rotation_animation(
            5126,
            false,
            "CUBICSPLINE",
            rows.len(),
            rows.into_iter().flatten().flat_map(f32::to_le_bytes),
        )
    };
    let derivative = [2.0, -3.0, 4.0, 5.0];
    let doc = build(0.994, derivative);
    assert!(read(&exact, &doc).is_err());
    let report = read(&strict, &doc).unwrap();
    let unit = [0.0, 0.0, 0.0, 1.0];
    assert_eq!(
        report.scene.animations[0].channels[0].values,
        AnimationValues::Quat(vec![derivative, unit, [0.0; 4], [0.0; 4], unit, derivative]),
    );
    assert_eq!(report.diagnostics[0].code, "gltf-animation-rotation");
    for w in [0.992, 0.0] {
        let error = read(&strict, &build(w, derivative)).unwrap_err();
        assert!(
            error.to_string().contains("finite unit quaternion"),
            "{error}"
        );
    }
    let error = read(&strict, &build(0.994, [f32::NAN, 0.0, 0.0, 0.0])).unwrap_err();
    assert!(error.to_string().contains("non-finite data"), "{error}");

    let quantized = quantized_rotation(5120, 1, "LINEAR", &[[64; 4], [0, 0, 0, 127]]);
    assert!(read(&exact, &quantized).unwrap().diagnostics.is_empty());
    let error = read(&strict, &quantized).unwrap_err();
    assert!(
        error.to_string().contains("finite unit quaternion"),
        "{error}"
    );
}

#[test]
fn khronos_validates_normalized_16_bit_rotation_keys_before_f32_rounding() {
    // These keys fall on opposite sides of the length threshold in glTF-Validator 2.0.0-dev.3.10.
    let signed = quantized_rotation(5122, 2, "LINEAR", &[[2071, 32449, 0, 0], [0, 0, 0, 32767]]);
    let unsigned = quantized_rotation(5123, 2, "LINEAR", &[[2952, 64964, 0, 0], [0, 0, 0, 65535]]);
    let khronos = importer()
        .with_mode(ImportMode::Strict)
        .with_gltf_strict_preset(GltfStrictPreset::KhronosValidator);
    let report = read(&khronos, &signed).unwrap();
    assert_eq!(
        report.scene.animations[0].channels[0].interpolation,
        AnimationInterpolation::Linear
    );
    assert_eq!(report.diagnostics[0].code, "gltf-animation-rotation");

    let exact = exact_importer();
    for (configured, document) in [
        (&khronos, &unsigned),
        (&exact, &signed),
        (&exact, &unsigned),
    ] {
        let error = read(configured, document).unwrap_err();
        assert!(
            error.to_string().contains("finite unit quaternion"),
            "{error}"
        );
    }
}

#[test]
fn quantized_cubic_rotations_normalize_only_keys_without_diagnostics() {
    let exact = exact_importer();
    let strict = importer().with_mode(ImportMode::Strict);
    let lenient = importer();
    for (component, width, divisor, sign) in [
        (5120, 1, 127, -1),
        (5121, 1, 255, 1),
        (5122, 2, 32767, -1),
        (5123, 2, 65535, 1),
    ] {
        let half = (divisor + 1) / 2;
        let key = [half, sign * half, half, sign * half];
        let tangent = [divisor, divisor, 0, 0];
        let doc = quantized_rotation(
            component,
            width,
            "CUBICSPLINE",
            &[tangent, key, [0; 4], [0; 4], key, tangent],
        );
        let unit = [0.5, sign as f32 * 0.5, 0.5, sign as f32 * 0.5];
        let derivative = [1.0, 1.0, 0.0, 0.0];
        let expected = [derivative, unit, [0.0; 4], [0.0; 4], unit, derivative];
        let report = read(&exact, &doc).unwrap();
        assert!(report.diagnostics.is_empty());
        assert_eq!(
            report.scene.animations[0].channels[0].values,
            AnimationValues::Quat(expected.into())
        );
        assert_eq!(read(&lenient, &doc).unwrap(), report);
        if component == 5120 {
            let error = read(&strict, &doc).unwrap_err();
            assert!(
                error.to_string().contains("finite unit quaternion"),
                "{error}"
            );
        } else {
            assert_eq!(read(&strict, &doc).unwrap(), report);
        }
    }
}

#[test]
fn rotations_outside_their_quantization_tolerance_keep_mode_diagnostics() {
    let exact = exact_importer();
    let strict = importer().with_mode(ImportMode::Strict);
    for (component, width, invalid, axis) in [
        (5121, 1, [128, 128, 128, 129], 255),
        (5123, 2, [32768, 32768, 32768, 32770], 65535),
        (5121, 1, [0; 4], 255),
    ] {
        let doc = quantized_rotation(component, width, "LINEAR", &[invalid, [0, 0, 0, axis]]);
        let error = read(&exact, &doc).unwrap_err();
        assert!(
            error.to_string().contains("finite unit quaternion"),
            "{error}"
        );
        let report = read(&importer().with_mode(ImportMode::Lenient), &doc).unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "gltf-animation-rotation");
        let AnimationValues::Quat(values) = &report.scene.animations[0].channels[0].values else {
            panic!("expected quaternion samples")
        };
        assert_eq!(values[1], [0.0, 0.0, 0.0, 1.0]);
        if invalid == [0; 4] {
            assert_eq!(values[0], values[1]);
            let error = read(&strict, &doc).unwrap_err();
            assert!(
                error.to_string().contains("finite unit quaternion"),
                "{error}"
            );
        } else {
            let squared_length = values[0].iter().map(|value| value * value).sum::<f32>();
            assert!((squared_length - 1.0).abs() <= 2.0 * f32::EPSILON);
            assert_eq!(read(&strict, &doc).unwrap(), report);
        }
    }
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
