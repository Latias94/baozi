#![cfg(feature = "format-gltf")]

use baozi::formats::gltf::{
    animation_source_index, camera_source_index, image_source_index, light_source_index,
    material_source_index, mesh_source_index, node_source_index, skin_source_index,
};
use baozi::scene::{
    AnimationClip, AnimationClipId, Camera, CameraId, Image, ImageData, ImageId, Light, LightId,
    LogicalMesh, Material, MaterialId, MeshId, Node, NodeId, Skin, SkinId,
};
use baozi::{ImportMode, Importer, Mat4, Scene};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;

#[test]
fn indices_follow_objects_through_scene_selection_and_mesh_preparation() {
    let floats = [
        0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, // Positions.
        0.0, 0.0, 1.0, 0.0, 0.0, 1.0, // UVs.
        0.0, // Animation time.
        0.0, 1.0, 0.0, // Animation translation.
    ];
    let mut bytes: Vec<u8> = floats.into_iter().flat_map(f32::to_le_bytes).collect();
    bytes.extend([0; 12]); // JOINTS_0.
    bytes.extend([255, 0, 0, 0].repeat(3)); // WEIGHTS_0.
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        STANDARD.encode(&bytes)
    );
    let png = concat!(
        "data:image/png;base64,",
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC"
    );
    let camera = json!({"type":"perspective", "perspective":{"yfov":1, "znear":0.1}});
    let light = |index| json!({"KHR_lights_punctual":{"light":index}});
    let mesh = |material| {
        json!({"primitives":[{
            "material":material, "attributes":{"POSITION":0, "TEXCOORD_0":1, "JOINTS_0":4, "WEIGHTS_0":5}
        }]})
    };
    let clip = |node| {
        json!({
            "channels":[{"sampler":0, "target":{"node":node, "path":"translation"}}],
            "samplers":[{"input":2, "output":3}]
        })
    };
    let document = json!({
        "asset":{"version":"2.0"},
        "scene":1,
        "scenes":[{"nodes":[0]}, {"nodes":[2,1,6]}],
        "nodes":[
            {"mesh":0, "skin":0, "camera":0, "children":[3], "extensions":light(0)},
            {"mesh":2, "skin":2, "camera":2, "children":[5], "extensions":light(2)},
            {"mesh":1, "skin":1, "camera":1, "children":[4], "extensions":light(1)},
            {}, {}, {}, {}
        ],
        "meshes":[mesh(0), mesh(1), mesh(2)],
        "skins":[{"joints":[3]}, {"joints":[4]}, {"joints":[5]}],
        "cameras":[camera, camera, camera],
        "extensionsUsed":["KHR_lights_punctual"],
        "extensions":{"KHR_lights_punctual":{"lights":[
            {"type":"directional"}, {"type":"directional"}, {"type":"directional"}
        ]}},
        "materials":[
            {},
            {"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}, "extras":{"gltf:source-index":99}},
            {"pbrMetallicRoughness":{"baseColorTexture":{"index":1}}}
        ],
        "textures":[{"source":3}, {"source":1}],
        "images":[{"uri":"omitted.png"}, {"uri":png}, {"uri":"also-omitted.png"}, {"uri":png}],
        "animations":[clip(3), clip(4), clip(5)],
        "buffers":[{"byteLength":bytes.len(), "uri":uri}],
        "bufferViews":[
            {"buffer":0, "byteOffset":0, "byteLength":36},
            {"buffer":0, "byteOffset":36, "byteLength":24},
            {"buffer":0, "byteOffset":60, "byteLength":4},
            {"buffer":0, "byteOffset":64, "byteLength":12},
            {"buffer":0, "byteOffset":76, "byteLength":12},
            {"buffer":0, "byteOffset":88, "byteLength":12}
        ],
        "accessors":[
            {"bufferView":0, "componentType":5126, "count":3, "type":"VEC3", "min":[0,0,0], "max":[1,1,0]},
            {"bufferView":1, "componentType":5126, "count":3, "type":"VEC2"},
            {"bufferView":2, "componentType":5126, "count":1, "type":"SCALAR", "min":[0], "max":[0]},
            {"bufferView":3, "componentType":5126, "count":1, "type":"VEC3"},
            {"bufferView":4, "componentType":5121, "count":3, "type":"VEC4"},
            {"bufferView":5, "componentType":5121, "count":3, "type":"VEC4", "normalized":true}
        ]
    });
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("compacted.gltf", &serde_json::to_vec(&document).unwrap())
        .unwrap();
    let scene = report.scene;
    assert_eq!(scene.roots, [NodeId(1), NodeId(0), NodeId(4)]);
    assert_eq!(scene[NodeId(0)].cameras, [CameraId(0)]);
    assert_eq!(scene[NodeId(0)].lights, [LightId(0)]);
    assert_eq!(node_source_index(&scene, NodeId(4)), Some(6));
    assert_source_indices(&scene);

    #[cfg(feature = "postprocess")]
    {
        let mut scene = scene;
        baozi::Pipeline::for_gpu(baozi::SceneSpace::DIRECTX)
            .with_flags(baozi::PostProcessFlags::OPTIMIZE_GRAPH)
            .run(&mut scene)
            .unwrap();
        assert!(scene[MeshId(0)].primitives[0].normals.is_some());
        assert_eq!(scene.roots, [NodeId(1), NodeId(0)]);
        assert_eq!(node_source_index(&scene, NodeId(4)), None);
        assert_source_indices(&scene);
    }
}

