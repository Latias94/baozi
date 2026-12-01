#![cfg(any(feature = "stl", feature = "obj", feature = "ply"))]

use baozi_import::{FormatImporter, FormatRegistry, Importer};

fn assert_triangle(importer: impl FormatImporter, format: &str, name: &str, bytes: &[u8]) {
    let mut registry = FormatRegistry::new();
    registry.register(importer).unwrap();
    let report = Importer::new(registry).read_bytes(name, bytes).unwrap();

    assert_eq!(report.format.id, format);
    let [mesh] = report.scene.meshes.as_slice() else {
        panic!("expected one mesh");
    };
    let [primitive] = mesh.primitives.as_slice() else {
        panic!("expected one primitive");
    };
    assert_eq!(primitive.positions.len(), 3);
    assert_eq!(primitive.face_count(), 1);
    assert_eq!(primitive.corner_count(), 3);
}

#[cfg(feature = "stl")]
#[test]
fn stl_imports_through_the_standalone_registry() {
    assert_triangle(
        baozi_format_mesh::StlImporter,
        "stl",
        "triangle.stl",
        b"solid triangle\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid triangle\n",
    );
}

#[cfg(feature = "obj")]
#[test]
fn obj_imports_through_the_standalone_registry() {
    assert_triangle(
        baozi_format_mesh::ObjImporter,
        "obj",
        "triangle.obj",
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    );
}

#[cfg(feature = "ply")]
#[test]
fn ply_imports_through_the_standalone_registry() {
    assert_triangle(
        baozi_format_mesh::PlyImporter,
        "ply",
        "triangle.ply",
        b"ply\nformat ascii 1.0\n\
          element vertex 3\nproperty float x\nproperty float y\nproperty float z\n\
          element face 1\nproperty list uchar int vertex_indices\nend_header\n\
          0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n",
    );
}
