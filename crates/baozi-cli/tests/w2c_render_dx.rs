#![forbid(unsafe_code)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use baozi::Scene;
use baozi::eval::preview::{
    PreviewConfig, PreviewInspection, PreviewMode, PreviewView, render_scene_preview,
    render_scene_preview_with_inspection,
};
use baozi::scene::{
    AuthoredTransform, KinematicJoint, KinematicJointKind, LogicalMesh, Node, NodeId, Primitive,
    Quat, SceneSpace, TopologyKind, Vec3,
};
use serde_json::Value;

const BOX: &str = "bzi 1\nbody = box(80mm, 40mm, 30mm)\nroot {source: body, name: housing}\n";

#[track_caller]
fn cli(dir: &Path, args: &[&str], status: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_baozi"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[track_caller]
fn report(dir: &Path, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    serde_json::from_slice(&cli(dir, &args, 0).stdout).unwrap()
}

#[test]
fn build_dry_run_renders_inspected_previews_and_deduplicates_mode_aliases() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("box.bzi"), BOX).unwrap();
    let report = report(
        dir,
        &[
            "build",
            "box.bzi",
            "--dry-run",
            "--render",
            "preview.png",
            "--size",
            "96",
            "--mode",
            "part_id,edge_highlight,part-id,edge-highlight,shaded",
            "--view",
            "iso-back",
            "--studio-ibl",
            "--orbit",
            "30,20",
            "--focus-part",
            "housing",
            "--ghost-alpha",
            "0.25",
            "--clip-plane",
            "x=0",
        ],
    );
    let renders = report["renders"].as_array().unwrap();
    assert_eq!(renders.len(), 3);
    for (render, mode) in renders.iter().zip(["part-id", "edge-highlight", "shaded"]) {
        assert_eq!(render["mode"], mode);
        assert_eq!(render["panels"][0]["label"], "ORBIT(30,20)");
        assert!(render["coverage"]["covered_pixel_count"].as_u64().unwrap() > 0);
        assert_eq!(render["path"], format!("preview-{mode}.png"));
    }
    assert!(report["written_files"].as_array().unwrap().is_empty());
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[test]
fn render_and_build_share_named_views_and_mode_aliases() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("box.bzi"), BOX).unwrap();
    report(dir, &["build", "box.bzi", "--out", "box.glb"]);
    for (view, canonical) in [
        ("iso", "iso"),
        ("iso-back", "iso-back"),
        ("iso_back", "iso-back"),
        ("front", "front"),
        ("back", "back"),
        ("left", "left"),
        ("right", "right"),
        ("side", "right"),
        ("top", "top"),
        ("bottom", "bottom"),
    ] {
        let options = [
            "--view",
            view,
            "--size",
            "48",
            "--mode",
            "normal_map,normal-map",
        ];
        let mut build = vec!["build", "box.bzi", "--dry-run", "--render", "build.png"];
        build.extend(options);
        let mut render = vec!["render", "box.glb", "render.png"];
        render.extend(options);
        for outputs in [
            &report(dir, &build)["renders"],
            &report(dir, &render)["outputs"],
        ] {
            let outputs = outputs.as_array().unwrap();
            assert_eq!(outputs.len(), 1);
            assert_eq!(outputs[0]["mode"], "normals");
            assert_eq!(outputs[0]["panels"][0]["view"], canonical);
        }
    }
}

#[test]
fn build_inspection_flags_require_render_and_are_unavailable_for_checkout() {
    let temp = tempfile::tempdir().unwrap();
    for option in [
        &["--studio-ibl"][..],
        &["--orbit", "30,20"],
        &["--focus-part", "housing"],
        &["--ghost-alpha", "0.25"],
        &["--clip-plane", "x=0"],
    ] {
        let mut build = vec!["build", "box.bzi", "--out", "output.glb"];
        build.extend(option);
        let error = cli(temp.path(), &build, 2);
        assert!(String::from_utf8_lossy(&error.stderr).contains("--render"));

        let mut checkout = vec![
            "session",
            "checkout",
            "--session",
            "work",
            "--out",
            "output.bzi",
        ];
        checkout.extend(option);
        let error = cli(temp.path(), &checkout, 2);
        assert!(String::from_utf8_lossy(&error.stderr).contains("unexpected argument"));
    }
}

