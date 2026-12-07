use std::collections::BTreeSet;

use baozi_core::{AuthoredTransform, LogicalMesh, Node, Quat, Scene, Vec3};
use baozi_eval::preview::{
    PreviewConfig, PreviewError, PreviewMode, PreviewView, render_scene_preview,
};
use baozi_eval::{ContactAuditConfig, ScenePose, analyze_pose_contacts};

use crate::{cuboid, image, pixel};

fn named(name: &str) -> Node {
    let mut node = Node::new();
    node.name = Some(name.to_owned());
    node
}

fn translation(x: f32) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: [x, 0.0, 0.0].into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn bare() -> PreviewConfig {
    PreviewConfig::single(PreviewView::Front)
        .with_width(360)
        .with_height(210)
        .with_mode(PreviewMode::PartId)
        .with_show_grid(false)
        .with_show_overlay(false)
}

fn named_assembly() -> Scene {
    let mut scene = Scene::new();
    let housing = scene.add_root_node(named("housing"));
    let lid = scene.add_child_node(housing, named("lid")).unwrap();
    let leaf = scene.add_child_node(lid, Node::new()).unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![cuboid([-0.3; 3], [0.3; 3])]));
    let batch = scene.add_mesh_instance(leaf, mesh).unwrap();
    scene[batch].instance_transforms = Some(vec![translation(-1.5), translation(-0.5)]);
    for (name, x) in [("base", 0.5), ("lid#1", 1.5)] {
        let mut node = named(name);
        node.transform = translation(x);
        let owner = scene.add_child_node(housing, node).unwrap();
        scene.add_mesh_instance(owner, mesh).unwrap();
    }
    let mut hidden = named("lid");
    hidden.visible = false;
    let parent = scene.add_child_node(housing, hidden).unwrap();
    let leaf = scene.add_child_node(parent, Node::new()).unwrap();
    scene.add_mesh_instance(leaf, mesh).unwrap();
    let empty_batch = scene.add_mesh_instance(lid, mesh).unwrap();
    scene[empty_batch].instance_transforms = Some(Vec::new());
    scene
}

#[test]
fn part_colors_and_legend_follow_contact_occurrence_labels() {
    let scene = named_assembly();
    let pose = ScenePose::from_rest(&scene).unwrap();
    let mut options = ContactAuditConfig::default();
    options.max_reported_pairs = 0;
    let report = analyze_pose_contacts(&scene, &pose, &options, None)
        .unwrap()
        .report;
    assert_eq!(report.body_count, 4);
    assert_eq!(report.floating_body_indices, [0, 1, 2, 3]);
    assert_eq!(report.bodies[0].instance, report.bodies[1].instance);
    assert_eq!(report.bodies[1].placement_index, 1);
    let labels: Vec<_> = (0..report.body_count)
        .map(|index| report.body_label(index).unwrap())
        .collect();
    assert_eq!(
        labels,
        [
            "housing/lid#2",
            "housing/lid#3",
            "housing/base",
            "housing/lid#1"
        ]
    );
    options.max_bodies = 1;
    let capped = analyze_pose_contacts(&scene, &pose, &options, None)
        .unwrap()
        .report;
    assert_eq!(capped.bodies.len(), 1);
    assert_eq!(capped.body_label(0), Some(labels[0]));
    assert!(capped.floating_incomplete);

    let config = bare();
    let flat = image(&scene, config);
    assert_eq!(flat, image(&scene, config));
    let mut explicit = Scene::new();
    let housing = explicit.add_root_node(named("housing"));
    let mesh = explicit.add_mesh(scene.meshes[0].clone());
    for (name, x) in [
        ("lid#1", 1.5),
        ("lid#3", -0.5),
        ("lid#2", -1.5),
        ("base", 0.5),
    ] {
        let mut node = named(name);
        node.transform = translation(x);
        let owner = explicit.add_child_node(housing, node).unwrap();
        explicit.add_mesh_instance(owner, mesh).unwrap();
    }
    assert_eq!(flat, image(&explicit, config));
    let colors = [48, 136, 224, 312].map(|x| {
        let color = pixel(&flat, x, 105);
        for [dx, dy] in [[0, 7], [11, 11], [17, 13]] {
            assert_eq!(pixel(&flat, x + dx, 105 + dy), color);
        }
        color
    });
    assert_eq!(BTreeSet::from(colors).len(), 4);
    for [a, b] in [[2, 3], [3, 0], [0, 1]] {
        let distance: u32 = colors[a]
            .into_iter()
            .zip(colors[b])
            .map(|(a, b)| u32::from(a.abs_diff(b)))
            .sum();
        assert!(distance > 85, "colors {:?} and {:?}", colors[a], colors[b]);
    }

    let overlay = config.with_show_overlay(true);
    let annotated = image(&scene, overlay);
    let both = image(&scene, overlay.with_show_dimensions(true));
    for (row, body) in [2, 3, 0, 1].into_iter().enumerate() {
        assert!((205..354).any(|x| pixel(&annotated, x, 11 + row as u32 * 10) == colors[body]));
    }
    for y in 0..135 {
        for x in 0..flat.width {
            assert_eq!(pixel(&both, x, y), pixel(&annotated, x, y));
        }
    }
    assert_ne!(both, annotated);
    assert_ne!(pixel(&both, 33, 177), pixel(&flat, 33, 177));
}

