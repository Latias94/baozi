use std::f64::consts::TAU;

use baozi_core::{
    AlphaMode, Axis, BlendMode, CancellationToken, LogicalMesh, Material, PbrMetallicRoughness,
    Primitive, Scene, ShadingModel, TopologyKind,
};
use baozi_eval::preview::{
    PreviewConfig, PreviewError, PreviewLayout, PreviewMode, PreviewView, render_scene_preview,
};

use crate::{cuboid, image, pixel};

fn strip(depth: [f64; 3], units: f64, backface: bool) -> Scene {
    let mut scene = Scene::new();
    scene.space.unit_scale_to_meters = Some(units);
    let points = [-0.14, 0.0, 0.14]
        .into_iter()
        .zip(depth)
        .flat_map(|(x, z)| [-0.1, 0.1].map(|y| [x / units, y / units, z / units]))
        .collect::<Vec<_>>();
    let mut primitive = Primitive::new(TopologyKind::Triangles, points.into());
    let mut indices = vec![0, 2, 3, 0, 3, 1, 2, 4, 5, 2, 5, 3];
    if backface {
        for triangle in indices.as_chunks_mut::<3>().0 {
            triangle.swap(1, 2);
        }
    }
    primitive.indices = Some(indices);
    scene.add_mesh(LogicalMesh::new(vec![primitive]));
    scene
}

fn bare(view: PreviewView) -> PreviewConfig {
    PreviewConfig::single(view)
        .with_width(241)
        .with_height(181)
        .with_show_grid(false)
        .with_show_overlay(false)
}

#[test]
fn top_view_ambient_occlusion_stays_local_to_a_cylinder_on_a_small_deck() {
    let mut scene = Scene::new();
    scene.space.up_axis = Some(Axis::PosZ);
    let mut deck = cuboid([-0.056, -0.028, -0.003], [0.056, 0.028, 0.0]);
    deck.material = Some(scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness {
            base_color: [0.5, 0.5, 0.5, 1.0],
            ..Default::default()
        },
    )));
    const SEGMENTS: u32 = 64;
    let mut positions = [0.0, 0.0025]
        .into_iter()
        .flat_map(|z| {
            (0..SEGMENTS).map(move |step| {
                let (sin, cos) = (TAU * f64::from(step) / f64::from(SEGMENTS)).sin_cos();
                [0.004 * cos, 0.004 * sin, z]
            })
        })
        .collect::<Vec<_>>();
    positions.extend([[0.0; 3], [0.0, 0.0, 0.0025]]);
    let mut cylinder = Primitive::new(TopologyKind::Triangles, positions.into());
    cylinder.indices = Some(
        (0..SEGMENTS)
            .flat_map(|step| {
                let next = (step + 1) % SEGMENTS;
                let (top, top_next) = (SEGMENTS + step, SEGMENTS + next);
                [
                    step,
                    next,
                    top_next,
                    step,
                    top_next,
                    top,
                    2 * SEGMENTS,
                    next,
                    step,
                    2 * SEGMENTS + 1,
                    top,
                    top_next,
                ]
            })
            .collect(),
    );
    scene.add_mesh(LogicalMesh::new(vec![deck, cylinder]));
    let config = bare(PreviewView::Top)
        .with_width(512)
        .with_height(512)
        .with_mode(PreviewMode::Albedo);
    let base = image(&scene, config);
    let ao = image(&scene, config.with_ssao(true));

    // The deck spans roughly 451 by 225 pixels, and the cylinder has a 16-pixel radius.
    let deck_color = pixel(&base, 40, 160);
    let mut distant_darkened = 0;
    let mut crease_darkened = 0;
    for y in 150..362 {
        for x in 36..476 {
            let radius = (f64::from(x) + 0.5 - 256.0).hypot(f64::from(y) + 0.5 - 256.0);
            if radius >= 45.0 {
                assert_eq!(pixel(&base, x, y), deck_color);
                distant_darkened += usize::from(pixel(&ao, x, y) != deck_color);
            } else if (18.0..24.0).contains(&radius) {
                assert_eq!(pixel(&base, x, y), deck_color);
                crease_darkened += usize::from(pixel(&ao, x, y)[0] + 6 < deck_color[0]);
            }
        }
    }
    assert_eq!(
        distant_darkened, 0,
        "AO must not produce distant ghost discs"
    );
    assert!(
        crease_darkened > 100,
        "darkened crease pixels: {crease_darkened}"
    );
}

