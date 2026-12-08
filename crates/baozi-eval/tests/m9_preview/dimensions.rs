use baozi_core::{
    AuthoredTransform, Axis, LogicalMesh, Node, Primitive, Quat, Scene, TopologyKind, Vec3,
};
use baozi_eval::preview::{
    PreviewConfig, PreviewError, PreviewImage, PreviewMode, PreviewView, render_scene_preview,
};

use crate::{cuboid, image, pixel};

fn metric_scene(units: f64, extents: [f64; 3]) -> Scene {
    let mut scene = Scene::new();
    scene.space.unit_scale_to_meters = Some(units);
    scene.space.up_axis = Some(Axis::NegZ);
    scene.space.front_axis = Some(Axis::NegY);
    let min = [1e9, -2e9, 5e8];
    let max = std::array::from_fn(|axis| min[axis] + extents[axis]);
    scene.add_mesh(LogicalMesh::new(vec![cuboid(min, max)]));
    scene
}

fn assert_text(image: &PreviewImage, start_x: u32, top: u32, text: &str) {
    const INK: [u8; 4] = [231, 238, 248, 255];
    let mut actual = String::new();
    for index in 0..text.len() as u32 {
        let mut rows = [0; 7];
        for (y, bits) in rows.iter_mut().enumerate() {
            for x in 0..5 {
                *bits = (*bits << 1)
                    | u8::from(pixel(image, start_x + 6 * index + x, top + y as u32) == INK);
            }
        }
        actual.push(match rows {
            [14, 17, 19, 21, 25, 17, 14] => '0',
            [4, 12, 4, 4, 4, 4, 14] => '1',
            [14, 17, 1, 2, 4, 8, 31] => '2',
            [2, 6, 10, 18, 31, 2, 2] => '4',
            [31, 16, 16, 30, 1, 1, 30] => '5',
            [31, 1, 2, 4, 8, 8, 8] => '7',
            [14, 17, 17, 14, 17, 17, 14] => '8',
            [0, 0, 0, 0, 0, 0, 4] => '.',
            [0, 0, 0, 0, 0, 0, 0] => ' ',
            [17, 27, 21, 21, 17, 17, 17] => 'M',
            [17, 17, 10, 4, 10, 17, 17] => 'X',
            _ => '?',
        });
    }
    assert_eq!(actual, text);
}

#[test]
fn metric_hud_uses_wide_scene_axes_and_camera_calibrated_ticks() {
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(320)
        .with_height(196)
        .with_show_grid(false);
    // The readout uses scene XYZ even when the camera's vertical axis is Z.
    for (units, extents, readout, scale, expected_px) in [
        (
            0.001,
            [200.25, 80.0, 120.5],
            "200.25X80X120.5 MM",
            "50MM",
            70,
        ),
        (1.0, [4.0, 0.75, 1.25], "4X0.75X1.25 M", "1.0M", 70),
    ] {
        let scene = metric_scene(units, extents);
        let bare = image(&scene, config.with_show_overlay(false));
        let triad = image(&scene, config);
        let hud = image(
            &scene,
            config.with_show_dimensions(true).with_show_overlay(false),
        );
        let both = image(&scene, config.with_show_dimensions(true));
        assert_ne!(hud, bare);
        for y in 0..both.height {
            for x in 0..110 {
                assert_eq!(pixel(&both, x, y), pixel(&triad, x, y));
                assert_eq!(pixel(&hud, x, y), pixel(&bare, x, y));
            }
        }
        for y in 145..both.height {
            for x in 110..both.width {
                assert_eq!(pixel(&both, x, y), pixel(&hud, x, y));
            }
        }

        // HUD layout reserves four pixels of padding inside its six-pixel panel margin.
        let width = readout.len() as u32 * 6 - 1;
        let text_start = 310 - width;
        assert_text(&hud, text_start, 159, readout);
        let scale_width = scale.len() as u32 * 6 - 1;
        assert_text(&hud, text_start + (width - scale_width) / 2, 179, scale);
        let ticks: Vec<_> = (text_start..310)
            .filter(|&x| {
                let [r, g, b, _] = pixel(&hud, x, 170);
                r > 200 && g > 210 && b > 222
            })
            .collect();
        assert_eq!(ticks.len(), 2, "{ticks:?}");
        assert_eq!(ticks[1] - ticks[0], expected_px);
    }
}

