use baozi_core::{
    AuthoredTransform, LogicalMesh, Mat4, MeshId, Node, Positions, Primitive, Quat, Scene,
    SceneSpace, TopologyKind, Vec3,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::MemoryAssetResolver;
use baozi_model::lower::validate_f32_quantization_safety;
use baozi_model::recipe::{InstanceNode, NodeDef};
use baozi_model::{CompileOptions, ModelBudget, ModelErrorKind, RecipeBuilder, compile_recipe};

#[test]
fn local_positions_round_before_placement() {
    let mut scene = scene_with_mesh(vec![triangle([
        [10_000_001.25, 0.0, 0.0],
        [10_000_002.25, 0.0, 0.0],
        [10_000_001.25, 1.0, 0.0],
    ])]);
    validate_f32_quantization_safety(&scene).unwrap();

    let mut node = Node::new();
    node.transform = translation(0.5);
    let id = scene.add_root_node(node);
    scene.add_mesh_instance(id, MeshId::new(0)).unwrap();

    assert_precision_collapse(&scene);
}

#[test]
fn native_world_composition_includes_hierarchy_and_instance_transforms() {
    let mut scene = scene_with_mesh(vec![triangle([
        [0.0, 0.0, 0.0],
        [2.0_f64.powi(-24), 0.0, 0.0],
        [0.0, 1.0, 0.0],
    ])]);
    let mut parent = Node::new();
    parent.transform = translation(10_000_001.0);
    let parent = scene.add_root_node(parent);
    let mut child = Node::new();
    child.transform = translation(0.5);
    let child = scene.add_child_node(parent, child).unwrap();
    let instance = scene.add_mesh_instance(child, MeshId::new(0)).unwrap();
    scene
        .mesh_instance_mut(instance)
        .unwrap()
        .instance_transforms = Some(vec![translation(-10_000_001.0)]);

    // Composing the first two translations in the native world matrices rounds up.
    let worlds = scene.compute_world_transforms();
    let placed = scene.placements(&worlds).next().unwrap();
    assert_eq!(placed.transform.columns[3][0], 1.0);
    assert_precision_collapse(&scene);
}

#[test]
fn placement_arithmetic_rounds_at_single_precision() {
    let mut scene = scene_with_mesh(vec![triangle([
        [100_000_000.0, 1.0, -100_000_000.0],
        [100_000_000.0, 2.0, -100_000_000.0],
        [100_000_000.0, 1.0, -99_999_992.0],
    ])]);
    let mut node = Node::new();
    // Single-precision evaluation loses y while adding it to x in x + y + z.
    node.transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [1.0, 0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [1.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]));
    let node = scene.add_root_node(node);
    scene.add_mesh_instance(node, MeshId::new(0)).unwrap();

    assert_precision_collapse(&scene);
}

#[test]
fn closed_shell_volume_is_checked_per_geometric_component() {
    let flat_after_rounding = tetrahedron(0.0, 2.0_f64.powi(-26));
    let stable = tetrahedron(4.0, 1.0);
    validate_f32_quantization_safety(&scene_with_mesh(stable.clone())).unwrap();

    // An open surface keeps all its triangle areas even when its points become coplanar.
    validate_f32_quantization_safety(&scene_with_mesh(flat_after_rounding[..3].to_vec())).unwrap();

    // Each face is its own primitive. The second shell still has nonzero volume.
    let scene = scene_with_mesh(stable.into_iter().chain(flat_after_rounding).collect());
    let error = validate_f32_quantization_safety(&scene).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::PrecisionCollapse);
    assert!(error.to_string().contains("signed volume"), "{error}");
}

#[test]
fn closed_shell_volume_sign_is_preserved_in_mirrored_placements() {
    let outer = tetrahedron_faces(
        [
            [0.0, 0.0, 0.0],
            [8.0, 0.0, 0.0],
            [0.0, 8.0, 0.0],
            [0.0, 0.0, 8.0],
        ],
        false,
    );
    let inner = tetrahedron_faces(
        [
            [1.0, 1.0, 1.0],
            [2.0, 1.0, 1.0],
            [1.0, 2.0, 1.0],
            [1.0, 1.0, 2.0],
        ],
        true,
    );
    let mut scene = scene_with_mesh(outer.into_iter().chain(inner).collect());
    let mut mirror = Node::new();
    mirror.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    let mirror = scene.add_root_node(mirror);
    scene.add_mesh_instance(mirror, MeshId::new(0)).unwrap();

    validate_f32_quantization_safety(&scene).unwrap();
}

