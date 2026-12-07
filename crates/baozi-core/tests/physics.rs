use baozi_core::{
    AuthoredTransform, CollisionRole, GeometryRoleFilter, JointLimits, KinematicJoint,
    KinematicJointKind, LogicalMesh, Mat4, Material, Node, PhysicsMaterial, Positions, Primitive,
    Quat, RigidBodyKind, Scene, TopologyKind, ValidationError, Vec3, physics::RigidBodyPhysics,
};

fn body() -> RigidBodyPhysics {
    RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        3.0,
        [0.0, 0.5, 0.0],
        [2.0, 3.0, 4.0, 0.2, -0.4, 0.1],
    )
}

#[test]
fn checks_scale_normalized_inertia_pivots() {
    for scale in [1e-200, 1.0, 1e200] {
        let mut body = body();
        body.inertia_tensor = body.inertia_tensor.map(|value| value * scale);
        assert!(body.is_valid());
        for tensor in [
            [1.0, 1.0, 1.0, 2.0, 0.0, 0.0],
            [1.0, 1.0, 1.0, 0.9, 0.9, -0.9],
            [1e-10, 1.0, 1.0, 0.0, 0.0, 0.0],
        ] {
            body.inertia_tensor = tensor.map(|value| value * scale);
            assert!(!body.is_valid());
        }
    }

    for kind in [RigidBodyKind::Kinematic, RigidBodyKind::Static] {
        let mut body = RigidBodyPhysics::new(kind, 0.0, [0.0; 3], [0.0; 6]);
        assert!(body.is_valid());
        body.mass_kg = 1.0;
        assert!(body.is_valid());
        body.inertia_tensor[0] = -1.0;
        assert!(!body.is_valid());
        body.inertia_tensor[0] = 1.0;
        body.center_of_mass[0] = f64::INFINITY;
        assert!(!body.is_valid());
    }
}

#[test]
fn rejects_inertia_with_a_negative_exact_determinant() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let mut body = body();
    body.inertia_tensor = [
        1.9101115194830922e-9,
        1.0,
        1.0,
        4.370482256129786e-5,
        0.0,
        4.7823339472240255e-5,
    ];
    scene[node].rigid_body = Some(body);
    assert_eq!(
        scene.validate(),
        Err(ValidationError::InvalidRigidBody(node))
    );
}

#[test]
fn inertia_pivot_decisions_are_invariant_under_signed_axis_permutations() {
    let a = 2.0_f64.powi(-8);
    for (inertia, valid) in [
        (
            [
                1.0 + a,
                a,
                1.0,
                0.0,
                0.0,
                2.0_f64.powi(-4) * (1.0 - 2.0_f64.powi(-25)),
            ],
            false,
        ),
        (
            [
                1.0 + a,
                a,
                1.0,
                0.0,
                0.0,
                2.0_f64.powi(-4) * (1.0 - 2.0_f64.powi(-22)),
            ],
            true,
        ),
        // Equal diagonals must also choose an invariant leading minor.
        (
            [
                1.0,
                1.0,
                1.0,
                1.0 - 2.0_f64.powi(-30),
                0.0,
                2.0_f64.powi(-15),
            ],
            true,
        ),
    ] {
        let [xx, yy, zz, xy, xz, yz] = inertia;
        let matrix = [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]];
        for [i, j, k] in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            for mask in 0..8 {
                let [x, y, z] =
                    std::array::from_fn(|lane| if mask & (1 << lane) == 0 { 1.0 } else { -1.0 });
                let tensor = [
                    matrix[i][i],
                    matrix[j][j],
                    matrix[k][k],
                    x * y * matrix[i][j],
                    x * z * matrix[i][k],
                    y * z * matrix[j][k],
                ];
                assert_eq!(
                    RigidBodyPhysics::inertia_is_positive_definite(tensor),
                    valid,
                    "{tensor:?}"
                );
            }
        }
    }
}

#[test]
fn resolves_strict_pivot_thresholds_even_with_tiny_off_diagonal_entries() {
    let threshold = 1e-9_f64;
    for off_diagonal in [0.0, 1e-200] {
        for (last_diagonal, valid) in [
            (threshold.next_down(), false),
            (threshold, false),
            (threshold.next_up(), true),
        ] {
            let tensor = [1.0, 1.0, last_diagonal, 0.0, off_diagonal, 0.0];
            assert_eq!(
                RigidBodyPhysics::inertia_is_positive_definite(tensor),
                valid
            );
        }
    }
}

