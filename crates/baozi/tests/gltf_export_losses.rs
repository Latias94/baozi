#![cfg(all(feature = "export", feature = "format-vrm"))]

use baozi::export::{ExportErrorKind, ExportMode, Exporter};
use baozi_core::vrm::VrmSpecVersion;
use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    Camera, Light, LightId, LightKind, LogicalMesh, Mat4, MaterialVariant, MeshId, MeshInstance,
    MeshInstanceId, MetadataValue, MorphTargetDeltas, MorphTargetInfo, Node, NodeId, Primitive,
    Scene, SceneSpace, Skin, TopologyKind,
};
use baozi_format_gltf::GltfImporter;
use baozi_import::{FormatRegistry, ImportMode, Importer};
use serde_json::{Value, json};

fn importer(mode: ImportMode) -> Importer {
    let mut formats = FormatRegistry::new();
    formats.register(GltfImporter::default()).unwrap();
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
            nodes: vec![{
                let mut node = Node::default();
                node.lights = vec![LightId(0)];
                node
            }],
            lights: vec![{
                let mut light = Light::default();
                light.kind = LightKind::Spot {
                    range: None,
                    inner_cone_angle: outer,
                    outer_cone_angle: outer,
                };
                light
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
    scene.material_variants.push({
        let mut variant = MaterialVariant::default();
        variant.metadata = metadata.clone();
        variant
    });
    scene.cameras.push({
        let mut camera = Camera::default();
        camera.metadata = metadata.clone();
        camera
    });
    scene.lights.push({
        let mut light = Light::default();
        light.metadata = metadata.clone();
        light
    });
    scene.skins.push({
        let mut skin = Skin::new(vec![NodeId(0)], vec![Mat4::IDENTITY]);
        skin.metadata = metadata.clone();
        skin
    });
    scene.nodes[0].mesh_instances.push(MeshInstanceId(0));
    scene.mesh_instances.push({
        let mut instance = MeshInstance::new(MeshId(0), NodeId(0));
        instance.metadata = metadata.clone();
        instance
    });
    scene.meshes.push({
        let mut mesh = LogicalMesh::new(vec![{
            let mut primitive = Primitive::new(TopologyKind::Points, vec![[0.0f32; 3]].into());
            primitive.morph_deltas = vec![MorphTargetDeltas::default()];
            primitive.metadata = metadata.clone();
            primitive
        }]);
        mesh.morph_targets = vec![MorphTargetInfo::default().with_metadata(metadata.clone())];
        mesh.default_morph_weights = vec![0.0];
        mesh.metadata = metadata.clone();
        mesh
    });
    scene.animations.push({
        let mut clip = AnimationClip::new(
            0.0,
            vec![AnimationChannel::new(
                AnimationTarget::NodeTranslation(NodeId(0)),
                AnimationInterpolation::Step,
                vec![0.0],
                AnimationValues::Vec3(vec![[0.0; 3]]),
            )],
        );
        clip.metadata = metadata;
        clip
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
    let mut hips_children = vec![2usize];
    let mut nodes = vec![
        json!({}),
        json!({"name": "Hips", "children": []}),
        json!({"name": "Head", "extensions": {"VRMC_node_constraint": {
            "specVersion": "1.0",
            "constraint": {
                "roll": null,
                "rotation": {"source": 1, "weight": null, "extensions": {"VENDOR_constraint": {}}}
            }
        }}}),
    ];
    let mut human_bones = serde_json::Map::from_iter([
        ("hips".into(), json!({"node": 1})),
        ("head".into(), json!({"node": 2})),
    ]);
    for &bone in baozi::scene::vrm::VrmHumanoid::REQUIRED_V1_BONES {
        if !human_bones.contains_key(bone) {
            let index = nodes.len();
            hips_children.push(index);
            nodes.push(json!({"name": bone}));
            human_bones.insert(bone.into(), json!({"node": index}));
        }
    }
    nodes[1]["children"] = json!(hips_children);
    let source = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [1]}],
        "nodes": nodes,
        "extensionsUsed": ["VRMC_vrm", "VRMC_springBone", "VRMC_node_constraint"],
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "meta": {
                    "name": "Avatar", "authors": ["Baozi"], "licenseUrl": "https://vrm.dev/licenses/1.0/",
                    "thumbnailImage": null
                },
                "humanoid": {"humanBones": Value::Object(human_bones)},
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
fn vrm_v0_detaches_avatar_springs_and_constraints() {
    let source = br#"{
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"children": [1]}, {"extensions": {"VRMC_node_constraint": {
            "specVersion": "1.0", "constraint": {"rotation": {"source": 0}}
        }}}],
        "extensionsUsed": ["VRMC_vrm", "VRMC_springBone", "VRMC_node_constraint"],
        "extensions": {
            "VRMC_vrm": {"specVersion": "1.0", "meta": {"name": "Avatar"},
                         "humanoid": {"humanBones": {"hips": {"node": 0}}}},
            "VRMC_springBone": {"specVersion": "1.0", "springs": [{"joints": [{"node": 1}]}]}
        }
    }"#;
    let mut scene = importer(ImportMode::Lenient)
        .read_bytes("avatar.gltf", source)
        .unwrap()
        .scene;
    scene.vrm.as_mut().unwrap().spec_version = VrmSpecVersion::V0;

    assert_strict_loss(&scene, "gltf.vrm_version");
    let (bytes, report) = Exporter::default()
        .export_to_bytes("avatar.gltf", &scene)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1, "{report:?}");
    assert_eq!(report.diagnostics[0].code, "gltf.vrm_version");

    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(doc.get("extensionsUsed").is_none());
    assert!(doc.get("extensions").is_none());
    assert!(doc["nodes"][1].get("extensions").is_none());
    let detached = &doc["extras"]["baoziVrmMetadata"];
    assert_eq!(detached["specVersion"], "0.x");
    assert_eq!(detached["avatar"]["meta"]["name"], "Avatar");
    assert_eq!(detached["springBone"]["springs"][0]["joints"][0]["node"], 1);
    assert_eq!(
        detached["nodeConstraints"],
        json!([{"node": 1, "constraint": {"rotation": {"source": 0}}}])
    );
    assert!(
        importer(ImportMode::Strict)
            .read_bytes("avatar.gltf", &bytes)
            .unwrap()
            .scene
            .vrm
            .is_none()
    );
}

