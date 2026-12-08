use baozi_core::{
    JointMimic, KinematicJoint, KinematicJointKind, Node, NodeId, Scene, ValidationError,
};

fn joint(name: &str, leader: Option<&str>) -> Node {
    let mut node = Node::new();
    let mut joint = KinematicJoint::new(name, KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]);
    joint.mimic = leader.map(|leader| JointMimic {
        joint: leader.into(),
        multiplier: -0.5,
        offset: 0.125,
    });
    node.joint = Some(joint);
    node
}

#[test]
fn validates_mimic_chains_independently_of_node_order() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(Node::new());
    let third = scene
        .add_child_node(base, joint("third", Some("second")))
        .unwrap();
    let first = scene.add_child_node(base, joint("first", None)).unwrap();
    let second = scene
        .add_child_node(base, joint("second", Some("first")))
        .unwrap();
    scene.validate().unwrap();

    for (leader, multiplier, offset) in [
        ("missing", -0.5, 0.125),
        ("third", -0.5, 0.125),
        ("second", -0.5, 0.125),
        ("first", f64::NAN, 0.125),
        ("first", -0.5, f64::INFINITY),
    ] {
        scene[second].joint.as_mut().unwrap().mimic = Some(JointMimic {
            joint: leader.into(),
            multiplier,
            offset,
        });
        assert!(
            scene.validate().is_err(),
            "accepted {leader} {multiplier} {offset}"
        );
    }
    scene[second].joint = joint("second", Some("first")).joint;
    scene[first].joint = joint("first", Some("third")).joint;
    assert!(
        matches!(scene.validate(), Err(ValidationError::InvalidJointMimic(id, _)) if id == third)
    );
}

#[test]
fn validates_and_remaps_collision_filter_endpoints() {
    let mut source = Scene::new();
    let outside = source.add_root_node(Node::new());
    let root = source.add_root_node(Node::new());
    let child = source.add_child_node(root, Node::new()).unwrap();
    source.collision_filter_pairs = vec![[child, root], [root, outside]];
    source.validate().unwrap();

    let subtree = source.extract_subtree(root).unwrap();
    assert_eq!(subtree.collision_filter_pairs, [[NodeId(1), NodeId(0)]]);
    subtree.validate().unwrap();

    let mut destination = Scene::new();
    let a = destination.add_root_node(Node::new());
    let b = destination.add_root_node(Node::new());
    destination.collision_filter_pairs.push([a, b]);
    let map = destination.append_cloned(&source).unwrap();
    assert_eq!(
        destination.collision_filter_pairs,
        [[a, b], [map[child], map[root]], [map[root], map[outside]]]
    );
    assert_eq!(destination[map[child]].parent, Some(map[root]));
    destination.validate().unwrap();

    source.collision_filter_pairs.push([root, root]);
    assert!(
        matches!(source.validate(), Err(ValidationError::SelfCollisionFilter(id)) if id == root)
    );
    *source.collision_filter_pairs.last_mut().unwrap() = [root, NodeId(99)];
    assert!(matches!(
        source.validate(),
        Err(ValidationError::InvalidId { id: 99, .. })
    ));
}

#[cfg(feature = "serde")]
#[test]
fn new_physics_fields_default_when_reading_old_scene_payloads() {
    use baozi_core::{RigidBodyKind, RigidBodyPhysics};

    let mut scene = Scene::new();
    let base = scene.add_root_node(Node::new());
    let leader = scene.add_child_node(base, joint("leader", None)).unwrap();
    scene[base].rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Static,
        0.0,
        [0.0; 3],
        [0.0; 6],
    ));
    let follower = scene
        .add_child_node(leader, joint("follower", None))
        .unwrap();
    let serialized = serde_json::to_string(&scene).unwrap();
    for key in [
        "virtual_inertia",
        "mimic",
        "qpos0",
        "collision_filter_pairs",
    ] {
        assert!(!serialized.contains(key));
    }
    assert_eq!(serde_json::from_str::<Scene>(&serialized).unwrap(), scene);

    scene[base].rigid_body.as_mut().unwrap().virtual_inertia = true;
    scene[leader].joint.as_mut().unwrap().qpos0 = Some(0.25);
    scene[follower].joint.as_mut().unwrap().mimic =
        joint("follower", Some("leader")).joint.unwrap().mimic;
    scene.collision_filter_pairs.push([leader, follower]);
    let serialized = serde_json::to_string(&scene).unwrap();
    assert_eq!(serde_json::from_str::<Scene>(&serialized).unwrap(), scene);
}
