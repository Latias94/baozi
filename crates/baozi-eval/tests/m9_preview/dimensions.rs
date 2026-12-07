use baozi_core::{Axis, LogicalMesh, Scene};
use baozi_eval::preview::{PreviewConfig, PreviewImage, PreviewView};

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
    for (units, extents, readout, scale, expected_px) in [
        (
            0.001,
            [200.25, 80.0, 120.5],
            "200.25X120.5X80 MM",
            "50MM",
            70,
        ),
        (1.0, [4.0, 0.75, 1.25], "4X1.25X0.75 M", "1.0M", 70),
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