fn assert_source_indices(scene: &Scene) {
    for (row, node_index, object_index, joint_index, image_index) in
        [(0, 1, 2, 5, 1), (1, 2, 1, 4, 3)]
    {
        let node_id = NodeId(row);
        assert_eq!(node_source_index(scene, node_id), Some(node_index));
        let node = &scene[node_id];
        assert_eq!(
            camera_source_index(scene, node.cameras[0]),
            Some(object_index)
        );
        assert_eq!(
            light_source_index(scene, node.lights[0]),
            Some(object_index)
        );
        let instance = &scene[node.mesh_instances[0]];
        assert_eq!(mesh_source_index(scene, instance.mesh), Some(object_index));
        let skin = instance.skin.unwrap();
        assert_eq!(skin_source_index(scene, skin), Some(object_index));
        assert_eq!(
            node_source_index(scene, scene[skin].joints[0]),
            Some(joint_index)
        );
        let material = scene[instance.mesh].primitives[0].material.unwrap();
        assert_eq!(material_source_index(scene, material), Some(object_index));
        let texture = scene[material].bindings[0].texture;
        assert_eq!(
            image_source_index(scene, scene[texture].image),
            Some(image_index)
        );
        assert_eq!(
            animation_source_index(scene, AnimationClipId(row)),
            Some(row + 1)
        );
    }
}

#[cfg(feature = "export")]
#[test]
fn gltf_export_preserves_authored_extras_and_reimport_uses_the_new_indices() {
    let source = br#"{
        "asset":{"version":"2.0"}, "scene":0,
        "scenes":[{"nodes":[1,2]}],
        "nodes":[{}, {"extras":{"gltf:source-index":99}}, {}]
    }"#;
    let scene = baozi::load_bytes("source.gltf", source).unwrap().scene;
    assert_eq!(node_source_index(&scene, NodeId(0)), Some(1));
    assert_eq!(node_source_index(&scene, NodeId(1)), Some(2));

    let (bytes, _) = baozi::export_bytes("exported.gltf", &scene).unwrap();
    let exported: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        exported["nodes"][0]["extras"],
        json!({"gltf:source-index":99})
    );
    assert!(exported["nodes"][1].get("extras").is_none());

    let scene = baozi::load_bytes("exported.gltf", &bytes).unwrap().scene;
    assert_eq!(node_source_index(&scene, NodeId(0)), Some(0));
    assert_eq!(node_source_index(&scene, NodeId(1)), Some(1));
}

