use baozi_core::*;
use baozi_postprocess::{
    ConvertSpace, NormalizeMode, NormalizeScene, OptimizeGraph, OptimizeMeshes, PassContext,
    Pipeline, PostProcessPass, PreTransformVertices, RemoveRedundantMaterials,
};

fn body() -> RigidBodyPhysics {
    RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        3.0,
        [1.0, 2.0, 3.0],
        [2.0, 3.0, 4.0, 0.25, -0.5, 0.125],
    )
}

fn surface(density: f64, friction: f64) -> Material {
    let mut physics = PhysicsMaterial::default();
    physics.density_kg_m3 = Some(density);
    physics.static_friction = Some(friction);
    physics.dynamic_friction = Some(0.25);
    physics.restitution = Some(0.5);
    let mut material = Material::default();
    material.physics = Some(physics);
    material
}

fn articulated_scene() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let base = scene.add_root_node(Node::new());
    scene[base].rigid_body = Some(body());
    for (name, kind) in [
        ("hinge", KinematicJointKind::Revolute),
        ("slide", KinematicJointKind::Prismatic),
        ("spin", KinematicJointKind::Continuous),
        ("weld", KinematicJointKind::Fixed),
    ] {
        let mut node = Node::new();
        let axis = if kind == KinematicJointKind::Fixed {
            [0.0; 3]
        } else {
            [0.0, 1.0, 0.0]
        };
        let mut joint = KinematicJoint::new(name, kind, axis);
        if matches!(
            kind,
            KinematicJointKind::Prismatic | KinematicJointKind::Revolute
        ) {
            let mut limits = JointLimits::new(-0.25, 0.75);
            limits.effort = Some(12.0);
            limits.velocity = Some(0.5);
            joint.limits = Some(limits);
        }
        node.joint = Some(joint);
        scene.add_child_node(base, node).unwrap();
    }
    scene.add_material(surface(1000.0, 0.5));
    scene
}

#[test]
fn converts_physics_basis_and_units() {
    for (target_unit, units) in [(1.0, 1.0), (0.001, 1000.0)] {
        let mut scene = articulated_scene();
        let mut target = SceneSpace::BLENDER;
        target.unit_scale_to_meters = Some(target_unit);
        ConvertSpace::new(target)
            .run(&mut scene, &mut PassContext::default())
            .unwrap();

        assert_eq!(scene.space, target);
        let rigid = scene.nodes[0].rigid_body.unwrap();
        assert_eq!(rigid.mass_kg, 3.0);
        assert_eq!(
            rigid.center_of_mass,
            [1.0, -3.0, 2.0].map(|value| value * units)
        );
        assert_eq!(
            rigid.inertia_tensor,
            [2.0, 4.0, 3.0, 0.5, 0.25, -0.125].map(|value| value * units * units)
        );
        let hinge = scene.nodes[1].joint.as_ref().unwrap();
        let slide = scene.nodes[2].joint.as_ref().unwrap();
        assert_eq!(hinge.axis, [0.0, 0.0, 1.0]);
        assert_eq!(slide.axis, hinge.axis);
        let angular = hinge.limits.unwrap();
        let linear = slide.limits.unwrap();
        assert_eq!(
            [angular.lower, angular.upper, angular.velocity.unwrap()],
            [-0.25, 0.75, 0.5]
        );
        assert_eq!(
            [linear.lower, linear.upper, linear.velocity.unwrap()],
            [-0.25, 0.75, 0.5].map(|value| value * units)
        );
        assert_eq!(linear.effort, Some(12.0));
        assert_eq!(scene.nodes[4].joint.as_ref().unwrap().axis, [0.0; 3]);
        assert_eq!(scene.materials[0].physics, surface(1000.0, 0.5).physics);
        assert_eq!(scene.validate(), Ok(()));
    }
}

#[test]
fn handedness_flip_maps_angular_axes_as_axial_vectors() {
    let mut scene = articulated_scene();
    ConvertSpace::directx()
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    let rigid = scene.nodes[0].rigid_body.unwrap();
    assert_eq!(rigid.center_of_mass, [-1.0, 2.0, 3.0]);
    assert_eq!(rigid.inertia_tensor, [2.0, 3.0, 4.0, -0.25, 0.5, 0.125]);
    assert_eq!(
        scene.nodes[1].joint.as_ref().unwrap().axis,
        [0.0, -1.0, 0.0]
    );
    assert_eq!(scene.nodes[2].joint.as_ref().unwrap().axis, [0.0, 1.0, 0.0]);
    assert_eq!(
        scene.nodes[3].joint.as_ref().unwrap().axis,
        [0.0, -1.0, 0.0]
    );
    assert_eq!(scene.validate(), Ok(()));
}

#[test]
fn rejects_physics_overflow_before_editing_scene_space() {
    let mut scene = articulated_scene();
    scene.nodes[0].rigid_body.as_mut().unwrap().inertia_tensor =
        [1e308, 1e308, 1e308, 0.0, 0.0, 0.0];
    let previous = scene.clone();
    let mut target = SceneSpace::BLENDER;
    target.unit_scale_to_meters = Some(0.001);
    let error = ConvertSpace::new(target)
        .run(&mut scene, &mut PassContext::default())
        .unwrap_err();
    assert!(error.to_string().contains("rigid-body"), "{error}");
    assert_eq!(scene, previous);
}