#[test]
fn ambient_occlusion_darkens_a_concave_crease_and_preserves_flat_planes() {
    let corner = strip([0.11, 0.0, 0.11], 1.0, false);
    let config = bare(PreviewView::Front);
    for mode in [
        PreviewMode::Clay,
        PreviewMode::Albedo,
        PreviewMode::Shaded,
        PreviewMode::Contact,
    ] {
        let config = config.with_mode(mode);
        let base = image(&corner, config);
        let ao = image(&corner, config.with_ssao(true));
        let seam: u32 = (110..131)
            .map(|x| u32::from(pixel(&base, x, 90)[0] - pixel(&ao, x, 90)[0]))
            .sum();
        assert!(seam > 120, "{mode:?} seam darkening {seam}");
        for x in [20, 40, 200, 220] {
            assert_eq!(pixel(&ao, x, 90), pixel(&base, x, 90), "{mode:?} at x={x}");
        }
        for (before, after) in base
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(ao.rgba.as_chunks::<4>().0)
        {
            assert_eq!(before[3], after[3]);
            assert!(
                after[0] <= before[0] && after[0] >= (f64::from(before[0]) * 0.35).round() as u8
            );
        }
    }
    for backface in [false, true] {
        for depths in [[0.3; 3], [-0.35, 0.0, 0.35], [0.35, 0.0, -0.35]] {
            let plane = strip(depths, 1.0, backface);
            for view in [PreviewView::Front, PreviewView::Iso] {
                let config = bare(view);
                assert_eq!(
                    image(&plane, config),
                    image(&plane, config.with_ssao(true)),
                    "{view:?} {depths:?} backface={backface}"
                );
            }
        }
    }

    let millimeters = strip([0.11, 0.0, 0.11], 0.001, false);
    assert_eq!(
        image(&corner, config.with_ssao(true)),
        image(&millimeters, config.with_ssao(true))
    );
    let mut large = corner;
    large.space.unit_scale_to_meters = Some(100.0);
    assert_eq!(image(&large, config), image(&large, config.with_ssao(true)));

    let convex = strip([0.0, 0.11, 0.0], 1.0, false);
    assert_eq!(
        image(&convex, config),
        image(&convex, config.with_ssao(true))
    );
}

#[test]
fn ambient_occlusion_smooths_the_length_of_a_crease() {
    let scene = strip([0.14, 0.0, 0.14], 1.0, false);
    let config = bare(PreviewView::Front).with_width(420).with_height(320);
    let base = image(&scene, config);
    let ao = image(&scene, config.with_ssao(true));
    let darkening = |x, y| pixel(&base, x, y)[0] - pixel(&ao, x, y)[0];
    let max_step = (165..255)
        .flat_map(|x| (40..279).map(move |y| darkening(x, y).abs_diff(darkening(x, y + 1))))
        .max()
        .unwrap();
    // Sample the middle of the strip, where shadow strength should be constant along the crease.
    let max_ripple = (165..255)
        .flat_map(|x| (136..184).map(move |y| darkening(x, y).abs_diff(darkening(x, 160))))
        .max()
        .unwrap();
    assert!(darkening(215, 160) > 15);
    assert!(max_step <= 7, "shadow step of {max_step} RGB levels");
    assert!(max_ripple <= 2, "visible tiling of {max_ripple} RGB levels");
}

#[test]
fn ambient_occlusion_preserves_unlit_pixels_and_shadows_the_lit_neighbor() {
    let mut scene = strip([0.11, 0.0, 0.11], 1.0, false);
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [1.0, 0.25, 0.0, 1.0],
        ..Default::default()
    });
    material.shading_model = ShadingModel::Unlit;
    let unlit_id = scene.add_material(material);
    let primitives = &mut scene.meshes[0].primitives;
    let mut unlit = primitives[0].clone();
    primitives[0].indices.as_mut().unwrap().drain(..6);
    unlit.indices.as_mut().unwrap().truncate(6);
    unlit.material = Some(unlit_id);
    primitives.push(unlit);

    let config = bare(PreviewView::Front).with_mode(PreviewMode::Shaded);
    for alpha in [AlphaMode::Opaque, AlphaMode::Blend(BlendMode::Alpha)] {
        scene[unlit_id].alpha_mode = alpha;
        let base = image(&scene, config);
        let ao = image(&scene, config.with_ssao(true));
        let unlit_color = [255, 137, 0, 255];
        let mut unlit_pixels = 0;
        for (before, after) in base
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(ao.rgba.as_chunks::<4>().0)
        {
            if *before == unlit_color {
                assert_eq!(before, after, "{alpha:?}");
                unlit_pixels += 1;
            }
        }
        assert!(unlit_pixels > 1_000, "{alpha:?}");
        assert!((121..132).any(|x| pixel(&base, x, 90)[0] > pixel(&ao, x, 90)[0] + 8));
    }
}

