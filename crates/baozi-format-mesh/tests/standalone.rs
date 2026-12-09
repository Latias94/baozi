#![cfg(any(feature = "stl", feature = "obj", feature = "ply"))]

use baozi_import::{FormatImporter, FormatRegistry, ImportErrorKind, ImportLimits, Importer};

fn importer(format: impl FormatImporter) -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(format).unwrap();
    Importer::new(registry)
}

fn assert_triangle(import: Importer, format: &str, name: &str, bytes: &[u8]) {
    let report = import.read_bytes(name, bytes).unwrap();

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

fn assert_total_limit(import: Importer, name: &str, bytes: &[u8], maximum: u64, resource: &str) {
    let error = import
        .with_limits(ImportLimits::new().with_max_total_bytes(maximum))
        .read_bytes(name, bytes)
        .unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded { resource: label, actual, maximum: limit }
                if *label == resource && *actual > maximum && *limit == maximum
        ),
        "{error:?}"
    );
}

#[cfg(feature = "stl")]
const ASCII_STL: &[u8] = b"solid triangle\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid triangle\n";

#[cfg(feature = "stl")]
#[test]
fn stl_charges_decoded_geometry_in_ascii_and_binary() {
    let mut binary = [0_u8; 134];
    binary[80..84].copy_from_slice(&1_u32.to_le_bytes());
    for (component, value) in binary[84..132].as_chunks_mut::<4>().0.iter_mut().zip(
        [[0_f32, 0., 1.], [0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
            .into_iter()
            .flatten(),
    ) {
        *component = value.to_le_bytes();
    }
    let import = || importer(baozi_format_mesh::StlImporter);
    for bytes in [ASCII_STL, binary.as_slice()] {
        let input_bytes = bytes.len() as u64;
        let decoded_bytes = (4 * size_of::<[f32; 3]>()) as u64;
        assert_total_limit(
            import(),
            "triangle.stl",
            bytes,
            input_bytes,
            "STL decoded geometry bytes",
        );
        assert_total_limit(
            import(),
            "triangle.stl",
            bytes,
            input_bytes + decoded_bytes - 1,
            "STL decoded geometry bytes",
        );
        assert_triangle(
            import().with_limits(
                ImportLimits::new()
                    .with_max_total_bytes(input_bytes + decoded_bytes)
                    .with_max_indices(0),
            ),
            "stl",
            "triangle.stl",
            bytes,
        );
    }

    binary[132..].copy_from_slice(&0x8000_u16.to_le_bytes());
    let geometry_total = 134 + (4 * size_of::<[f32; 3]>()) as u64;
    assert_total_limit(
        import(),
        "painted.stl",
        &binary,
        geometry_total + size_of::<[f32; 4]>() as u64 - 1,
        "STL decoded geometry bytes",
    );
    let report = import()
        .with_limits(
            ImportLimits::new().with_max_total_bytes(geometry_total + size_of::<[f32; 4]>() as u64),
        )
        .read_bytes("painted.stl", &binary)
        .unwrap();
    assert_eq!(report.scene.space, baozi_core::SceneSpace::UNKNOWN);
    assert_eq!(
        report.scene.meshes[0].primitives[0].colors[0].values.len(),
        1
    );
}

#[cfg(feature = "obj")]
#[test]
fn obj_imports_through_the_standalone_registry() {
    assert_triangle(
        importer(baozi_format_mesh::ObjImporter),
        "obj",
        "triangle.obj",
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    );
}

#[cfg(feature = "obj")]
#[test]
fn obj_charges_both_source_and_expanded_corner_geometry() {
    use std::num::NonZeroU32;

    const FACES: usize = 24;
    let import = || importer(baozi_format_mesh::ObjImporter);
    let bytes = "v 0 0 0 1 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvn 0 0 1\n".to_owned()
        + &"f 1/1/1 2/1/1 3/1/1 4/1/1\n".repeat(FACES);
    let bytes = bytes.as_bytes();
    let input_bytes = bytes.len() as u64;
    let staged_bytes = 4 * size_of::<([f32; 3], Option<NonZeroU32>)>()
        + size_of::<([f32; 4], u32)>()
        + size_of::<([f32; 3], u8)>()
        + size_of::<[f32; 3]>()
        + 4 * size_of::<(u32, Option<NonZeroU32>, Option<NonZeroU32>)>()
        + 4 * size_of::<(u32, u32)>();
    let vertex_bytes = size_of::<([f32; 3], [f32; 4], u32)>();
    let corner_bytes = size_of::<(u32, [f32; 3], [f32; 2])>();
    let face_bytes = size_of::<u32>() + 4 * corner_bytes;
    let peak = input_bytes + (staged_bytes + 4 * vertex_bytes + FACES * face_bytes) as u64;
    assert_total_limit(
        import(),
        "polygons.obj",
        bytes,
        input_bytes,
        "OBJ geometry staging bytes",
    );
    assert_total_limit(
        import(),
        "polygons.obj",
        bytes,
        peak - 1,
        "OBJ decoded geometry bytes",
    );
    let report = import()
        .with_limits(ImportLimits::new().with_max_total_bytes(peak))
        .read_bytes("polygons.obj", bytes)
        .unwrap();
    let polygon = &report.scene.meshes[0].primitives[0];
    assert_eq!(polygon.face_count(), FACES);
    assert_eq!(polygon.normals.as_ref().unwrap().values.len(), 4 * FACES);
    assert_eq!(polygon.texcoords.len(), 1);
    assert_eq!(polygon.colors[0].values.len(), 4);
}

#[cfg(feature = "ply")]
#[test]
fn ply_imports_through_the_standalone_registry() {
    assert_triangle(
        importer(baozi_format_mesh::PlyImporter),
        "ply",
        "triangle.ply",
        b"ply\nformat ascii 1.0\n\
          element vertex 3\nproperty float x\nproperty float y\nproperty float z\n\
          element face 1\nproperty list uchar int vertex_indices\nend_header\n\
          0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n",
    );
}

#[cfg(feature = "ply")]
#[test]
fn ply_charges_the_expanded_polygon_geometry() {
    let import = || importer(baozi_format_mesh::PlyImporter);
    let bytes = "ply\nformat ascii 1.0\n\
                 element vertex 4\nproperty float x\nproperty float y\nproperty float z\n\
                 element face 64\nproperty list uchar int vertex_indices\n\
                 property list uchar float texcoord\nend_header\n\
                 0 0 0\n1 0 0\n1 1 0\n0 1 0\n"
        .to_owned()
        + &"4 0 1 2 3 8 0 0 1 0 1 1 0 1\n".repeat(64);
    let bytes = bytes.as_bytes();
    assert_total_limit(
        import(),
        "polygons.ply",
        bytes,
        bytes.len() as u64,
        "PLY geometry staging bytes",
    );
    assert_total_limit(
        import(),
        "polygons.ply",
        bytes,
        bytes.len() as u64 + 1024,
        "PLY decoded geometry bytes",
    );
    let report = import().read_bytes("polygons.ply", bytes).unwrap();
    let polygon = &report.scene.meshes[0].primitives[0];
    assert_eq!(polygon.face_count(), 64);
    assert_eq!(polygon.corner_count(), 256);
    assert_eq!(polygon.texcoords.len(), 1);
}
