use baozi_core::{AuthoredTransform, Node, Quat, Scene, SceneSpace, Vec3};

use crate::Exporter;

#[test]
fn link_frames_omit_roundoff_on_cardinal_poses() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let parent = scene.add_root_node(Node::new());
    let mut child = Node::new();
    child.name = Some("jaw".into());
    child.transform = AuthoredTransform::Trs {
        translation: Vec3::new(-1.22e-16, 0.0, 0.03125),
        rotation: Quat::from_xyzw(0.0, 1.0, 0.0, -6.12e-17),
        scale: Vec3::ONE,
    };
    scene.add_child_node(parent, child).unwrap();
    let formats = Exporter::default();
    let cases = [
        #[cfg(feature = "format-urdf")]
        (
            "jaw.urdf",
            "xyz=\"0 0 0.03125\" rpy=\"3.141592653589793 0 3.141592653589793\"",
        ),
        #[cfg(feature = "format-mjcf")]
        ("jaw.mjcf", "pos=\"0 0 0.03125\" quat=\"0 0 1 0\""),
    ];
    for (filename, expected) in cases {
        let (xml, _) = formats.export_to_bytes(filename, &scene).unwrap();
        let xml = String::from_utf8(xml).unwrap();
        assert!(xml.contains(expected), "{xml}");
    }
}
