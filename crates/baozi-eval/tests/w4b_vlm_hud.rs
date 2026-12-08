#![forbid(unsafe_code)]

use baozi_core::{LogicalMesh, Node, Primitive, Scene, SceneSpace, TopologyKind};
use baozi_eval::audit::{ContactAuditConfig, ContactClassification, analyze_scene_contacts};
use baozi_eval::preview::{
    PanelReport, PreviewConfig, PreviewImage, PreviewInspection, PreviewLayout, PreviewMode,
    PreviewTextures, PreviewView, render_preview_with_analysis_and_inspection,
    render_scene_preview,
};

const INK: [u8; 4] = [231, 238, 248, 255];
const RED: [u8; 4] = [255, 32, 32, 255];
const GREEN: [u8; 4] = [64, 225, 128, 255];

fn add_box(scene: &mut Scene, [x, y, z]: [f64; 3], [w, h, d]: [f64; 3]) {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [x, y, z],
            [x + w, y, z],
            [x + w, y + h, z],
            [x, y + h, z],
            [x, y, z + d],
            [x + w, y, z + d],
            [x + w, y + h, z + d],
            [x, y + h, z + d],
        ]
        .into(),
    );
    primitive.indices = Some(vec![
        0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ]);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
}

fn metric_scene() -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.space.unit_scale_to_meters = Some(0.001);
    scene
}

fn ortho_quad(size: u32) -> PreviewConfig {
    PreviewConfig::default()
        .with_layout(PreviewLayout::OrthoQuad)
        .with_width(size)
        .with_height(size)
        .with_show_grid(false)
}

fn pixel(image: &PreviewImage, x: u32, y: u32) -> [u8; 4] {
    image.rgba.as_chunks::<4>().0[(y * image.width + x) as usize]
}

#[test]
fn ortho_quad_renders_four_labeled_panels_in_engineering_order() {
    let mut scene = metric_scene();
    add_box(&mut scene, [0.0; 3], [100.0, 40.0, 20.0]);
    let config = ortho_quad(193);
    let output = render_scene_preview(&scene, &config, None).unwrap();
    assert_eq!(output.report.layout, PreviewLayout::OrthoQuad);
    assert_eq!(output.report.panels.len(), 4);
    for (panel, (view, label, x, y)) in output.report.panels.iter().zip([
        (PreviewView::Front, "FRONT", 0, 0),
        (PreviewView::Right, "RIGHT", 97, 0),
        (PreviewView::Top, "TOP", 0, 97),
        (PreviewView::Iso, "ISO", 97, 97),
    ]) {
        assert_eq!(
            (panel.view, panel.label.as_ref(), panel.x, panel.y),
            (view, label, x, y)
        );
        assert_eq!((panel.width, panel.height), (96, 96));
        assert!(panel.covered_pixels > 0);
        assert_eq!(pixel(&output.image, x + 12, y + 10), INK);
    }
    assert_eq!(pixel(&output.image, 96, 96), [0x36, 0x41, 0x54, 255]);
    assert!(render_scene_preview(&scene, &config.with_width(1), None).is_err());
}

#[test]
fn vlm_hud_rulers_match_the_metric_projection_and_include_dimensions() {
    let mut scene = metric_scene();
    add_box(&mut scene, [1200.0, -400.0, 600.0], [100.0, 40.0, 20.0]);
    for view in [PreviewView::Front, PreviewView::Back] {
        let config = PreviewConfig::single(view)
            .with_width(320)
            .with_height(196)
            .with_show_grid(false)
            .with_show_overlay(false);
        let bare = render_scene_preview(&scene, &config, None).unwrap();
        let hud = render_scene_preview(&scene, &config.with_show_vlm_hud(true), None).unwrap();
        assert_eq!(hud.report, bare.report);
        let horizontal: Vec<_> = (0..hud.image.width)
            .filter(|&x| pixel(&hud.image, x, 182) == INK)
            .collect();
        let vertical: Vec<_> = (0..180)
            .filter(|&y| pixel(&hud.image, 6, y) == INK)
            .collect();
        // The model starts at x = 19.2 and y = 154.32, with one 20 mm tick per 56.32 px.
        assert_eq!(horizontal, [19, 76, 132, 188, 244, 301]);
        assert_eq!(vertical, [42, 98, 154]);
        assert_ne!(pixel(&hud.image, 76, 182), pixel(&bare.image, 76, 182));
        for (x, y) in [(319, 158), (160, 98)] {
            assert_eq!(pixel(&hud.image, x, y), pixel(&bare.image, x, y));
        }
        // The model leaves room for a header, while the footer would touch its silhouette.
        let readout_pixels = (60..260)
            .flat_map(|x| (8..15).map(move |y| (x, y)))
            .filter(|&(x, y)| pixel(&hud.image, x, y) == INK)
            .count();
        assert!(readout_pixels > 100);
    }
}

