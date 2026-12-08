#![forbid(unsafe_code)]
#![cfg(any(feature = "urdf", feature = "mjcf"))]

use baozi_core::Scene;
use baozi_import::Importer;

fn assert_slider_world(scene: &Scene) {
    let (id, slider) = scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("slider"))
        .unwrap();
    assert!(slider.transform_f64.is_some());
    assert_eq!(
        slider.local_transform_f64().to_matrix_f64()[3],
        [0.0, 0.0, 0.027, 1.0]
    );
    assert_eq!(
        scene.compute_world_transforms_f64()[id.index()][3],
        [0.0, 0.0, 0.027, 1.0]
    );
    scene.validate().unwrap();
}

#[cfg(feature = "urdf")]
#[test]
fn urdf_import_preserves_exact_joint_origin() {
    let bytes = br#"<robot name="slider_test">
<link name="base"/><link name="slider"/>
<joint name="travel" type="prismatic">
    <parent link="base"/><child link="slider"/><origin xyz="0 0 0.027"/>
    <axis xyz="0 0 1"/><limit lower="0" upper="0.01" effort="1" velocity="1"/>
</joint>
</robot>"#;
    let scene = Importer::default()
        .with_format(baozi_format_robotics::UrdfImporter)
        .read_bytes("slider.urdf", bytes)
        .unwrap()
        .scene;
    assert_slider_world(&scene);
}

#[cfg(feature = "mjcf")]
#[test]
fn mjcf_import_preserves_exact_body_origin() {
    let bytes = br#"<mujoco model="slider_test"><worldbody><body name="base">
<body name="slider" pos="0 0 0.027" quat="1 0 0 0">
    <joint name="travel" type="slide" axis="0 0 1" range="0 0.01"/>
</body>
</body></worldbody></mujoco>"#;
    let scene = Importer::default()
        .with_format(baozi_format_robotics::MjcfImporter)
        .read_bytes("slider.mjcf", bytes)
        .unwrap()
        .scene;
    assert_slider_world(&scene);
}
