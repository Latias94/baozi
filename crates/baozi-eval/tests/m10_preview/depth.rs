use baozi_core::ortho_camera::{OrthoBasis, OrthoCamera, OrthoRecenter, OrthoView, OrthoViewport};
use baozi_core::{Axis, Scene, SceneSpace};
use baozi_eval::preview::{
    PreviewClipPlane, PreviewConfig, PreviewInspection, PreviewMode, PreviewView, SectionPlane,
    render_scene_preview,
};

use crate::{bare, cuboid, inspect, named, part, pixel, quad};

const BLACK: [u8; 4] = [0, 0, 0, 255];

fn gray(value: u8) -> [u8; 4] {
    [value, value, value, 255]
}

fn overlapping_planes() -> Scene {
    let mut scene = Scene::new();
    for (name, min, max, depth) in [
        ("far", [-1.0, -1.0], [1.0, 1.0], -0.5),
        ("middle", [0.0, -1.0], [1.0, 1.0], 0.0),
        ("near", [-0.35, -0.75], [0.35, 0.75], 0.5),
    ] {
        part(&mut scene, named(name), None, quad(min, max, depth));
    }
    scene
}

#[test]
fn encodes_the_nearest_visible_depth_in_linear_grayscale() {
    let scene = overlapping_planes();
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Depth);
    let out = render_scene_preview(&scene, &config, None).unwrap();
    assert_eq!(out.report.mode, PreviewMode::Depth);
    for (x, value) in [(5, 0), (35, 40), (80, 255), (120, 148)] {
        assert_eq!(pixel(&out.image, x, 64), gray(value));
    }

    // Winding changes the facing bit of the very same depth samples.
    let mut reversed = scene;
    for mesh in &mut reversed.meshes {
        for triangle in mesh.primitives[0]
            .indices
            .as_mut()
            .unwrap()
            .as_chunks_mut::<3>()
            .0
        {
            triangle.swap(1, 2);
        }
    }
    let back = render_scene_preview(&reversed, &config, None).unwrap();
    assert_eq!(back.image, out.image);
    assert_eq!(out.report.coverage.backfacing_pixel_count, 0);
    assert_eq!(
        back.report.coverage.backfacing_pixel_count,
        out.report.coverage.covered_pixel_count
    );
}

#[test]
fn front_facing_flat_plane_is_white_and_overlay_flags_leave_depth_unchanged() {
    let mut scene = Scene::new();
    part(
        &mut scene,
        named("plane"),
        None,
        quad([-0.5; 2], [0.5; 2], 4.0),
    );
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Depth);
    let plain = render_scene_preview(&scene, &config, None).unwrap();
    let decorated = config
        .with_show_grid(true)
        .with_show_overlay(true)
        .with_show_dimensions(true)
        .with_show_vlm_hud(true)
        .with_ssao(true)
        .with_highlight_backfaces(true);
    assert_eq!(
        render_scene_preview(&scene, &decorated, None).unwrap(),
        plain
    );
    assert_eq!(pixel(&plain.image, 5, 5), BLACK);
    assert_eq!(pixel(&plain.image, 64, 48), gray(255));
    let white = plain
        .image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| **p == gray(255))
        .count();
    assert_eq!(plain.report.coverage.covered_pixel_count, white);
    assert!(
        plain
            .image
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == BLACK || *p == gray(255))
    );
}

#[test]
fn quad_panels_match_single_view_depth_and_keep_the_gutters_black() {
    let scene = overlapping_planes();
    let cfg = PreviewConfig::default()
        .with_mode(PreviewMode::Depth)
        .with_width(163)
        .with_height(129);
    let quad = render_scene_preview(&scene, &cfg, None).unwrap();
    for panel in &quad.report.panels {
        let single = render_scene_preview(
            &scene,
            &bare(panel.view)
                .with_width(panel.width)
                .with_height(panel.height)
                .with_mode(PreviewMode::Depth),
            None,
        )
        .unwrap();
        for y in 0..panel.height {
            for x in 0..panel.width {
                assert_eq!(
                    pixel(&quad.image, panel.x + x, panel.y + y),
                    pixel(&single.image, x, y)
                );
            }
        }
    }
    for y in 0..cfg.height {
        assert_eq!(pixel(&quad.image, 81, y), BLACK);
    }
    for x in 0..cfg.width {
        assert_eq!(pixel(&quad.image, x, 64), BLACK);
    }
}

