use baozi_core::{
    AnimationChannel, AnimationClip, AnimationExtrapolation, AnimationInterpolation,
    AnimationTarget, AnimationValues, Camera, Light, LightId, LightKind, LogicalMesh, Mat4,
    MaterialVariant, MeshId, MeshInstance, MeshInstanceId, MetadataValue, MorphTargetDeltas,
    MorphTargetInfo, Node, NodeId, Primitive, Scene, SceneSpace, Skin, TopologyKind,
};
use baozi_export::{ExportErrorKind, ExportMode, Exporter};
use baozi_format_gltf::GltfImporter;
use baozi_import::{FormatRegistry, ImportMode, Importer};
use serde_json::{Value, json};

fn importer(mode: ImportMode) -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter).unwrap();
    Importer::new(formats).with_mode(mode)
}

fn assert_strict_loss(scene: &Scene, code: &str) {
    let mut bytes = Vec::new();
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_writer("scene.gltf", scene, &mut bytes)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::UnsupportedFeature { code: actual, .. } if *actual == code),
        "{error:?}"
    );
    assert!(bytes.is_empty());
}

#[test]
fn lenient_spot_cones_remain_ordered_at_the_smallest_positive_angle() {
    for outer in [f32::from_bits(1), 0.5] {
        let scene = Scene {
            space: SceneSpace::GLTF,
            roots: vec![NodeId(0)],
            nodes: vec![Node {
                lights: vec![LightId(0)],
                ..Node::default()
            }],
            lights: vec![Light {
                kind: LightKind::Spot {
                    range: None,
                    inner_cone_angle: outer,
                    outer_cone_angle: outer,
                },
                ..Light::default()
            }],
            ..Scene::default()
        };
        assert_strict_loss(&scene, "gltf.light_cone");
        let (bytes, report) = Exporter::default()
            .export_to_bytes("scene.gltf", &scene)
            .unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "gltf.light_cone");
        let copy = importer(ImportMode::Strict)
            .read_bytes("scene.gltf", &bytes)
            .unwrap()
            .scene;
        assert_eq!(
            copy.lights[0].kind,
            LightKind::Spot {
                range: None,
                inner_cone_angle: outer.next_down(),
                outer_cone_angle: outer,
            }
        );
    }
}

#[test]
fn gltf_reports_entity_extensions_and_preserves_same_named_extras() {
    let source = br#"{
        "asset":{"version":"2.0"}, "extensionsUsed":["VENDOR_feature"], "scene":0,
        "scenes":[{"nodes":[0]}], "nodes":[{
            "extensions":{"VENDOR_feature":{"unsafeIndex":3}},
            "extras":{"VENDOR_feature":true}
        }]
    }"#;
    let mut scene = importer(ImportMode::Lenient)
        .read_bytes("scene.gltf", source)
        .unwrap()
        .scene;
    assert_strict_loss(&scene, "gltf.extension_metadata");

    let metadata = scene.nodes[0].metadata.clone();
    scene
        .metadata
        .insert("gltf.scene".into(), MetadataValue::Map(metadata.clone()));
    scene.material_variants.push(MaterialVariant {
        metadata: metadata.clone(),
        ..Default::default()
    });
    scene.cameras.push(Camera {
        metadata: metadata.clone(),
        ..Default::default()
    });
    scene.lights.push(Light {
        metadata: metadata.clone(),
        ..Default::default()
    });
    scene.skins.push(Skin {
        joints: vec![NodeId(0)],
        inverse_bind_matrices: vec![Mat4::IDENTITY],
        metadata: metadata.clone(),
        ..Default::default()
    });
    scene.nodes[0].mesh_instances.push(MeshInstanceId(0));
    scene.mesh_instances.push(MeshInstance {
        node: NodeId(0),
        mesh: MeshId(0),
        instance_transforms: None,
        skin: None,
        morph_weights: None,
        metadata: metadata.clone(),
    });
    scene.meshes.push(LogicalMesh {
        primitives: vec![Primitive {
            topology: TopologyKind::Points,
            positions: vec![[0.0f32; 3]].into(),
            morph_deltas: vec![MorphTargetDeltas::default()],
            metadata: metadata.clone(),
            ..Default::default()
        }],
        morph_targets: vec![MorphTargetInfo {
            metadata: metadata.clone(),
            ..Default::default()
        }],
        default_morph_weights: vec![0.0],
        metadata: metadata.clone(),
        ..Default::default()
    });
    scene.animations.push(AnimationClip {
        channels: vec![AnimationChannel {
            target: AnimationTarget::NodeTranslation(NodeId(0)),
            interpolation: AnimationInterpolation::Step,
            extrapolation: AnimationExtrapolation::Clamp,
            timestamps: vec![0.0],
            values: AnimationValues::Vec3(vec![[0.0; 3]]),
        }],
        metadata,
        ..Default::default()
    });

    let (bytes, report) = Exporter::default()
        .export_to_bytes("scene.gltf", &scene)
        .unwrap();
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    let hosts = [
        "/scenes/0",
        "/nodes/0",
        "/cameras/0",
        "/extensions/KHR_lights_punctual/lights/0",
        "/skins/0",
        "/meshes/0",
        "/meshes/0/primitives/0",
        "/meshes/0/extras/baoziMorphTargetMetadata/0",
        "/nodes/0/extras/baoziInstanceMetadata",
        "/animations/0",
        "/extensions/KHR_materials_variants/variants/0",
    ];
    assert_eq!(report.diagnostics.len(), hosts.len());
    assert!(report.diagnostics.iter().all(|diagnostic| {
        diagnostic.code == "gltf.extension_metadata"
            && diagnostic.message.contains("VENDOR_feature")
    }));
    for host in hosts {
        let entity = doc.pointer(host).unwrap_or_else(|| panic!("{host}"));
        assert_eq!(entity["extras"]["VENDOR_feature"], true, "{host}");
        assert!(entity.get("extensions").is_none(), "{host}");
    }
    assert_eq!(
        doc["extensionsUsed"],
        json!(["KHR_lights_punctual", "KHR_materials_variants"])
    );
}

