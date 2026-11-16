#![allow(
    clippy::result_large_err,
    reason = "facade tests preserve complete bounded terminal evidence by value"
)]
#![cfg(feature = "format-obj")]

mod common;

#[cfg(any(feature = "format-stl", feature = "format-ply"))]
use baozi::{Importer, Result};
#[cfg(any(feature = "format-stl", feature = "format-ply"))]
use common::scene_snapshot;

#[cfg(all(feature = "format-obj", feature = "format-stl"))]
fn large_binary_stl(facet_count: u32) -> Vec<u8> {
    let mut bytes = vec![0; 80];
    bytes.extend_from_slice(&facet_count.to_le_bytes());
    for _ in 0..facet_count {
        for value in [0.0_f32, 0.0, 1.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for vertex in [[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            for value in vertex {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&0_u16.to_le_bytes());
    }
    bytes
}

#[cfg(all(feature = "format-obj", feature = "format-stl"))]
#[test]
fn greedy_obj_detection_does_not_block_large_binary_stl() -> Result<()> {
    let bytes = large_binary_stl(100);
    assert!(bytes.len() > 4096);

    let report = Importer::new()?.read_bytes("large.mesh", bytes)?;
    let snapshot = scene_snapshot(&report);

    assert_eq!(report.format().id().as_str(), "org.baozi.stl");
    assert_eq!(snapshot.logical_mesh_count(), 1);
    Ok(())
}

#[cfg(all(feature = "format-obj", feature = "format-ply"))]
#[test]
fn greedy_obj_detection_does_not_block_large_ply() -> Result<()> {
    let mut bytes = b"ply\nformat ascii 1.0\n".to_vec();
    for _ in 0..400 {
        bytes.extend_from_slice(b"comment detection-padding\n");
    }
    bytes.extend_from_slice(
        b"element vertex 3\n\
property float x\n\
property float y\n\
property float z\n\
element face 1\n\
property list uchar uint vertex_indices\n\
end_header\n\
0 0 0\n\
1 0 0\n\
0 1 0\n\
3 0 1 2\n",
    );
    assert!(bytes.len() > 4096);

    let report = Importer::new()?.read_bytes("large.mesh", bytes)?;
    let snapshot = scene_snapshot(&report);

    assert_eq!(report.format().id().as_str(), "org.baozi.ply");
    assert_eq!(snapshot.logical_mesh_count(), 1);
    Ok(())
}

#[cfg(all(
    feature = "format-stl",
    feature = "format-ply",
    feature = "format-gltf"
))]
#[test]
fn confirmed_and_mislabeled_builtin_formats_keep_real_geometry() -> Result<()> {
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec();
    let ply = b"ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar uint vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n".to_vec();
    let gltf = br#"{
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],
        "buffers":[{"byteLength":36,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA"}],
        "bufferViews":[{"buffer":0,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]
    }"#.to_vec();
    let importer = Importer::new()?;
    for (format, bytes, names) in [
        (
            "org.baozi.stl",
            large_binary_stl(1),
            ["mesh", "mesh.unknown", "mesh.obj", "mesh.StL"],
        ),
        (
            "org.baozi.obj",
            obj,
            ["mesh", "mesh.unknown", "mesh.ply", "mesh.ObJ"],
        ),
        (
            "org.baozi.ply",
            ply,
            ["mesh", "mesh.unknown", "mesh.obj", "mesh.PlY"],
        ),
        (
            "org.baozi.gltf",
            gltf,
            ["mesh", "mesh.unknown", "mesh.obj", "mesh.GlTf"],
        ),
    ] {
        for source in names {
            let report = importer.read_bytes(source, &bytes)?;
            assert_eq!(report.format().id().as_str(), format, "source {source}");
            let mut meshes = report.scene().meshes();
            let mesh = meshes.next().expect("one real triangle mesh");
            assert!(meshes.next().is_none());
            let primitive = mesh.primitives().next().expect("one triangle primitive");
            let positions = primitive.positions().expect("authored positions");
            assert_eq!(
                positions.data(),
                baozi::AttributeData::DenseF32 {
                    lanes: 3,
                    values: &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                },
                "exact authored positions for {source}"
            );
        }
    }
    Ok(())
}
