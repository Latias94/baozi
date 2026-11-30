#![cfg(feature = "fingerprint")]

use baozi_core::{
    AuthoredTransform, LogicalMesh, Node, Primitive, Quat, Scene, SceneSpace, TopologyKind, Vec3,
};
use baozi_postprocess::{
    ConvertSpace, PassContext, PostProcessPass, PreTransformVertices, canonical_geometry_hash,
};

const GRID: f64 = 1e-5;
const SQUARE: [[f64; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [2.0, 0.0, 0.0],
    [2.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
];

fn scene(primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.add_mesh(LogicalMesh::new(primitives));
    scene
}

fn square(topology: TopologyKind, indices: Vec<u32>) -> Primitive {
    let mut primitive = Primitive::new(topology, SQUARE.to_vec().into());
    primitive.indices = Some(indices);
    if topology == TopologyKind::Polygons {
        primitive.polygon_face_sizes = Some(vec![4]);
    }
    primitive
}

#[test]
fn preserves_orientation_and_normalizes_face_order_topology_and_storage() {
    let expected = canonical_geometry_hash(
        &scene(vec![square(
            TopologyKind::Triangles,
            vec![0, 1, 2, 0, 2, 3],
        )]),
        GRID,
    )
    .unwrap();
    for (topology, indices) in [
        (TopologyKind::Triangles, vec![2, 3, 0, 1, 2, 0]),
        (TopologyKind::TriangleStrip, vec![1, 2, 0, 3]),
        (TopologyKind::TriangleFan, vec![2, 3, 0, 1]),
        (TopologyKind::Polygons, vec![3, 0, 1, 2]),
    ] {
        assert_eq!(
            canonical_geometry_hash(&scene(vec![square(topology, indices)]), GRID).unwrap(),
            expected
        );
    }
    let unindexed = scene(vec![
        Primitive::new(
            TopologyKind::Triangles,
            [2, 3, 0].map(|i| SQUARE[i]).to_vec().into(),
        ),
        Primitive::new(
            TopologyKind::Triangles,
            [1, 2, 0].map(|i| SQUARE[i]).to_vec().into(),
        ),
    ]);
    assert_eq!(canonical_geometry_hash(&unindexed, GRID).unwrap(), expected);
    let reversed = scene(vec![square(TopologyKind::Polygons, vec![3, 2, 1, 0])]);
    assert_ne!(canonical_geometry_hash(&reversed, GRID).unwrap(), expected);
}

#[test]
fn compares_world_placements_across_units_and_coordinate_frames() {
    let mut source = scene(vec![square(TopologyKind::Polygons, vec![0, 1, 2, 3])]);
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(5.0, 4.0, 3.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(1.0, 2.0, 3.0),
    };
    let mesh = source.meshes_iter().next().unwrap().0;
    let id = source.add_root_node(node);
    source.add_mesh_instance(id, mesh).unwrap();
    let expected = canonical_geometry_hash(&source, GRID).unwrap();
    for conversion in [
        ConvertSpace::unreal(),
        ConvertSpace::blender(),
        ConvertSpace::unity(),
    ] {
        let mut target = source.clone();
        conversion
            .run(&mut target, &mut PassContext::default())
            .unwrap();
        assert_eq!(canonical_geometry_hash(&target, GRID).unwrap(), expected);
    }
    let baked = SQUARE.map(|[x, y, _]| [x + 5.0, y * 2.0 + 4.0, 3.0]);
    let mut baked = Primitive::new(TopologyKind::Triangles, baked.to_vec().into());
    baked.indices = Some(vec![0, 1, 2, 0, 2, 3]);
    assert_eq!(
        canonical_geometry_hash(&scene(vec![baked]), GRID).unwrap(),
        expected
    );
}

#[test]
fn quantized_cells_and_placement_multiplicity_are_part_of_the_contract() {
    let points = |x| {
        scene(vec![Primitive::new(
            TopologyKind::Points,
            vec![[x, -0.0, 0.0]].into(),
        )])
    };
    let expected = canonical_geometry_hash(&points(0.0), GRID).unwrap();
    assert_eq!(
        canonical_geometry_hash(&points(GRID * 0.4), GRID).unwrap(),
        expected
    );
    assert_ne!(
        canonical_geometry_hash(&points(GRID * 0.6), GRID).unwrap(),
        expected
    );
    assert_ne!(
        canonical_geometry_hash(&points(0.0), GRID * 2.0).unwrap(),
        expected
    );
    assert!(canonical_geometry_hash(&points(1.0), f64::MIN_POSITIVE).is_err());
    assert!(canonical_geometry_hash(&points(0.0), 0.0).is_err());

    let mut instanced = points(0.0);
    let mesh = instanced.meshes_iter().next().unwrap().0;
    let node = instanced.add_root_node(Node::new());
    let instance = instanced.add_mesh_instance(node, mesh).unwrap();
    instanced[instance].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 2]);
    assert_ne!(canonical_geometry_hash(&instanced, GRID).unwrap(), expected);
    instanced[instance].instance_transforms = Some(Vec::new());
    assert_eq!(
        canonical_geometry_hash(&instanced, GRID).unwrap(),
        canonical_geometry_hash(&Scene::new(), GRID).unwrap()
    );
}

#[test]
fn mirrored_instance_has_the_same_fingerprint_after_transform_baking() {
    let mut placed = scene(vec![square(
        TopologyKind::Triangles,
        vec![0, 1, 2, 0, 2, 3],
    )]);
    let mesh = placed.meshes_iter().next().unwrap().0;
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(5.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    let node = placed.add_root_node(node);
    placed.add_mesh_instance(node, mesh).unwrap();
    let expected = canonical_geometry_hash(&placed, GRID).unwrap();
    PreTransformVertices
        .run(&mut placed, &mut PassContext::default())
        .unwrap();
    assert_eq!(canonical_geometry_hash(&placed, GRID).unwrap(), expected);
}

#[test]
fn coarse_quantization_preserves_the_polygon_triangulation() {
    let positions = vec![
        [0.0, 0.0, 0.0],
        [0.4, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let mut polygon = Primitive::new(TopologyKind::Polygons, positions.clone().into());
    polygon.polygon_face_sizes = Some(vec![4]);
    let mut triangles = Primitive::new(TopologyKind::Triangles, positions.into());
    triangles.indices = Some(vec![0, 1, 2, 0, 2, 3]);
    assert_eq!(
        canonical_geometry_hash(&scene(vec![polygon]), 1.0).unwrap(),
        canonical_geometry_hash(&scene(vec![triangles]), 1.0).unwrap()
    );
}