#[test]
fn describe_recognizes_bzi_geometry_shorthands() {
    let temp = tempfile::tempdir().unwrap();
    for (alias, name) in [
        ("paint", "paint_material"),
        ("translate", "transform"),
        ("rotate", "transform"),
        ("rotate_z", "transform"),
        ("scale", "transform"),
        ("intersect", "boolean"),
        ("box", "box"),
        ("cylinder", "cylinder"),
    ] {
        let description = report(temp.path(), &["describe", alias, "--category", "node_ops"]);
        assert_eq!(description["node_ops"][0]["name"], name);
    }
}

#[test]
fn same_stem_robotics_exports_round_trip_with_their_own_meshes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("urdf.bzi"), BOX).unwrap();
    fs::write(dir.join("mjcf.bzi"), BOX.replace("80mm", "160mm")).unwrap();
    let urdf = report(dir, &["build", "urdf.bzi", "--out", "model.urdf"]);
    let mjcf = report(dir, &["build", "mjcf.bzi", "--out", "model.mjcf"]);
    let mesh_paths = |report: &Value| {
        report["written_files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|path| path.as_str().unwrap())
            .filter(|path| path.ends_with(".stl"))
            .map(str::to_ascii_lowercase)
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(mesh_paths(&urdf).len(), 2);
    assert_eq!(mesh_paths(&mjcf).len(), 2);
    assert!(mesh_paths(&urdf).is_disjoint(&mesh_paths(&mjcf)));
    for (file, width) in [("model.urdf", 0.08), ("model.mjcf", 0.16)] {
        let imported = baozi::load_file(dir.join(file)).unwrap();
        imported.scene.validate().unwrap();
        let (min, max) = imported.scene.compute_bounds_f64().unwrap();
        assert!(
            (max[0] - min[0] - width).abs() < 1e-6,
            "{file}: {min:?} to {max:?}"
        );
    }
}

#[test]
fn part_legend_shows_the_jointed_latch_and_housing_before_numbered_bolts() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let housing = part(&mut scene, "housing", 0.0, 1.5, None);
    part(&mut scene, "latch", 2.25, 0.18, Some(housing));
    for i in 0..24 {
        part(
            &mut scene,
            &format!("bolt_{i:02}"),
            -2.5 - 0.2 * i as f32,
            0.12,
            None,
        );
    }

    let config = PreviewConfig::single(PreviewView::Front)
        .with_mode(PreviewMode::PartId)
        .with_show_grid(false)
        .with_width(400)
        .with_height(220);
    let annotated = render_scene_preview(&scene, &config, None).unwrap().image;
    let bare = config.with_show_overlay(false);
    let plain = render_scene_preview(&scene, &bare, None).unwrap().image;
    let pixels = annotated.rgba.as_chunks::<4>().0;
    for (row, label) in ["housing/latch", "housing"].into_iter().enumerate() {
        let focused = render_scene_preview_with_inspection(
            &scene,
            &bare,
            &Default::default(),
            &PreviewInspection::default().with_focus_part(label),
            None,
        )
        .unwrap()
        .image;
        let color = focused.rgba.as_chunks::<4>().0[110 * 400 + 200];
        let y = 11 + row * 10;
        assert!(
            (230..394).any(|x| {
                let index = y * 400 + x;
                pixels[index] == color && plain.rgba.as_chunks::<4>().0[index] != color
            }),
            "missing legend swatch for {label} on row {row}"
        );
    }
    assert_eq!(
        annotated,
        render_scene_preview(&scene, &config, None).unwrap().image
    );
}

fn part(scene: &mut Scene, name: &str, x: f32, radius: f32, parent: Option<NodeId>) -> NodeId {
    let mut node = Node::new();
    node.name = Some(name.into());
    node.transform = AuthoredTransform::Trs {
        translation: Vec3::new(x, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let id = if let Some(parent) = parent {
        node.joint = Some(KinematicJoint::new(
            "hinge",
            KinematicJointKind::Continuous,
            [0.0, 1.0, 0.0],
        ));
        scene.add_child_node(parent, node).unwrap()
    } else {
        scene.add_root_node(node)
    };
    let positions = vec![
        [-radius, -radius, 0.0],
        [radius, -radius, 0.0],
        [0.0, radius, 0.0],
    ];
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Triangles,
        positions.into(),
    )]));
    scene.add_mesh_instance(id, mesh).unwrap();
    id
}
