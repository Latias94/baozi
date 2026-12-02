use baozi_core::{
    Aabb, AuthoredTransform, Axis, LogicalMesh, Mat4, Node, NormalizeAnchor, Primitive, Quat,
    Scene, SceneFitError, TopologyKind, Vec3,
};

fn points(values: Vec<[f64; 3]>) -> LogicalMesh {
    LogicalMesh::new(vec![Primitive::new(TopologyKind::Points, values.into())])
}

#[test]
fn scene_fit_uses_placed_and_unplaced_geometry_and_signed_up_axis() {
    let mut scene = Scene::new();
    scene.add_mesh(points(vec![[2.0, 4.0, 6.0], [6.0, 8.0, 10.0]]));
    let mesh = scene.add_mesh(points(vec![[0.0; 3]]));
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: [10.0, 12.0, 14.0].into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let node = scene.add_root_node(node);
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::Trs {
        translation: [-2.0, 0.0, 0.0].into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }]);

    let fit = scene
        .fit_transform(NormalizeAnchor::Center, Some(4.0))
        .unwrap();
    assert_eq!(
        fit.transform_point3_f64([2.0, 4.0, 6.0]),
        [-1.5, -2.0, -2.0]
    );
    assert_eq!(fit.transform_point3_f64([8.0, 12.0, 14.0]), [1.5, 2.0, 2.0]);

    let fit = scene
        .fit_transform(NormalizeAnchor::None, Some(4.0))
        .unwrap();
    assert_eq!(fit.transform_point3(Vec3::ZERO), Vec3::ZERO);
    assert_eq!(fit.transform_point3_f64([8.0, 12.0, 14.0]), [4.0, 6.0, 7.0]);

    let fit = scene
        .fit_transform(NormalizeAnchor::GroundOnUpAxis, None)
        .unwrap();
    assert_eq!(fit.transform_point3_f64([2.0, 4.0, 6.0]), [-3.0, 0.0, -4.0]);
    scene.space.up_axis = Some(Axis::NegZ);
    let fit = scene
        .fit_transform(NormalizeAnchor::GroundOnUpAxis, None)
        .unwrap();
    assert_eq!(
        fit.transform_point3_f64([2.0, 4.0, 6.0]),
        [-3.0, -4.0, -8.0]
    );
    assert_eq!(fit.transform_point3_f64([8.0, 12.0, 14.0]), [3.0, 4.0, 0.0]);
}

#[test]
fn scene_fit_handles_empty_point_and_wide_bounds() {
    let mut scene = Scene::new();
    assert_eq!(
        scene.fit_transform(NormalizeAnchor::Center, Some(1.0)),
        None
    );

    let mesh = scene.add_mesh(points(vec![[4.0, 3.0, 2.0]]));
    let fit = scene
        .fit_transform(NormalizeAnchor::Center, Some(1.0))
        .unwrap();
    assert_eq!(fit.transform_point3_f64([4.0, 3.0, 2.0]), [0.0; 3]);
    assert_eq!(fit.transform_vector3(Vec3::ONE), Vec3::ONE);

    let node = scene.add_root_node(Node::new());
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].instance_transforms = Some(Vec::new());
    assert_eq!(
        scene.fit_transform(NormalizeAnchor::Center, Some(1.0)),
        None
    );

    let wide = f64::from(f32::MAX);
    scene[instance].instance_transforms = None;
    scene[mesh] = points(vec![[-wide, 0.0, 0.0], [wide, 0.0, 0.0]]);
    assert_eq!(
        scene.compute_bounds().map(Aabb::max_extent),
        Some(f32::INFINITY)
    );
    let fit = scene
        .fit_transform(NormalizeAnchor::Center, Some(f32::MAX))
        .unwrap();
    assert_eq!(fit.columns[0][0], 0.5);
    assert_eq!(
        fit.transform_point3_f64([wide, 0.0, 0.0]),
        [wide * 0.5, 0.0, 0.0]
    );
    assert_eq!(
        scene.fit_transform(NormalizeAnchor::None, None),
        Some(Mat4::IDENTITY)
    );
}

#[test]
fn scene_fit_rejects_invalid_extents_and_unrepresentable_transforms() {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(points(vec![[0.0; 3], [1.0, 0.0, 0.0]]));
    for invalid in [0.0, -1.0, f32::INFINITY, f32::NAN] {
        assert_eq!(
            scene.fit_transform(NormalizeAnchor::None, Some(invalid)),
            None
        );
    }
    scene[mesh] = points(vec![[0.0; 3], [1e-100, 0.0, 0.0]]);
    assert_eq!(scene.fit_transform(NormalizeAnchor::None, Some(1.0)), None);
    scene[mesh] = points(vec![[1e100, 1.0, 1.0]]);
    assert_eq!(scene.fit_transform(NormalizeAnchor::Center, None), None);
    scene[mesh] = points(vec![[1e11, 0.0, 0.0], [1e11 + 1.0, 0.0, 0.0]]);
    assert_eq!(
        scene.fit_transform(NormalizeAnchor::Center, Some(1.0)),
        None
    );
    // Coincident F64 points far from the origin also fail the f32 anchor precision guard.
    scene[mesh] = points(vec![[1e12, 0.0, 0.0]]);
    assert_eq!(
        scene.fit_transform(NormalizeAnchor::Center, Some(1.0)),
        None
    );
}

#[test]
fn scene_fit_rejects_a_placement_that_would_collapse_under_the_new_root() {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(points(vec![[0.0; 3], [2_f64.powi(200), 0.0, 0.0]]));
    let mut node = Node::new();
    node.transform = scale_x(2_f32.powi(-100));
    let node = scene.add_root_node(node);
    scene.add_mesh_instance(node, mesh).unwrap();
    scene.validate().unwrap();
    assert_eq!(
        scene.fit_transform(NormalizeAnchor::Center, Some(1.0)),
        None
    );
}

#[test]
fn scene_fit_checks_extent_against_the_requested_target() {
    let mut scene = Scene::new();
    scene.add_mesh(points(vec![[0.0; 3], [1e45, 0.0, 0.0]]));
    assert!(matches!(
        scene.try_fit_transform_with_worlds(NormalizeAnchor::None, Some(1.0), None),
        Err(SceneFitError::Unrepresentable)
    ));
}

#[test]
fn scene_fit_can_rescale_a_hierarchy_whose_unfitted_world_matrix_overflows() {
    let mut scene = Scene::new();
    let limit = 2_f64.powi(-100);
    let mesh = scene.add_mesh(points(vec![[0.0; 3], [limit, 0.0, 0.0]]));
    let mut node = Node::new();
    node.transform = scale_x(2_f32.powi(100));
    let root = scene.add_root_node(node.clone());
    let child = scene.add_child_node(root, node).unwrap();
    scene.add_mesh_instance(child, mesh).unwrap();
    scene.validate().unwrap();

    let (_, worlds) = scene
        .try_fit_transform_with_worlds(NormalizeAnchor::Center, Some(1.0), None)
        .unwrap()
        .unwrap();
    assert_eq!(
        worlds[child].transform_point3_f64([0.0; 3]),
        [-0.5, 0.0, 0.0]
    );
    assert_eq!(
        worlds[child].transform_point3_f64([limit, 0.0, 0.0]),
        [0.5, 0.0, 0.0]
    );
}

fn scale_x(value: f32) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(value, 1.0, 1.0),
    }
}