#[test]
fn validates_rigid_body_local_and_world_transforms() {
    let mut scene = Scene::new();
    let parent = scene.add_root_node(Node::new());
    let child = scene.add_child_node(parent, Node::new()).unwrap();
    scene[child].rigid_body = Some(body());
    let scaled = |scale| AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::from_array(scale),
    };
    scene[parent].transform = scaled([2.0; 3]);
    assert_eq!(scene.validate(), Ok(()));
    for node in [parent, child] {
        scene[node].transform = scaled([2.0_f32.powi(-21); 3]);
        assert_eq!(scene.validate(), Ok(()));
        scene[node].transform = scaled([1.0, 1.0005, 1.0]);
        assert_eq!(
            scene.validate(),
            Err(ValidationError::InvalidRigidBodyTransform(child))
        );
        scene[node].transform = scaled([1.0; 3]);
    }

    let shear = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [1.0, 0.0, 0.0, 0.0],
        [0.5, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]));
    let error = Err(ValidationError::InvalidRigidBodyTransform(child));
    for invalid in [
        scaled([2.0, 1.0, 1.0]),
        scaled([0.0; 3]),
        scaled([-1.0; 3]),
        shear,
    ] {
        scene[parent].transform = invalid;
        assert_eq!(scene.validate(), error);
    }
    scene[parent].transform = scaled([2.0, 1.0, 1.0]);
    scene[child].transform = scaled([0.5, 1.0, 1.0]);
    assert_eq!(scene.compute_world_transforms()[child], Mat4::IDENTITY);
    assert_eq!(scene.validate(), error);

    scene[child].rigid_body.as_mut().unwrap().mass_kg = 0.0;
    assert_eq!(
        scene.validate(),
        Err(ValidationError::InvalidRigidBody(child))
    );
}

#[test]
fn validates_joint_parent_axis_limits_and_dynamics() {
    let mut scene = Scene::new();
    let parent = scene.add_root_node(Node::new());
    let child = scene.add_child_node(parent, Node::new()).unwrap();
    let mut joint = KinematicJoint::new("hinge", KinematicJointKind::Revolute, [1.0, 0.0, 0.0]);
    joint.limits = Some(JointLimits::new(-1.0, 1.0));
    scene[parent].joint = Some(joint.clone());
    assert_eq!(scene.validate(), Err(ValidationError::InvalidJoint(parent)));
    scene[child].joint = scene[parent].joint.take();
    assert_eq!(scene.validate(), Ok(()));

    let mut invalid = joint.clone();
    invalid.axis = [0.5, 0.0, 0.0];
    scene[child].joint = Some(invalid);
    assert_eq!(scene.validate(), Err(ValidationError::InvalidJoint(child)));
    let mut invalid = joint.clone();
    invalid.limits.as_mut().unwrap().velocity = Some(-1.0);
    assert!(!invalid.is_valid());
    invalid.limits = Some(JointLimits::new(1.0, -1.0));
    assert!(!invalid.is_valid());
    invalid.limits = None;
    invalid.damping = Some(f64::NAN);
    assert!(!invalid.is_valid());
    for kind in [KinematicJointKind::Fixed, KinematicJointKind::Continuous] {
        let mut invalid = joint.clone();
        invalid.kind = kind;
        assert!(!invalid.is_valid());
    }

    scene[child].joint = Some(joint.clone());
    let sibling = scene.add_child_node(parent, Node::new()).unwrap();
    scene[sibling].joint = Some(joint);
    assert_eq!(
        scene.validate(),
        Err(ValidationError::DuplicateJointName("hinge".into()))
    );
}