#[cfg(feature = "export")]
#[test]
fn gltf_export_keeps_authored_animation_extras_but_does_not_leak_source_names() {
    use baozi::formats::gltf::unique_animation_name;

    let clip = |name| {
        json!({
            "name":name,
            "samplers":[{"input":0,"output":1}],
            "channels":[{"sampler":0,"target":{"node":0,"path":"translation"}}]
        })
    };
    let mut source = json!({
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}], "nodes":[{}],
        "accessors":[
            {"count":1,"type":"SCALAR","componentType":5126,"min":[0],"max":[0]},
            {"count":1,"type":"VEC3","componentType":5126}
        ],
        "animations":[clip("Idle"), clip("Walk")]
    });
    let authored = json!({"gltf:source-unique-animation-name":"authored annotation"});
    source["animations"][1]["extras"] = authored.clone();
    let scene = baozi::load_bytes("source.gltf", &serde_json::to_vec(&source).unwrap())
        .unwrap()
        .scene;
    assert_eq!(
        unique_animation_name(&scene, AnimationClipId(0)),
        Some("Idle")
    );
    assert_eq!(
        unique_animation_name(&scene, AnimationClipId(1)),
        Some("Walk")
    );

    let (bytes, _) = baozi::export_bytes("exported.gltf", &scene).unwrap();
    let exported: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(exported["animations"][0].get("extras").is_none());
    assert_eq!(exported["animations"][1]["extras"], authored);
}

#[cfg(all(feature = "export", feature = "format-ply"))]
#[test]
fn source_indices_allow_strict_geometry_export() {
    let source = br#"{
        "asset":{"version":"2.0"}, "scene":0,
        "scenes":[{"nodes":[1]}], "nodes":[{}, {"mesh":1}],
        "meshes":[
            {"primitives":[{"attributes":{"POSITION":0}, "mode":0}]},
            {"primitives":[{"attributes":{"POSITION":0}, "mode":0}]}
        ],
        "accessors":[{"componentType":5126, "count":1, "type":"VEC3", "min":[0,0,0], "max":[0,0,0]}]
    }"#;
    let mut scene = baozi::load_bytes("points.gltf", source).unwrap().scene;
    assert_eq!(node_source_index(&scene, NodeId(0)), Some(1));
    assert_eq!(mesh_source_index(&scene, MeshId(0)), Some(1));
    assert!(scene[MeshId(0)].primitives[0].material.is_none());
    scene.space = baozi::SceneSpace::UNKNOWN;
    let (_, report) = baozi::Exporter::default()
        .with_mode(baozi::ExportMode::Strict)
        .export_to_bytes("points.ply", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
}

#[test]
fn generated_objects_and_missing_ids_have_no_gltf_source_index() {
    let mut scene = Scene::default();
    let node = scene.add_root_node(Node::new());
    scene.add_mesh(LogicalMesh::default());
    scene.add_skin(Skin::new(vec![node], vec![Mat4::IDENTITY]));
    scene.add_material(Material::default());
    scene.add_image(Image::new(ImageData::External {
        uri: "generated.png".into(),
        media_type: None,
    }));
    scene.add_animation(AnimationClip::default());
    scene.add_camera(Camera::default());
    scene.add_light(Light::default());

    for row in [0, u32::MAX] {
        assert_eq!(node_source_index(&scene, NodeId(row)), None);
        assert_eq!(mesh_source_index(&scene, MeshId(row)), None);
        assert_eq!(skin_source_index(&scene, SkinId(row)), None);
        assert_eq!(material_source_index(&scene, MaterialId(row)), None);
        assert_eq!(image_source_index(&scene, ImageId(row)), None);
        assert_eq!(animation_source_index(&scene, AnimationClipId(row)), None);
        assert_eq!(camera_source_index(&scene, CameraId(row)), None);
        assert_eq!(light_source_index(&scene, LightId(row)), None);
    }
}