#[test]
fn deduplicates_materials_using_physical_properties() {
    let mut scene = Scene::new();
    scene.add_material(surface(1000.0, 0.0));
    scene.add_material(surface(1000.0, -0.0));
    scene.add_material(surface(2000.0, 0.0));
    scene.add_material(surface(1000.0, 0.5));
    Pipeline::new()
        .with(RemoveRedundantMaterials::default().with_prune_unused(false))
        .run(&mut scene)
        .unwrap();
    assert_eq!(
        scene.materials,
        vec![
            surface(1000.0, 0.0),
            surface(2000.0, 0.0),
            surface(1000.0, 0.5)
        ]
    );
}

fn attach_triangle(scene: &mut Scene, node: NodeId, role: CollisionRole) -> MeshInstanceId {
    let primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let id = scene.add_mesh_instance(node, mesh).unwrap();
    scene[id].collision_role = role;
    id
}

#[test]
fn graph_optimization_and_pretransform_keep_joint_link_placements() {
    let mut scene = Scene::new();
    let ancestor = scene.add_root_node(Node::new());
    let base = scene.add_child_node(ancestor, Node::new()).unwrap();
    scene[base].transform = AuthoredTransform::Trs {
        translation: [1.0, 2.0, 3.0].into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let child = scene.add_child_node(base, Node::new()).unwrap();
    scene[child].rigid_body = Some(body());
    scene[child].joint = Some(KinematicJoint::new(
        "hinge",
        KinematicJointKind::Revolute,
        [0.0, 0.0, 1.0],
    ));
    let base_visual = attach_triangle(&mut scene, base, CollisionRole::Visual);
    let visual = attach_triangle(&mut scene, child, CollisionRole::Visual);
    let proxy = attach_triangle(&mut scene, child, CollisionRole::Collision);
    scene.add_root_node(Node::new());
    let joint = scene[child].joint.clone();

    Pipeline::new()
        .with(PreTransformVertices)
        .with(OptimizeGraph::default())
        .run(&mut scene)
        .unwrap();
    assert_eq!(scene.nodes.len(), 3);
    assert_eq!(scene[child].parent, Some(base));
    assert_eq!(scene[child].joint, joint);
    assert_eq!(scene[child].rigid_body, Some(body()));
    assert_eq!(scene[base].mesh_instances, [base_visual]);
    assert_eq!(scene[child].mesh_instances, [visual, proxy]);
    assert_eq!(scene[visual].collision_role, CollisionRole::Visual);
    assert_eq!(scene[proxy].collision_role, CollisionRole::Collision);
    assert_eq!(scene.validate(), Ok(()));
}

#[test]
fn mesh_optimization_only_merges_instances_with_matching_roles() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    for role in [
        CollisionRole::Visual,
        CollisionRole::Collision,
        CollisionRole::Collision,
        CollisionRole::VisualAndCollision,
    ] {
        attach_triangle(&mut scene, node, role);
    }
    Pipeline::new()
        .with(OptimizeMeshes::default())
        .run(&mut scene)
        .unwrap();
    let roles: Vec<_> = scene
        .mesh_instances
        .iter()
        .map(|instance| instance.collision_role)
        .collect();
    assert_eq!(
        roles,
        [
            CollisionRole::Visual,
            CollisionRole::Collision,
            CollisionRole::VisualAndCollision
        ]
    );
    assert_eq!(scene.meshes[1].primitives[0].positions.len(), 6);
    assert_eq!(scene.validate(), Ok(()));
}

#[test]
fn baked_normalization_copies_collision_roles_from_repeated_placements() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let proxies = attach_triangle(&mut scene, node, CollisionRole::Collision);
    scene[proxies].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 2]);
    NormalizeScene::unit_box()
        .with_mode(NormalizeMode::BakeGeometry)
        .run(&mut scene, &mut PassContext::default())
        .unwrap();
    assert_eq!(scene.mesh_instances.len(), 2);
    assert!(
        scene
            .mesh_instances
            .iter()
            .all(|instance| instance.collision_role == CollisionRole::Collision)
    );
    assert_eq!(scene.validate(), Ok(()));
}

#[test]
fn normalization_rejects_an_invalid_rigid_body_fit_without_editing_the_scene() {
    let mut scene = articulated_scene();
    let id = attach_triangle(&mut scene, NodeId(0), CollisionRole::Visual);
    let mesh = scene[id].mesh;
    scene[mesh].primitives[0].positions = Positions::F32(vec![
        [0.0, 0.0, 0.0],
        [2_000_000.0, 0.0, 0.0],
        [0.0, 2_000_000.0, 0.0],
    ]);
    let prior = scene.clone();
    for mode in [NormalizeMode::RootTransform, NormalizeMode::BakeGeometry] {
        assert!(
            NormalizeScene::unit_box()
                .with_mode(mode)
                .run(&mut scene, &mut PassContext::default())
                .is_err()
        );
        assert_eq!(scene, prior);
    }
}
