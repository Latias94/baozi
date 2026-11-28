use baozi_core::{AuthoredTransform, Camera, Light, LightKind, Node, Quat, Scene, Vec3};
use baozi_eval::{EvalError, ScenePose, world_camera_frame, world_light_frame};

#[test]
fn world_frames_keep_camera_reflection_and_light_direction() {
    let mut scene = Scene::new();
    let camera = scene.add_camera(Camera::default());
    let point = scene.add_light(Light::new(LightKind::Point { range: None }, [1.0; 3], 1.0));
    let directional = scene.add_light(Light::new(LightKind::Directional, [1.0; 3], 1.0));
    let mut parent = Node::new();
    parent.transform = AuthoredTransform::Trs {
        translation: Vec3::new(3.0, -2.0, 1.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(-2.0, 3.0, 4.0),
    };
    let parent = scene.add_root_node(parent);
    let mut child = Node::new();
    child.transform = AuthoredTransform::Trs {
        translation: Vec3::new(1.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    child.cameras.push(camera);
    child.lights.extend([point, directional]);
    let child = scene.add_child_node(parent, child).unwrap();
    let pose = ScenePose::from_rest(&scene).unwrap();

    let camera_frame = world_camera_frame(&scene, pose.worlds(), child, camera).unwrap();
    assert_eq!(camera_frame.position, Vec3::new(1.0, -2.0, 1.0));
    assert_eq!(camera_frame.forward, Vec3::new(0.0, 0.0, -1.0));
    assert_eq!(camera_frame.up, Vec3::new(0.0, 1.0, 0.0));
    assert_eq!(camera_frame.right, Vec3::new(-1.0, 0.0, 0.0));
    assert!(camera_frame.reflected);
    let spot_frame = world_light_frame(&scene, pose.worlds(), child, directional).unwrap();
    assert_eq!(spot_frame.position, camera_frame.position);
    assert_eq!(spot_frame.forward, Some(camera_frame.forward));
    assert_eq!(
        world_light_frame(&scene, pose.worlds(), child, point)
            .unwrap()
            .forward,
        None
    );
    assert!(matches!(
        world_camera_frame(&scene, pose.worlds(), parent, camera),
        Err(EvalError::InvalidData(_))
    ));
}

#[test]
fn pose_rejects_an_overflowing_hierarchy() {
    let mut scene = Scene::new();
    let mut node = Node::new();
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::new(f32::MAX, 1.0, 1.0),
    };
    let parent = scene.add_root_node(node.clone());
    scene.add_child_node(parent, node).unwrap();
    scene.validate().unwrap();
    assert!(matches!(
        ScenePose::from_rest(&scene),
        Err(EvalError::NonFinite("world transform"))
    ));
}