#[test]
fn lenient_vrm_omits_null_fields_and_reports_nested_extensions() {
    let expression_extras = json!({"items": [{"extensions": {"VENDOR_data": null}}, null]});
    let source = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [1]}],
        "nodes": [
            {},
            {"name": "Hips", "children": [2]},
            {"name": "Head", "extensions": {"VRMC_node_constraint": {
                "specVersion": "1.0",
                "constraint": {
                    "roll": null,
                    "rotation": {"source": 1, "weight": null, "extensions": {"VENDOR_constraint": {}}}
                }
            }}}
        ],
        "extensionsUsed": ["VRMC_vrm", "VRMC_springBone", "VRMC_node_constraint"],
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "meta": {
                    "name": "Avatar", "authors": ["Baozi"], "licenseUrl": "https://vrm.dev/licenses/1.0/",
                    "thumbnailImage": null
                },
                "humanoid": {"humanBones": {"hips": {"node": 1}, "head": {"node": 2}}},
                "expressions": {"custom": {
                    "extensions": {"isBinary": true, "extensions": {"KHR_materials_unlit": {}}},
                    "extras": {"overrideBlink": "block", "extras": expression_extras, "extensions": {"VENDOR_expression": {}}}
                }}
            },
            "VRMC_springBone": {
                "specVersion": "1.0",
                "springs": [{
                    "center": null,
                    "joints": [{"node": 2, "extras": null, "extensions": null}]
                }]
            }
        }
    });
    let scene = importer(ImportMode::Lenient)
        .read_bytes("avatar.gltf", &serde_json::to_vec(&source).unwrap())
        .unwrap()
        .scene;
    assert_strict_loss(&scene, "gltf.extension_metadata");

    let (bytes, report) = Exporter::default()
        .export_to_bytes("avatar.gltf", &scene)
        .unwrap();
    let extensions = ["VRMC_vrm", "VRMC_springBone", "VRMC_node_constraint"];
    assert_eq!(report.diagnostics.len(), extensions.len(), "{report:?}");
    for extension in extensions {
        assert!(report.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "gltf.extension_metadata" && diagnostic.message.contains(extension)
        }));
    }

    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    let avatar = &doc["extensions"]["VRMC_vrm"];
    assert!(avatar["meta"].get("thumbnailImage").is_none());
    assert_eq!(
        avatar.pointer("/humanoid/humanBones/head/node"),
        Some(&json!(1))
    );
    assert_eq!(
        avatar.pointer("/expressions/custom"),
        Some(&json!({
            "extensions": {"isBinary": true},
            "extras": {"overrideBlink": "block", "extras": expression_extras}
        }))
    );
    assert_eq!(
        doc.pointer("/extensions/VRMC_springBone/springs"),
        Some(&json!([{"joints": [{"node": 1, "extras": null}]}]))
    );
    assert_eq!(
        doc.pointer("/nodes/1/extensions/VRMC_node_constraint/constraint"),
        Some(&json!({"rotation": {"source": 0}}))
    );
    importer(ImportMode::Strict)
        .read_bytes("avatar.gltf", &bytes)
        .unwrap();
}

#[test]
fn vrm_reports_null_array_elements_and_omits_the_containing_fields() {
    let source = br#"{
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"children": [1]}, {}], "extensionsUsed": ["VRMC_springBone"],
        "extensions": {"VRMC_springBone": {
            "specVersion": "1.0",
            "samples": [1, null, 2],
            "table": [[1, null], [2, 3]],
            "springs": [{"joints": [
                {"node": 0, "details": {"samples": [null], "valid": [1, 2]}},
                {"node": 1, "extras": {"samples": [1, null, 2]}}
            ]}]
        }}
    }"#;
    let scene = importer(ImportMode::Lenient)
        .read_bytes("springs.gltf", source)
        .unwrap()
        .scene;
    let (bytes, report) = Exporter::default()
        .export_to_bytes("springs.gltf", &scene)
        .unwrap();
    importer(ImportMode::Strict)
        .read_bytes("springs.gltf", &bytes)
        .unwrap();
    assert_strict_loss(&scene, "gltf.vrm_null_array");
    assert_eq!(report.diagnostics.len(), 1, "{report:?}");
    assert_eq!(report.diagnostics[0].code, "gltf.vrm_null_array");

    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        doc["extensions"]["VRMC_springBone"],
        json!({
            "specVersion": "1.0",
            "springs": [{"joints": [
                {"node": 0, "details": {"valid": [1, 2]}},
                {"node": 1, "extras": {"samples": [1, null, 2]}}
            ]}]
        })
    );
}
