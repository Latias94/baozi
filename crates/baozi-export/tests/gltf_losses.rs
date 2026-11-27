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