#[test]
fn closed_shell_can_collapse_only_after_a_mirrored_placement() {
    let mut scene = scene_with_mesh(tetrahedron_faces(
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.25, 0.25, 2.0_f64.powi(-26)],
        ],
        false,
    ));
    validate_f32_quantization_safety(&scene).unwrap();
    let mut node = Node::new();
    node.name = Some("mirror".into());
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(0.0, 0.0, 1.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-1.0, 1.0, 1.0),
    };
    let node = scene.add_root_node(node);
    scene.add_mesh_instance(node, MeshId::new(0)).unwrap();

    let error = validate_f32_quantization_safety(&scene).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::PrecisionCollapse);
    assert!(error.to_string().contains("signed volume"), "{error}");
    assert!(error.to_string().contains("mirror"), "{error}");
}

#[test]
fn edge_incidences_must_be_exactly_one_opposing_pair() {
    let mut nonmanifold = tetrahedron(0.0, 2.0_f64.powi(-26));
    nonmanifold.push(nonmanifold[0].clone());
    validate_f32_quantization_safety(&scene_with_mesh(nonmanifold)).unwrap();

    let mut inconsistent = tetrahedron(0.0, 2.0_f64.powi(-26));
    inconsistent[0].indices = Some(vec![0, 2, 1]);
    validate_f32_quantization_safety(&scene_with_mesh(inconsistent)).unwrap();
}

#[test]
fn volume_sign_flip_is_rejected_in_either_orientation() {
    let ulp = f64::from(f32::EPSILON);
    let vertices = [
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [0.0, 1.0, 1.0 + ulp],
        [0.25, 0.25, 1.0 + 0.375 * ulp],
    ];
    // The apex rounds below its sloping base while each triangle keeps its winding.
    for reverse in [false, true] {
        let scene = scene_with_mesh(tetrahedron_faces(vertices, reverse));
        let error = validate_f32_quantization_safety(&scene).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::PrecisionCollapse);
        assert!(error.to_string().contains("signed volume"), "{error}");
    }
}

#[test]
fn external_part_checks_polygon_corners() {
    let mut scene = scene_with_mesh(vec![quad([
        [1.0, 0.0, 0.0],
        [1.0 + 2.0_f64.powi(-26), 0.0, 0.0],
        [1.0 + 2.0_f64.powi(-26), 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ])]);
    let recipe = RecipeBuilder::new()
        .define(
            "part",
            NodeDef::ExternalPart {
                logical_ref: "quad".into(),
            },
        )
        .root(InstanceNode::new("part"))
        .build()
        .unwrap();
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, MeshId::new(0)).unwrap();
    let mut resolver = MemoryAssetResolver::new();
    resolver.insert("quad", scene);
    let options = CompileOptions {
        validate_f32_export_precision: true,
        ..CompileOptions::default()
    };

    let error = compile_recipe(
        &recipe,
        &ModelBudget::default(),
        &options,
        &mut resolver,
        CsgControl::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::PrecisionCollapse);
    assert!(error.to_string().contains("weld"), "{error}");
}

#[test]
fn convex_quad_uses_the_delivery_diagonal() {
    // Only diagonal 0–2 exposes the collinear vertices after quantization.
    let scene = scene_with_mesh(vec![quad([
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [2.0, 1.0 + 2.0_f64.powi(-26), 0.0],
        [0.0, 2.0, 0.0],
    ])]);
    let error = validate_f32_quantization_safety(&scene).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::PrecisionCollapse);
    assert!(error.to_string().contains("area or winding"), "{error}");
}

fn assert_precision_collapse(scene: &Scene) {
    assert_eq!(
        validate_f32_quantization_safety(scene).unwrap_err().kind,
        ModelErrorKind::PrecisionCollapse
    );
}

fn scene_with_mesh(primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.meshes.push(LogicalMesh::new(primitives));
    scene
}

fn translation(x: f32) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: Vec3::new(x, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn triangle(positions: [[f64; 3]; 3]) -> Primitive {
    Primitive::new(TopologyKind::Triangles, Positions::F64(positions.to_vec()))
}

fn quad(positions: [[f64; 3]; 4]) -> Primitive {
    let mut primitive = Primitive::new(TopologyKind::Polygons, Positions::F64(positions.to_vec()));
    primitive.polygon_face_sizes = Some(vec![4]);
    primitive
}

fn tetrahedron(x: f64, height: f64) -> Vec<Primitive> {
    tetrahedron_faces(
        [
            [x, 0.0, 1.0],
            [x + 1.0, 0.0, 1.0],
            [x, 1.0, 1.0],
            [x + 0.25, 0.25, 1.0 + height],
        ],
        false,
    )
}

fn tetrahedron_faces(vertices: [[f64; 3]; 4], reverse: bool) -> Vec<Primitive> {
    [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]]
        .map(|mut face| {
            if reverse {
                face.swap(1, 2);
            }
            triangle(face.map(|index| vertices[index]))
        })
        .to_vec()
}
