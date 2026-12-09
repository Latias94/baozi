#![forbid(unsafe_code)]

use std::{fs, path::Path, process::Command};

use baozi::eval::{ContactAuditConfig, analyze_scene_contacts};
use baozi::formats::{
    mjcf::{MjcfGeometryMode, MjcfOptions},
    urdf::{UrdfGeometryMode, UrdfOptions},
};
use baozi::scene::GeometryRoleFilter;
use baozi::{Exporter, Importer};
use serde_json::Value;

const URDF: &str = r#"<robot name="intersection">
    <link name="base">
        <visual><origin xyz="-4 0 0"/><geometry><box size="1 1 1"/></geometry></visual>
        <collision><geometry><box size="1 1 1"/></geometry></collision>
    </link>
    <link name="slider">
        <visual><origin xyz="4 0 0"/><geometry><box size="1 1 1"/></geometry></visual>
        <collision><geometry><box size="1 1 1"/></geometry></collision>
    </link>
    <joint name="slide" type="prismatic">
        <parent link="base"/><child link="slider"/><origin xyz="0.5 0 0"/>
        <axis xyz="1 0 0"/><limit lower="0" upper="0.25" effort="100" velocity="10"/>
    </joint>
</robot>"#;

const MJCF: &str = r#"<mujoco model="intersection"><worldbody>
    <body name="base">
        <geom type="box" size="0.5 0.5 0.5" pos="-4 0 0" contype="0" conaffinity="0"/>
        <geom type="box" size="0.5 0.5 0.5" group="3"/>
    </body>
    <body name="slider" pos="0.5 0 0">
        <geom type="box" size="0.5 0.5 0.5" pos="4 0 0" contype="0" conaffinity="0"/>
        <geom type="box" size="0.5 0.5 0.5" group="3"/>
    </body>
</worldbody></mujoco>"#;

const ROVER: &str = r#"bzi 1
torso = box(1m, 1m, 1m)
sensor = box(0.2m, 0.2m, 0.2m)
param payload_height: length = 2m
node { name: rover_torso, source: torso, rigid_body: {kind: dynamic, mass: 1kg}, children: [
    node { name: sensor_lidar, source: sensor, translate: [0, 0, 0.45m] },
    node { name: sensor_imu, source: sensor, translate: [0.15m, 0, 0.45m] },
    node { name: payload, source: sensor, translate: [0, 0, payload_height],
        rigid_body: {kind: dynamic, mass: 1kg},
        joint: {name: payload_mount, kind: fixed} },
    node { name: slider, source: sensor, translate: [3m, 0, 0],
        rigid_body: {kind: dynamic, mass: 1kg},
        joint: {name: travel, kind: prismatic, axis: [1, 0, 0], limits: {lower: 0m, upper: 0.25m}} }
] }
"#;

