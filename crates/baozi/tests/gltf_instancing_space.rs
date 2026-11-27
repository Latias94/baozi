#![cfg(all(feature = "format-gltf", feature = "postprocess"))]

use baozi::postprocess::ConvertSpace;
use baozi::scene::AuthoredTransform;
use baozi::{ImportMode, Importer, Pipeline, SceneSpace};

#[test]
fn convert_space_rescales_and_reflects_gltf_instance_placements() {
    let source = br#"{
        "asset":{"version":"2.0"},
        "extensionsUsed":["EXT_mesh_gpu_instancing"],
        "extensionsRequired":["EXT_mesh_gpu_instancing"],
        "nodes":[{"mesh":0,"translation":[1,2,3],
          "extensions":{"EXT_mesh_gpu_instancing":{"attributes":{"TRANSLATION":1,"ROTATION":2}}}}],
        "meshes":[{"primitives":[{"mode":0,"attributes":{"POSITION":0}}]}],
        "buffers":[{"byteLength":52,
          "uri":"data:application/octet-stream;base64,AACAPwAAAAAAAAAAAAAAQAAAQEAAAIBAAACgQAAA4EAAADBBAAAAAAAA/38AAIJaAACCWg=="}],
        "bufferViews":[{"buffer":0,"byteLength":12},{"buffer":0,"byteOffset":12,"byteLength":24},
          {"buffer":0,"byteOffset":36,"byteLength":16}],
        "accessors":[
          {"bufferView":0,"componentType":5126,"count":1,"type":"VEC3","min":[1,0,0],"max":[1,0,0]},
          {"bufferView":1,"componentType":5126,"count":2,"type":"VEC3"},
          {"bufferView":2,"componentType":5122,"normalized":true,"count":2,"type":"VEC4"}
        ]
    }"#;
    let target = SceneSpace {
        unit_scale_to_meters: Some(0.5),
        ..SceneSpace::DIRECTX
    };
    let scene = Importer::default()
        .with_mode(ImportMode::Strict)
        .with_postprocess(Pipeline::new().with(ConvertSpace::new(target)))
        .read_bytes("instances.gltf", source)
        .unwrap()
        .scene;
    let placements = scene.mesh_instances[0]
        .instance_transforms
        .as_ref()
        .unwrap();
    assert_eq!(placements.len(), 2);
    for (placement, expected) in placements
        .iter()
        .zip([[-4.0, 6.0, 8.0], [-10.0, 14.0, 22.0]])
    {
        let AuthoredTransform::Trs { translation, .. } = placement else {
            panic!("expected a TRS placement");
        };
        assert_eq!(translation.to_array(), expected);
    }
    let bounds = scene.compute_bounds().unwrap();
    for (actual, expected) in [
        (bounds.min.to_array(), [-12.0, 10.0, 14.0]),
        (bounds.max.to_array(), [-8.0, 18.0, 26.0]),
    ] {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < 1e-5,
                "expected {expected}, got {actual}"
            );
        }
    }
}
