use baozi::postprocess::canonical_geometry_hash;
use baozi::{ExportMode, Exporter, ImportMode, Importer};

#[test]
fn obj_polygon_ply_triangles_and_gltf_share_a_geometry_fingerprint() {
    const OBJ: &[u8] = b"v 0 0 0\nv 2 0 0\nv 2 1 0\nv 0 1 0\nf 1 2 3 4\n";
    const PLY: &[u8] = b"ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\nelement face 2\nproperty list uchar int vertex_indices\nend_header\n2 1 0\n2 0 0\n0 1 0\n0 0 0\n3 2 3 0\n3 0 3 1\n";

    let importer = Importer::default().with_mode(ImportMode::Strict);
    let polygon = importer.read_bytes("panel.obj", OBJ).unwrap().scene;
    let triangles = importer.read_bytes("panel.ply", PLY).unwrap().scene;
    let (bytes, _) = Exporter::default()
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("panel.glb", &polygon)
        .unwrap();
    let gltf = importer.read_bytes("panel.glb", &bytes).unwrap().scene;
    let [obj, ply, gltf] =
        [&polygon, &triangles, &gltf].map(|scene| canonical_geometry_hash(scene, 1e-5).unwrap());
    assert_eq!(obj, ply);
    assert_eq!(obj, gltf);
}