fn articulated_scene() -> Scene {
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    let parent = scene.add_child_node(root, Node::new()).unwrap();
    let child = scene.add_child_node(parent, Node::new()).unwrap();
    scene[parent].rigid_body = Some(body());
    scene[parent].joint = Some(KinematicJoint::new(
        "mount",
        KinematicJointKind::Fixed,
        [0.0; 3],
    ));
    scene[child].rigid_body = Some(body());
    scene[child].joint = Some(KinematicJoint::new(
        "hinge",
        KinematicJointKind::Revolute,
        [0.0, 0.0, 1.0],
    ));
    let mut material = Material::default();
    let mut physics = PhysicsMaterial::default();
    assert!(physics.is_empty());
    physics.density_kg_m3 = Some(1800.0);
    material.physics = Some(physics);
    let material = scene.add_material(material);
    let mut primitive = Primitive::new(TopologyKind::Triangles, Positions::F32(vec![[0.0; 3]; 3]));
    primitive.material = Some(material);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(child, mesh).unwrap();
    scene[instance].collision_role = CollisionRole::Collision;
    scene
}

#[test]
fn preserves_simready_data_in_scene_composition() {
    let scene = articulated_scene();
    assert_eq!(scene.validate(), Ok(()));
    let mut combined = Scene::new();
    combined.add_root_node(Node::new());
    let ids = combined.append_cloned(&scene).unwrap();
    assert_eq!(combined[ids.nodes[2]].rigid_body, scene.nodes[2].rigid_body);
    assert_eq!(combined[ids.nodes[2]].joint, scene.nodes[2].joint);
    assert_eq!(
        combined[ids.mesh_instances[0]].collision_role,
        CollisionRole::Collision
    );
    assert_eq!(
        combined[ids.materials[0]].physics,
        scene.materials[0].physics
    );
    let prior = combined.clone();
    assert_eq!(
        combined.append_cloned(&scene),
        Err(ValidationError::DuplicateJointName("mount".into()))
    );
    assert_eq!(combined, prior);

    let extracted = combined.extract_subtree(ids.nodes[2]).unwrap();
    assert_eq!(extracted.nodes.len(), 3);
    assert_eq!(extracted.nodes[1].rigid_body, None);
    assert_eq!(extracted.nodes[1].joint, None);
    assert_eq!(extracted.nodes[2].parent, scene.nodes[2].parent);
    assert_eq!(extracted.nodes[2].joint, scene.nodes[2].joint);
    assert_eq!(extracted.nodes[2].rigid_body, scene.nodes[2].rigid_body);
    assert_eq!(
        extracted.mesh_instances[0].collision_role,
        CollisionRole::Collision
    );
    assert_eq!(extracted.materials[0].physics, scene.materials[0].physics);
    assert_eq!(extracted.validate(), Ok(()));

    let animations = scene.extract_animations().unwrap();
    assert_eq!(animations.nodes[2].joint, scene.nodes[2].joint);
    assert_eq!(animations.nodes[2].rigid_body, scene.nodes[2].rigid_body);
    assert_eq!(animations.validate(), Ok(()));
}

#[test]
fn selects_roles_and_rejects_invalid_physical_materials() {
    for (role, visual, collision) in [
        (CollisionRole::Visual, true, false),
        (CollisionRole::Collision, false, true),
        (CollisionRole::VisualAndCollision, true, true),
    ] {
        assert_eq!(role.matches(GeometryRoleFilter::VisualOnly), visual);
        assert_eq!(role.matches(GeometryRoleFilter::CollisionOnly), collision);
        assert!(role.matches(GeometryRoleFilter::All));
    }
    let mut scene = articulated_scene();
    scene.materials[0].physics.as_mut().unwrap().restitution = Some(1.1);
    assert_eq!(scene.validate(), Err(ValidationError::InvalidMaterial(0)));
}

#[cfg(feature = "serde")]
#[test]
fn serializes_authored_physics_and_round_trips() {
    let scene = articulated_scene();
    let encoded = serde_json::to_value(&scene).unwrap();
    assert_eq!(encoded["materials"][0]["physics"]["density_kg_m3"], 1800.0);
    assert_eq!(encoded["nodes"][2]["joint"]["name"], "hinge");
    assert_eq!(encoded["nodes"][2]["rigid_body"]["mass_kg"], 3.0);
    assert_eq!(encoded["mesh_instances"][0]["collision_role"], "Collision");
    assert_eq!(serde_json::from_value::<Scene>(encoded).unwrap(), scene);
}