#[test]
fn ambient_occlusion_reaches_across_the_long_axis_of_a_wide_short_panel() {
    let mut scene = Scene::new();
    let plate = |left, right, z| {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![
                [left, -0.01, z],
                [right, -0.01, z],
                [right, 0.01, z],
                [left, 0.01, z],
            ]
            .into(),
        );
        primitive.indices = Some(vec![0, 1, 2, 0, 2, 3]);
        primitive
    };
    // The 14-pixel gap requires taps along the long axis of this 20-pixel-high panel.
    scene.add_mesh(LogicalMesh::new(vec![
        plate(-0.2_f64, 0.0, 0.0),
        plate(0.016, 0.2, 0.006),
    ]));
    let config = bare(PreviewView::Front).with_width(400).with_height(20);
    let base = image(&scene, config);
    let ao = image(&scene, config.with_ssao(true));
    assert!((190..200).any(|x| (5..15).any(|y| pixel(&base, x, y)[0] > pixel(&ao, x, y)[0])));
    assert_eq!(pixel(&base, 60, 10), pixel(&ao, 60, 10));
    assert_eq!(pixel(&base, 210, 10), pixel(&ao, 210, 10));
}

#[test]
fn ambient_occlusion_smoothing_stops_at_a_foreground_edge() {
    let mut scene = strip([0.14, 0.0, 0.14], 1.0, false);
    let mut plate = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [-0.14_f64, -0.1, 0.3],
            [0.14, -0.1, 0.3],
            [0.14, 0.0, 0.3],
            [-0.14, 0.0, 0.3],
        ]
        .into(),
    );
    plate.indices = Some(vec![0, 1, 2, 0, 2, 3]);
    scene.add_mesh(LogicalMesh::new(vec![plate]));
    let config = bare(PreviewView::Front).with_width(420).with_height(320);
    let base = image(&scene, config);
    let ao = image(&scene, config.with_ssao(true));
    assert!(pixel(&base, 215, 159)[0] > pixel(&ao, 215, 159)[0] + 5);
    for y in 160..320 {
        for x in 0..420 {
            assert_eq!(pixel(&ao, x, y), pixel(&base, x, y), "({x}, {y})");
        }
    }
}

#[test]
fn ambient_occlusion_uses_the_composited_translucent_depth() {
    let mut scene = strip([0.11, 0.0, 0.11], 1.0, false);
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: [0.5, 0.75, 0.25, 0.5],
        ..Default::default()
    });
    material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    scene.meshes[0].primitives[0].material = Some(scene.add_material(material));
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Shaded);
    let base = image(&scene, config);
    let ao = image(&scene, config.with_ssao(true));
    assert!(pixel(&base, 115, 90)[1] > pixel(&ao, 115, 90)[1] + 8);
    for x in [20, 40, 200, 220] {
        assert_eq!(pixel(&base, x, 90), pixel(&ao, x, 90));
    }
}

#[test]
fn quad_ambient_occlusion_matches_independent_panels() {
    let scene = strip([0.11, 0.0, 0.11], 1.0, false);
    let quad = bare(PreviewView::Front)
        .with_width(483)
        .with_height(363)
        .with_layout(PreviewLayout::Quad);
    let before = image(&scene, quad);
    let output = render_scene_preview(&scene, &quad.with_ssao(true), None).unwrap();
    assert_ne!(before, output.image);
    for panel in output.report.panels {
        let single = bare(panel.view);
        let before_single = image(&scene, single);
        let after_single = image(&scene, single.with_ssao(true));
        for y in 0..panel.height {
            for x in 0..panel.width {
                let delta = |a: [u8; 4], b: [u8; 4]| {
                    std::array::from_fn::<_, 4, _>(|c| i16::from(a[c]) - i16::from(b[c]))
                };
                assert_eq!(
                    delta(
                        pixel(&before, x + panel.x, y + panel.y),
                        pixel(&output.image, x + panel.x, y + panel.y)
                    ),
                    delta(pixel(&before_single, x, y), pixel(&after_single, x, y)),
                    "{:?} ({x}, {y})",
                    panel.view,
                );
            }
        }
    }
    for y in 0..before.height {
        assert_eq!(pixel(&before, 241, y), pixel(&output.image, 241, y));
    }
    for x in 0..before.width {
        assert_eq!(pixel(&before, x, 181), pixel(&output.image, x, 181));
    }
}