#[track_caller]
fn run(dir: &Path, args: &[&str], status: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{args:?}:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn imported_robotics_colliders_are_audited_even_when_their_attachments_are_hidden() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut proxy = baozi::load_bytes(
        "proxy.urdf",
        br#"<robot name="proxy"><link name="mesh">
            <visual><geometry><box size="1 1 1"/></geometry></visual>
        </link></robot>"#,
    )
    .unwrap()
    .scene;
    let node = proxy.mesh_instances[0].node;
    proxy[node].visible = false;
    Exporter::default()
        .export_to_file(dir.join("proxy.glb"), &proxy)
        .unwrap();

    let importer = Importer::default()
        .with_option(
            UrdfOptions::default().with_geometry_mode(UrdfGeometryMode::VisualAndCollision),
        )
        .with_option(MjcfOptions::default().with_geometry_mode(MjcfGeometryMode::AllGeoms));
    let urdf = URDF.replacen(
        r#"<collision><geometry><box size="1 1 1"/></geometry></collision>"#,
        r#"<collision><geometry><mesh filename="proxy.glb"/></geometry></collision>"#,
        1,
    );
    let mjcf = MJCF
        .replace(
            "<worldbody>",
            r#"<asset><mesh name="proxy" file="proxy.glb"/></asset><worldbody>"#,
        )
        .replacen(
            r#"<geom type="box" size="0.5 0.5 0.5" group="3"/>"#,
            r#"<geom type="mesh" mesh="proxy" group="3"/>"#,
            1,
        );
    for (file, xml) in [("pair.urdf", urdf), ("pair.xml", mjcf)] {
        fs::write(dir.join(file), xml).unwrap();
        let mut scene = importer.read_file(dir.join(file)).unwrap().scene;
        assert_eq!(scene.mesh_instances.len(), 4);
        assert!(
            scene.mesh_instances.iter().any(|instance| {
                instance.collision_role.is_collision() && !scene[instance.node].visible
            }),
            "{file} should contain the imported hidden placement group"
        );
        for instance in &scene.mesh_instances {
            if instance.collision_role.is_collision() {
                assert!(!instance.collision_role.is_visual());
                scene.nodes[instance.node.index()].visible = false;
            }
        }
        for filter in [None, Some(GeometryRoleFilter::CollisionOnly)] {
            let report = analyze_scene_contacts(
                &scene,
                &ContactAuditConfig::default().with_role_filter(filter),
                None,
            )
            .unwrap()
            .report;
            assert!(!report.incomplete, "{file}: {report:?}");
            assert_eq!(report.body_count, 2, "{file}");
            assert_eq!(report.status_counts.intersecting, 1, "{file}");
        }
        for cli_args in [
            &[
                "lint",
                file,
                "--check-contacts",
                "--fail-on",
                "error",
                "--json",
            ][..],
            &[
                "lint",
                file,
                "--contact-roles",
                "collider",
                "--fail-on",
                "error",
                "--json",
            ][..],
        ] {
            let report = run(dir, cli_args, 1);
            assert_eq!(report["contacts"]["body_count"], 2, "{file}: {cli_args:?}");
            assert_eq!(
                report["contacts"]["status_counts"]["intersecting"], 1,
                "{file}: {cli_args:?}"
            );
        }
    }
}

#[test]
fn urdf_round_trip_keeps_massless_sensors_on_their_rigid_link() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("rover.bzi"), ROVER).unwrap();
    let original = run(
        dir,
        &[
            "lint",
            "rover.bzi",
            "--check-contacts",
            "--kinematic-sweep",
            "--json",
        ],
        0,
    );
    assert_eq!(original["contacts"]["status_counts"]["intersecting"], 0);
    assert_eq!(original["kinematic_sweep"]["passed"], true);

    for (name, height, status) in [("clear.urdf", "2m", 0), ("overlap.urdf", "0.45m", 1)] {
        run(
            dir,
            &[
                "build",
                "rover.bzi",
                "--out",
                name,
                "--param",
                &format!("payload_height={height}"),
                "--json",
            ],
            0,
        );
        let xml = fs::read_to_string(dir.join(name)).unwrap();
        assert!(xml.contains("<link name=\"sensor_lidar\">"));
        assert!(xml.contains("<link name=\"sensor_imu\">"));
        let lint = run(
            dir,
            &[
                "lint",
                name,
                "--check-contacts",
                "--contact-roles",
                "collider",
                "--fail-on",
                "error",
                "--json",
            ],
            status,
        );
        assert_eq!(lint["contacts"]["body_count"], 5);
        assert_eq!(lint["contacts"]["incomplete"], false);
        let intersections = lint["contacts"]["status_counts"]["intersecting"]
            .as_u64()
            .unwrap();
        assert_eq!(intersections == 0, status == 0, "{lint}");

        // The sweep imports both geometry roles and uses automatic collider selection.
        let sweep = run(
            dir,
            &[
                "lint",
                name,
                "--check-contacts",
                "--kinematic-sweep",
                "--fail-on",
                "error",
                "--json",
            ],
            status,
        );
        assert_eq!(sweep["contacts"]["body_count"], 5);
        assert_eq!(
            sweep["contacts"]["status_counts"]["intersecting"],
            intersections
        );
        assert_eq!(sweep["kinematic_sweep"]["passed"], status == 0);
        assert_eq!(sweep["kinematic_sweep"]["incomplete"], false);
    }
}