#[test]
fn part_colors_distinguish_high_label_ranks() {
    let mut scene = Scene::new();
    let empty = scene.add_mesh(LogicalMesh::new(Vec::new()));
    let block = scene.add_mesh(LogicalMesh::new(vec![cuboid([-0.5; 3], [0.5; 3])]));
    for rank in 0..=3_953 {
        let mut node = named(&format!("part_{rank:04}"));
        let mesh = match rank {
            1_280 => {
                node.transform = translation(-1.0);
                block
            }
            3_953 => {
                node.transform = translation(1.0);
                block
            }
            _ => empty,
        };
        let owner = scene.add_root_node(node);
        scene.add_mesh_instance(owner, mesh).unwrap();
    }
    let output = render_scene_preview(&scene, &bare(), None).unwrap();
    assert_eq!(output.report.coverage.rendered_instances, 2);
    let left = pixel(&output.image, 74, 105);
    let right = pixel(&output.image, 286, 105);
    let background = pixel(&output.image, 180, 105);
    assert_eq!(BTreeSet::from([left, right, background]).len(), 3);
}

#[test]
fn part_legend_fits_beside_the_title_and_triad_in_a_wide_short_panel() {
    let scene = named_assembly();
    let config = bare().with_height(96);
    let flat = image(&scene, config);
    let annotated = image(&scene, config.with_show_overlay(true));
    let colors = [224, 312, 48, 136].map(|x| pixel(&flat, x, 48));
    for (row, color) in colors.into_iter().enumerate() {
        let y = 11 + row as u32 * 10;
        assert!(
            (250..350).any(|x| pixel(&annotated, x, y) == color && pixel(&flat, x, y) != color)
        );
    }
    assert_eq!(pixel(&annotated, 11, 10), [231, 238, 248, 255]);
    assert!((34..90).any(|y| (6..62).any(|x| pixel(&annotated, x, y) == [241, 104, 111, 255])));
}

#[test]
fn primitives_in_one_occurrence_share_their_part_color() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(named("bracket"));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![
        cuboid([-1.2, -0.3, -0.3], [-0.6, 0.3, 0.3]),
        cuboid([0.6, -0.3, -0.3], [1.2, 0.3, 0.3]),
    ]));
    scene.add_mesh_instance(node, mesh).unwrap();
    let output = render_scene_preview(&scene, &bare(), None).unwrap();
    assert_eq!(output.report.coverage.rendered_instances, 1);
    assert_eq!(output.report.coverage.rendered_triangles, 24);
    let color = pixel(&output.image, 60, 105);
    assert_eq!(color, pixel(&output.image, 300, 105));
    assert_ne!(color, pixel(&output.image, 180, 105));
}

#[test]
fn unplaced_labels_and_backface_tint_keep_distinct_flat_part_colors() {
    let mut scene = Scene::new();
    let mut back = cuboid([-1.2, -0.3, -0.3], [-0.6, 0.3, 0.3]);
    let front = cuboid([0.6, -0.3, -0.3], [1.2, 0.3, 0.3]);
    for corners in back.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
        corners.swap(1, 2);
    }
    // Even explicitly named unplaced meshes use the mesh-ID fallback.
    let mut mesh = LogicalMesh::new(vec![back]);
    mesh.name = Some("unused_mesh_name".into());
    scene.add_mesh(mesh);
    scene.add_mesh(LogicalMesh::new(vec![front]));
    let pose = ScenePose::from_rest(&scene).unwrap();
    let report = analyze_pose_contacts(&scene, &pose, &ContactAuditConfig::default(), None)
        .unwrap()
        .report;
    assert_eq!(report.body_label(0), Some("mesh_0"));
    assert_eq!(report.body_label(1), Some("mesh_1"));
    let colors = image(&scene, bare().with_highlight_backfaces(false));
    let tinted = image(&scene, bare());
    assert_ne!(pixel(&colors, 60, 105), pixel(&tinted, 60, 105));
    assert_eq!(pixel(&tinted, 60, 105), pixel(&tinted, 62, 108));
    assert_eq!(pixel(&colors, 300, 105), pixel(&tinted, 300, 105));
    assert_ne!(pixel(&tinted, 60, 105), pixel(&tinted, 300, 105));
}

#[test]
fn part_budget_charges_owned_paths_and_borrows_single_names() {
    let mut scene = Scene::new();
    let parent = scene.add_root_node(Node::new());
    let child = scene
        .add_child_node(parent, named(&"a".repeat(48 * 1024)))
        .unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![cuboid([-0.3; 3], [0.3; 3])]));
    scene.add_mesh_instance(child, mesh).unwrap();
    let config = bare().with_width(48).with_height(48);
    let config = config.with_budget(config.budget.with_max_memory_bytes(32_768));
    image(&scene, config);
    scene[parent].name = Some("frame".into());
    let error = render_scene_preview(&scene, &config, None).unwrap_err();
    assert!(
        matches!(error, PreviewError::BudgetExceeded { resource: "memory_bytes", requested, limit: 32_768 } if requested > 48 * 1024)
    );
    image(&scene, config.with_mode(PreviewMode::Clay));
}
