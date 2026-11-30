#![cfg(any(feature = "format-obj", feature = "format-ply", feature = "format-stl"))]

use baozi_core::{
    AttributeDomain, AuthoredTransform, FrontFaceWinding, Handedness, LogicalMesh, Node, Primitive,
    Scene, SceneSpace, TopologyKind, TypedAttribute, Vec3,
};
use baozi_export::Exporter;

#[cfg(feature = "format-obj")]
#[test]
fn obj_faces_agree_with_referenced_normals() {
    check_spaces(&Exporter::default(), "part.obj", |text| {
        let positions = vectors(text, "v ");
        let normals = vectors(text, "vn ");
        text.lines()
            .filter_map(|line| line.strip_prefix("f "))
            .map(|face| {
                let corners: [_; 3] = face
                    .split_ascii_whitespace()
                    .map(|corner| {
                        let (vertex, normal) = corner.split_once("//").unwrap();
                        (obj_row(&positions, vertex), obj_row(&normals, normal))
                    })
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
                (
                    corners.map(|(point, _)| point),
                    corners.map(|(_, normal)| normal),
                )
            })
            .collect()
    });
}

#[cfg(feature = "format-obj")]
fn obj_row(rows: &[Vec3], index: &str) -> Vec3 {
    rows[index.parse::<usize>().unwrap() - 1]
}

#[cfg(feature = "format-ply")]
#[test]
fn ply_faces_agree_with_referenced_normals() {
    use baozi_export::formats::ply::PlyEncoding;

    let exporter = Exporter::default().with_option(PlyEncoding::Ascii);
    check_spaces(&exporter, "part.ply", |text| {
        let (header, payload) = text.split_once("end_header\n").unwrap();
        assert!(header.contains("element vertex 6\n"));
        assert!(header.contains("element face 2\n"));
        let mut rows = payload.lines();
        let vertices: Vec<_> = rows
            .by_ref()
            .take(6)
            .map(|line| {
                let [x, y, z, nx, ny, nz] = float_row(line);
                (Vec3::new(x, y, z), Vec3::new(nx, ny, nz))
            })
            .collect();
        rows.map(|face| {
            let indices: [usize; 3] = face
                .strip_prefix("3 ")
                .unwrap()
                .split_ascii_whitespace()
                .map(|index| index.parse().unwrap())
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            let corners = indices.map(|index| vertices[index]);
            (
                corners.map(|(point, _)| point),
                corners.map(|(_, normal)| normal),
            )
        })
        .collect()
    });
}

#[cfg(feature = "format-stl")]
#[test]
fn stl_facets_agree_with_authored_normals() {
    use baozi_export::formats::stl::StlEncoding;

    let exporter = Exporter::default().with_option(StlEncoding::Ascii);
    check_spaces(&exporter, "part.stl", |text| {
        let positions = vectors(text, "vertex ");
        let normals = vectors(text, "facet normal ");
        let (faces, remainder) = positions.as_chunks::<3>();
        assert!(remainder.is_empty());
        assert_eq!(faces.len(), normals.len());
        faces
            .iter()
            .copied()
            .zip(normals.into_iter().map(|normal| [normal; 3]))
            .collect()
    });
}

#[cfg(any(feature = "format-obj", feature = "format-stl"))]
fn vectors(text: &str, prefix: &str) -> Vec<Vec3> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix(prefix))
        .map(|line| Vec3::from(float_row(line)))
        .collect()
}

fn float_row<const N: usize>(line: &str) -> [f32; N] {
    line.split_ascii_whitespace()
        .map(|value| value.parse().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

fn check_spaces(
    exporter: &Exporter,
    path: &str,
    read_triangles: impl Fn(&str) -> Vec<([Vec3; 3], [Vec3; 3])>,
) {
    for (name, space, indices) in [
        ("gltf", SceneSpace::GLTF, [0, 1, 2]),
        ("blender", SceneSpace::BLENDER, [0, 1, 2]),
        ("unity", SceneSpace::UNITY, [0, 1, 2]),
        ("directx", SceneSpace::DIRECTX, [0, 1, 2]),
        ("unreal", SceneSpace::UNREAL, [0, 1, 2]),
        (
            "RH+CW",
            SceneSpace {
                front_face_winding: Some(FrontFaceWinding::Clockwise),
                ..SceneSpace::GLTF
            },
            [0, 2, 1],
        ),
        (
            "LH+CCW",
            SceneSpace {
                handedness: Some(Handedness::LeftHanded),
                ..SceneSpace::GLTF
            },
            [0, 2, 1],
        ),
    ] {
        let scene = triangle_with_mirror(space, indices);
        let (bytes, _) = exporter.export_to_bytes(path, &scene).unwrap();
        let triangles = read_triangles(std::str::from_utf8(&bytes).unwrap());
        assert_eq!(triangles.len(), 2, "{path} {name}");
        for (slot, ([origin, second, third], normals)) in triangles.into_iter().enumerate() {
            let expected_x = if slot == 0 { 1.0 } else { -1.0 };
            assert!(
                [origin, second, third]
                    .iter()
                    .any(|point| point.x == expected_x),
                "{path} {name} placement {slot}: expected x = {expected_x}"
            );
            let facing = (second - origin).cross(third - origin).normalize_or_zero();
            for normal in normals {
                assert_eq!(
                    normal.to_array(),
                    [0.0, 0.0, 1.0],
                    "{path} {name} placement {slot}"
                );
                let alignment = facing.dot(normal);
                assert!(
                    alignment > 0.999,
                    "{path} {name} placement {slot}: cross · normal = {alignment}"
                );
            }
        }
    }
}

fn triangle_with_mirror(space: SceneSpace, indices: [u32; 3]) -> Scene {
    let mut scene = Scene::new();
    scene.space = space;
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    primitive.indices = Some(indices.to_vec());
    primitive.normals = Some(TypedAttribute {
        domain: AttributeDomain::Vertex,
        values: vec![[0.0, 0.0, 1.0]; 3],
    });
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    for x in [1.0, -1.0] {
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::ZERO,
            rotation: Default::default(),
            scale: Vec3::new(x, 1.0, 1.0),
        };
        let node = scene.add_root_node(node);
        scene.add_mesh_instance(node, mesh).unwrap();
    }
    scene
}