#[test]
fn focus_frames_its_own_bounds_and_depth_uses_visible_context_samples() {
    let mut scene = Scene::new();
    part(
        &mut scene,
        named("target"),
        None,
        cuboid([-1.0; 3], [1.0; 3]),
    );
    let ghost = part(
        &mut scene,
        named("ghost"),
        None,
        quad([-1.5, -0.5], [0.0, 0.5], 2.0),
    );
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Depth);
    let focus = PreviewInspection::default().with_focus_part("target");
    let context = inspect(&scene, config, &focus);
    let solid_context = inspect(&scene, config, &focus.clone().with_ghost_alpha(1.0));
    let hidden_context = inspect(&scene, config, &focus.clone().with_ghost_alpha(0.0));
    assert_eq!(context.image, solid_context.image);
    assert_eq!(context.report.coverage.framed_bounds_min, Some([-1.0; 3]));
    assert_eq!(context.report.coverage.framed_bounds_max, Some([1.0; 3]));
    assert_eq!(pixel(&context.image, 12, 64), gray(255));
    assert_eq!(pixel(&hidden_context.image, 12, 64), BLACK);
    scene[ghost].visible = false;
    let hidden_node = inspect(&scene, config, &focus);
    assert_eq!(hidden_context.image, hidden_node.image);
    assert_eq!(hidden_node.report.coverage.hidden_instances, 1);
}

#[test]
fn section_depth_covers_the_cap_without_its_hatch() {
    let mut scene = Scene::new();
    part(&mut scene, named("box"), None, cuboid([-1.0; 3], [1.0; 3]));
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Depth);
    let cap = inspect(
        &scene,
        config,
        &PreviewInspection::default().with_section_plane(SectionPlane {
            axis: Axis::PosZ,
            coord: 0.0,
            keep_positive: false,
        }),
    );
    let open = inspect(
        &scene,
        config,
        &PreviewInspection::default()
            .with_clip_plane(PreviewClipPlane::new([0.0, 0.0, 1.0], 0.0).unwrap()),
    );
    assert!(cap.report.coverage.section_cap_pixels > 0);
    for x in 70..90 {
        assert_eq!(pixel(&cap.image, x, 64), gray(148));
        assert_eq!(pixel(&open.image, x, 64), gray(40));
    }
}

#[test]
fn cardinal_preview_pixels_match_core_framing() {
    let min = [1e9, -7.0, 3.0];
    let max = [1e9 + 4.0, 1.0, 9.0];
    let bounds = OrthoRecenter::from_bounds(min, max);
    let viewport = OrthoViewport::new(0, 0, 111, 93);
    let corners = std::array::from_fn::<_, 8, _>(|corner| {
        bounds.position(std::array::from_fn(|axis| {
            if corner & (1 << axis) == 0 {
                min[axis]
            } else {
                max[axis]
            }
        }))
    });
    for space in [SceneSpace::GLTF, SceneSpace::BLENDER, SceneSpace::UNITY] {
        let mut scene = Scene::new();
        scene.space = space;
        part(&mut scene, named("box"), None, cuboid(min, max));
        let basis = OrthoBasis::new(space).unwrap();
        for (view, preview) in [
            (OrthoView::Front, PreviewView::Front),
            (OrthoView::Back, PreviewView::Back),
            (OrthoView::Left, PreviewView::Left),
            (OrthoView::Right, PreviewView::Right),
            (OrthoView::Top, PreviewView::Top),
            (OrthoView::Bottom, PreviewView::Bottom),
        ] {
            let camera = OrthoCamera::for_view(view, viewport, &basis, &bounds);
            let screen = corners.map(|corner| camera.project(corner));
            let extent = |coord: fn(baozi_core::ortho_camera::OrthoProjected) -> f64| {
                screen
                    .into_iter()
                    .map(coord)
                    .fold([f64::INFINITY, f64::NEG_INFINITY], |[min, max], v| {
                        [min.min(v), max.max(v)]
                    })
            };
            let [left, right] = extent(baozi_core::ortho_camera::OrthoProjected::x);
            let [top, bottom] = extent(baozi_core::ortho_camera::OrthoProjected::y);
            let config = bare(preview)
                .with_width(111)
                .with_height(93)
                .with_mode(PreviewMode::Depth);
            let out = render_scene_preview(&scene, &config, None).unwrap();
            assert_eq!(out.report.coverage.recenter_offset_world, bounds.center());
            for y in 0..out.image.height {
                for x in 0..out.image.width {
                    let inside = (left..right).contains(&(f64::from(x) + 0.5))
                        && (top..bottom).contains(&(f64::from(y) + 0.5));
                    assert_eq!(
                        pixel(&out.image, x, y),
                        gray(if inside { 255 } else { 0 }),
                        "{space:?}/{preview:?} at {x},{y}"
                    );
                }
            }
        }
    }
}