#[test]
fn wide_grounded_model_sets_front_and_right_ruler_origins() {
    let mut scene = metric_scene();
    let extents = [306.0, 189.5, 196.0];
    add_box(&mut scene, [0.0; 3], extents);
    let config = ortho_quad(929).with_show_overlay(false);
    let bare = render_scene_preview(&scene, &config, None).unwrap();
    let hud = render_scene_preview(&scene, &config.with_show_vlm_hud(true), None).unwrap();
    for (panel, width_mm, step_mm) in [
        (&hud.report.panels[0], extents[0], 50.0),
        (&hud.report.panels[1], extents[2], 20.0),
    ] {
        let scale =
            0.88 * (f64::from(panel.width) / width_mm).min(f64::from(panel.height) / extents[1]);
        let left = f64::from(panel.x) + (f64::from(panel.width) - width_mm * scale) / 2.0;
        let base = f64::from(panel.y) + (f64::from(panel.height) + extents[1] * scale) / 2.0;
        let bottom_tick_row = panel.y + panel.height - 21;
        for i in 0..=(width_mm / step_mm) as u32 {
            let x = (left + f64::from(i) * step_mm * scale).round() as u32;
            assert_eq!(
                pixel(&hud.image, x, bottom_tick_row),
                INK,
                "{:?} x {i}",
                panel.view
            );
        }
        for i in 0..=(extents[1] / step_mm) as u32 {
            let y = (base - f64::from(i) * step_mm * scale).round() as u32;
            assert_eq!(
                pixel(&hud.image, panel.x + 6, y),
                INK,
                "{:?} y {i}",
                panel.view
            );
        }
    }

    let right = &hud.report.panels[1];
    let center = right.x + right.width / 2;
    let geometry_y = (right.y..right.y + right.height)
        .find(|&y| pixel(&bare.image, center, y) != pixel(&bare.image, center, right.y))
        .unwrap();
    let badge_y = (right.y..geometry_y)
        .rfind(|&y| {
            (center - 20..center + 20).any(|x| pixel(&hud.image, x, y) != pixel(&bare.image, x, y))
        })
        .expect("the right panel has a dimension header");
    assert!(
        geometry_y - badge_y > 4,
        "badge row {badge_y}, geometry row {geometry_y}"
    );
}

fn project_witness(panel: &PanelReport, world_m: [f64; 3]) -> [u32; 2] {
    let (sin_az, cos_az) = 35.0_f64.to_radians().sin_cos();
    let (sin_el, cos_el) = 25.0_f64.to_radians().sin_cos();
    let (right, up) = match panel.view {
        PreviewView::Front => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        PreviewView::Right => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        PreviewView::Top => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        PreviewView::Iso => (
            [cos_az, 0.0, -sin_az],
            [-sin_az * sin_el, cos_el, -cos_az * sin_el],
        ),
        _ => panic!("unexpected panel {:?}", panel.view),
    };
    let span = |axis: [f64; 3]| 0.1 * axis.into_iter().map(f64::abs).sum::<f64>();
    let scale =
        0.88 * (f64::from(panel.width) / span(right)).min(f64::from(panel.height) / span(up));
    let delta = std::array::from_fn::<_, 3, _>(|i| world_m[i] - [1.25, -0.35, 0.65][i]);
    let dot = |axis: [f64; 3]| axis.into_iter().zip(delta).map(|(a, b)| a * b).sum::<f64>();
    [
        (f64::from(panel.x) + f64::from(panel.width) / 2.0 + scale * dot(right)).round() as u32,
        (f64::from(panel.y) + f64::from(panel.height) / 2.0 - scale * dot(up)).round() as u32,
    ]
}

#[test]
fn vlm_hud_marks_both_world_meter_witnesses_without_recoloring_the_mesh() {
    let mut scene = metric_scene();
    add_box(&mut scene, [1200.0, -400.0, 600.0], [100.0; 3]);
    add_box(&mut scene, [1225.0, -367.0, 639.0], [10.0; 3]);
    let analysis = analyze_scene_contacts(&scene, &ContactAuditConfig::default(), None).unwrap();
    assert_eq!(analysis.report.status_counts.intersecting, 1);
    let pair = &analysis.report.pairs[0];
    assert_eq!(pair.classification, ContactClassification::Intersecting);
    let witnesses = [pair.witness_a.unwrap(), pair.witness_b.unwrap()];
    assert_ne!(witnesses[0], witnesses[1]);

    let config = ortho_quad(385);
    let bare = render_scene_preview(&scene, &config, None).unwrap();
    let hud = render_preview_with_analysis_and_inspection(
        &scene,
        None,
        &config.with_show_vlm_hud(true),
        &PreviewTextures::default(),
        &analysis,
        &PreviewInspection::default(),
        None,
    )
    .unwrap();
    assert_eq!(hud.report.mode, PreviewMode::Clay);
    assert_eq!(hud.report.coverage, bare.report.coverage);
    assert_eq!(hud.report.contacts.as_ref(), Some(&analysis.report));
    for panel in &hud.report.panels {
        for witness in witnesses {
            let [x, y] = project_witness(panel, witness);
            assert_eq!(pixel(&hud.image, x, y), RED, "{:?} at {x},{y}", panel.view);
            assert_ne!(pixel(&bare.image, x, y), RED);
        }
    }
}

#[test]
fn vlm_hud_handles_empty_and_extreme_models_in_64_pixel_panels() {
    let config = ortho_quad(129)
        .with_mode(PreviewMode::Contact)
        .with_show_vlm_hud(true);
    for size_mm in [0.0, 1.0, 100_000.0] {
        let mut scene = metric_scene();
        if size_mm > 0.0 {
            add_box(&mut scene, [0.0; 3], [size_mm; 3]);
        }
        let output = render_scene_preview(&scene, &config, None).unwrap();
        assert_eq!(output.report.coverage.is_empty_scene, size_mm == 0.0);
        assert_eq!(
            output
                .report
                .contacts
                .as_ref()
                .unwrap()
                .status_counts
                .intersecting,
            0
        );
        for panel in &output.report.panels {
            assert_eq!((panel.width, panel.height), (64, 64));
            assert!(
                (panel.x..panel.x + panel.width).any(|x| {
                    (panel.y..panel.y + 40).any(|y| pixel(&output.image, x, y) == GREEN)
                })
            );
        }
        assert!(!output.image.rgba.as_chunks::<4>().0.contains(&RED));
    }
}