#[test]
fn metric_hud_yields_to_the_triad_in_a_narrow_panel() {
    let scene = metric_scene(1.0, [4.0, 0.75, 1.25]);
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(111)
        .with_height(95)
        .with_show_grid(false);
    assert_eq!(
        image(&scene, config),
        image(&scene, config.with_show_dimensions(true))
    );
    let dimensions = config.with_show_overlay(false);
    assert_ne!(
        image(&scene, dimensions),
        image(&scene, dimensions.with_show_dimensions(true))
    );
}

#[test]
fn z_up_dimension_readouts_show_the_same_xyz_values() {
    let mut scene = metric_scene(0.001, [200.25, 80.0, 120.5]);
    scene.space.up_axis = Some(Axis::PosZ);
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(320)
        .with_height(240)
        .with_show_grid(false)
        .with_show_overlay(false);
    let ordinary = image(&scene, config.with_show_dimensions(true));
    let vlm = image(&scene, config.with_show_vlm_hud(true));
    let readout = "200.25X80X120.5 MM";
    assert_text(&ordinary, 203, 203, readout);
    assert_text(&vlm, 106, 8, readout);
}

#[test]
fn part_ids_and_dimensions_preserve_small_offsets_in_large_node_hierarchies() {
    let translate = |x| AuthoredTransform::Trs {
        translation: Vec3::new(x, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let mut scene = Scene::new();
    let root = scene.add_root_node(Node::new());
    let mesh = scene.add_mesh(LogicalMesh::new(vec![cuboid([-0.5; 3], [0.5; 3])]));
    for (x, name) in [(-2.0, "heel"), (2.0, "toe")] {
        let mut child = Node::new();
        child.name = Some(name.into());
        child.transform = translate(x);
        let node = scene.add_child_node(root, child).unwrap();
        scene.add_mesh_instance(node, mesh).unwrap();
    }
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(360)
        .with_height(196)
        .with_show_grid(false)
        .with_show_overlay(false);
    for (mode, dimensions) in [
        (PreviewMode::PartId, false),
        (PreviewMode::PartId, true),
        (PreviewMode::Clay, true),
    ] {
        let config = config.with_mode(mode).with_show_dimensions(dimensions);
        scene[root].transform = translate(0.0);
        let local = image(&scene, config);
        scene[root].transform = translate(1e9);
        let output = render_scene_preview(&scene, &config, None).unwrap();
        assert_eq!(
            output.report.coverage.bounds_min,
            Some([999_999_997.5, -0.5, -0.5]),
            "{mode:?} with dimensions={dimensions}"
        );
        assert_eq!(
            output.report.coverage.bounds_max,
            Some([1_000_000_002.5, 0.5, 0.5])
        );
        assert_eq!(output.image, local);
        if dimensions {
            assert_text(&output.image, 297, 159, "5X1X1 M");
        }
    }
}

#[test]
fn wide_preview_options_bill_pose_memory_at_the_legacy_clay_limit() {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Points,
        vec![[1.0_f32, 2.0, 3.0]; 64].into(),
    )]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    for _ in 0..64 {
        scene.add_root_node(Node::new());
    }
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(1)
        .with_height(1)
        .with_show_overlay(false);
    // The legacy budget is set by the narrow and wide position buffers, including growth.
    let legacy_bytes = 4_608;
    let at = |bytes| config.with_budget(config.budget.with_max_memory_bytes(bytes));
    assert_eq!(image(&scene, at(legacy_bytes)), image(&scene, config));
    assert!(matches!(
        render_scene_preview(&scene, &at(legacy_bytes - 1), None),
        Err(PreviewError::BudgetExceeded {
            resource: "memory_bytes",
            requested: 4_608,
            ..
        })
    ));
    let tight = at(legacy_bytes);
    for config in [
        tight.with_show_dimensions(true),
        tight.with_mode(PreviewMode::PartId),
    ] {
        assert!(
            matches!(
                render_scene_preview(&scene, &config, None),
                Err(PreviewError::BudgetExceeded { resource: "memory_bytes", requested, .. }) if requested > legacy_bytes
            ),
            "{config:?}"
        );
    }
}