#[test]
fn gltf_preserves_document_metadata_named_vrm_with_a_projection_key() {
    let mut scene = Scene {
        space: SceneSpace::GLTF,
        ..Scene::default()
    };
    scene.metadata.insert(
        "vrm".into(),
        MetadataValue::Map([("projection".into(), MetadataValue::Bool(true))].into()),
    );
    let (bytes, _) = Exporter::default()
        .export_to_bytes("scene.gltf", &scene)
        .unwrap();
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["extras"]["vrm"], json!({"projection": true}));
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

#[test]
fn writers_without_vrm_support_report_typed_constraints_as_loss() {
    let source = br#"{
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0, 1]}],
        "extensionsUsed": ["VRMC_node_constraint"],
        "nodes": [{}, {"extensions": {"VRMC_node_constraint": {
            "specVersion": "1.0", "constraint": {"rotation": {"source": 0}}
        }}}]
    }"#;
    let mut scene = importer(ImportMode::Strict)
        .read_bytes("avatar.gltf", source)
        .unwrap()
        .scene;
    let primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].into(),
    );
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene.add_mesh_instance(scene.roots[0], mesh).unwrap();
    let lenient = Exporter::default();
    let strict = Exporter::default().with_mode(ExportMode::Strict);
    for (output, code) in [
        ("avatar.obj", "export.metadata"),
        ("avatar.ply", "export.metadata"),
        ("avatar.stl", "export.metadata"),
        ("avatar.3mf", "3mf.metadata"),
        ("avatar.usda", "usd.scene_metadata"),
    ] {
        let error = strict.export_to_bytes(output, &scene).unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::UnsupportedFeature { code: actual, .. } if *actual == code),
            "{output}: {error:?}"
        );
        let (_, report) = lenient.export_to_bytes(output, &scene).unwrap();
        assert!(
            report.diagnostics.iter().any(|diag| diag.code == code),
            "{output}: {report:?}"
        );
    }
}