#[test]
fn ambient_occlusion_skips_diagnostic_color_modes() {
    let scene = strip([0.11, 0.0, 0.11], 1.0, false);
    for mode in [
        PreviewMode::Normals,
        PreviewMode::Wireframe,
        PreviewMode::PartId,
        PreviewMode::Meshlets,
    ] {
        let config = bare(PreviewView::Front).with_mode(mode);
        assert_eq!(
            image(&scene, config),
            image(&scene, config.with_ssao(true)),
            "{mode:?}"
        );
    }
}

#[test]
fn ambient_occlusion_bills_rotated_taps_and_three_rows_per_panel() {
    let scene = Scene::new();
    let single = bare(PreviewView::Front);
    let quad = single
        .with_width(384)
        .with_height(364)
        .with_layout(PreviewLayout::Quad);
    let tap_table = 16 * 16 * (size_of::<[i64; 2]>() + size_of::<f64>());
    for (config, panel_width) in [(single, 241), (quad, 191)] {
        let framebuffer = (config.width * config.height * 8) as usize;
        let requested = framebuffer + tap_table + 3 * panel_width * size_of::<f32>();
        let config = config.with_budget(config.budget.with_max_memory_bytes(framebuffer));
        image(&scene, config);
        image(
            &scene,
            config.with_mode(PreviewMode::Normals).with_ssao(true),
        );
        let enabled = config.with_ssao(true);
        let limit = requested - 1;
        assert!(matches!(
            render_scene_preview(
                &scene,
                &enabled.with_budget(enabled.budget.with_max_memory_bytes(limit)),
                None,
            ),
            Err(PreviewError::BudgetExceeded {
                resource: "memory_bytes",
                requested: actual_request,
                limit: actual_limit,
            }) if actual_request == requested && actual_limit == limit
        ));
        image(
            &scene,
            enabled.with_budget(enabled.budget.with_max_memory_bytes(requested)),
        );
    }
}

#[test]
fn shaded_ambient_occlusion_bills_one_unlit_flag_per_pixel() {
    let scene = Scene::new();
    let config = bare(PreviewView::Front)
        .with_mode(PreviewMode::Shaded)
        .with_ssao(true);
    let pixels = (config.width * config.height) as usize;
    let taps = 16 * 16 * (size_of::<[i64; 2]>() + size_of::<f64>());
    let requested = pixels * 9 + taps + 3 * config.width as usize * size_of::<f32>();
    let at = |limit| config.with_budget(config.budget.with_max_memory_bytes(limit));
    assert!(matches!(
        render_scene_preview(&scene, &at(requested - 1), None),
        Err(PreviewError::BudgetExceeded { resource: "memory_bytes", requested: actual, limit })
            if actual == requested && limit == requested - 1
    ));
    image(&scene, at(requested));
}

#[test]
fn ambient_occlusion_needs_no_scratch_when_a_panel_has_no_neighbors_on_an_axis() {
    let scene = Scene::new();
    let single = bare(PreviewView::Front).with_width(1).with_height(1);
    let narrow = single.with_height(96);
    let quad = single
        .with_width(3)
        .with_height(3)
        .with_layout(PreviewLayout::Quad);
    for config in [single, narrow, quad] {
        let framebuffer = (config.width * config.height * 8) as usize;
        let config = config.with_budget(config.budget.with_max_memory_bytes(framebuffer));
        assert_eq!(image(&scene, config), image(&scene, config.with_ssao(true)));
    }
}

#[test]
fn dimensions_require_only_fixed_panel_scratch() {
    let scene = Scene::new();
    let config = bare(PreviewView::Front);
    let framebuffer = (config.width * config.height * 8) as usize;
    let enabled = config
        .with_budget(config.budget.with_max_memory_bytes(framebuffer))
        .with_show_dimensions(true);
    let error = render_scene_preview(&scene, &enabled, None).unwrap_err();
    let PreviewError::BudgetExceeded {
        resource: "memory_bytes",
        requested,
        limit,
    } = error
    else {
        panic!("expected a memory budget error, got {error}");
    };
    assert_eq!(limit, framebuffer);
    assert!((framebuffer + 1..framebuffer + 512).contains(&requested));
    image(
        &scene,
        enabled.with_budget(enabled.budget.with_max_memory_bytes(requested)),
    );
}

#[test]
fn ambient_occlusion_respects_cancellation() {
    let scene = Scene::new();
    let config = bare(PreviewView::Front).with_ssao(true);
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert!(matches!(
        render_scene_preview(&scene, &config, Some(&cancellation)),
        Err(PreviewError::Cancelled)
    ));
}
