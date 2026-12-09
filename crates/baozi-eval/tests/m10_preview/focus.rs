use baozi_core::{
    AlphaMode, AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget,
    AnimationValues, BlendMode, LogicalMesh, Material, NodeId, PbrMetallicRoughness, Scene,
    ShadingModel,
};
use baozi_eval::preview::{
    PreviewError, PreviewInspection, PreviewMode, PreviewOutput, PreviewTextures, PreviewView,
    render_pose_preview_with_inspection, render_scene_preview,
    render_scene_preview_with_inspection,
};
use baozi_eval::{EvalError, SceneEvaluator, ScenePose, visible_occurrence_labels};

use crate::{bare, cuboid, inspect, named, part, pixel, quad, translation};

fn unlit(color: [f32; 4]) -> Material {
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color: color,
        ..Default::default()
    });
    material.shading_model = ShadingModel::Unlit;
    material
}

fn chassis_and_screw() -> (Scene, NodeId) {
    let mut scene = Scene::new();
    let mut assembly = named("assembly");
    assembly.transform = translation(1e9, 0.0, 0.0);
    let root = scene.add_root_node(assembly);
    let mut shell = cuboid([-0.5; 3], [0.5; 3]);
    shell.material = Some(scene.add_material(unlit([0.03, 0.12, 0.92, 1.0])));
    let chassis = part(&mut scene, named("chassis"), Some(root), shell);
    let mut screw = cuboid([-0.0025; 3], [0.0025; 3]);
    screw.material = Some(scene.add_material(unlit([0.9, 0.04, 0.015, 1.0])));
    let mut owner = named("screw");
    owner.transform = translation(0.023, -0.016, 0.0);
    part(&mut scene, owner, Some(root), screw);
    (scene, chassis)
}

#[test]
fn small_wide_pose_focus_fills_the_panel_through_an_opaque_shell() {
    let (scene, chassis) = chassis_and_screw();
    let config = bare(PreviewView::Front)
        .with_mode(PreviewMode::Shaded)
        .with_show_dimensions(true);
    let options = PreviewInspection::default().with_focus_part("assembly/screw");
    assert_eq!(options.ghost_alpha, 0.18);
    let focused = inspect(&scene, config, &options);
    let high_alpha = inspect(&scene, config, &options.clone().with_ghost_alpha(0.65));
    let transparent = inspect(&scene, config, &options.clone().with_ghost_alpha(0.0));
    let full = render_scene_preview(&scene, &config, None).unwrap();
    let mut screw_only = scene.clone();
    screw_only[chassis].visible = false;
    let screw_only = inspect(&screw_only, config, &options);
    assert!(transparent.image == screw_only.image);
    assert_eq!(
        transparent.report.coverage.covered_pixel_count,
        screw_only.report.coverage.covered_pixel_count
    );
    let coverage = &focused.report.coverage;
    assert_eq!(coverage.bounds_min, full.report.coverage.bounds_min);
    assert_eq!(coverage.bounds_max, full.report.coverage.bounds_max);
    assert_eq!(
        coverage.framed_bounds_min,
        screw_only.report.coverage.bounds_min
    );
    assert_eq!(
        coverage.framed_bounds_max,
        screw_only.report.coverage.bounds_max
    );
    assert_eq!(
        coverage.recenter_offset_world[0],
        1e9 + f64::from(0.023_f32)
    );
    assert!(
        (coverage.framed_bounds_max.unwrap()[0] - coverage.framed_bounds_min.unwrap()[0] - 0.005)
            .abs()
            < 1e-6
    );
    assert!(screw_only.report.coverage.covered_pixel_count > 12_000);
    assert_eq!(coverage.covered_pixel_count, coverage.total_pixel_count);
    for (x, y) in [(80, 64), (30, 28), (118, 82)] {
        let clear = pixel(&screw_only.image, x, y);
        let low = pixel(&focused.image, x, y);
        let high = pixel(&high_alpha.image, x, y);
        let blocked = pixel(&full.image, 80, 64);
        assert!(clear[0] > low[0] && low[0] > high[0] && high[0] > blocked[0]);
        assert!(clear[2] < low[2] && low[2] < high[2] && high[2] < blocked[2]);
    }
    // The metric HUD uses the focused frame, including its calibration in millimeters.
    let ink = |output: &PreviewOutput| {
        (88..123)
            .flat_map(|y| (80..155).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(&output.image, x, y) == [231, 238, 248, 255])
            .collect::<Vec<_>>()
    };
    assert!(ink(&focused).len() > 70);
    assert_eq!(ink(&focused), ink(&screw_only));
    assert_ne!(ink(&focused), ink(&full));
}

fn overlap(shelf_depth: f64, shelf_rise: f64) -> Scene {
    let mut scene = Scene::new();
    let mut target = quad([-0.03; 2], [0.03; 2], 0.0);
    target.material = Some(scene.add_material(unlit([0.75, 0.25, 0.08, 1.0])));
    part(&mut scene, named("target"), None, target);
    let mut shelf = quad([-0.03; 2], [0.0, 0.03], shelf_depth);
    shelf.positions = vec![
        [-0.03, -0.03, shelf_depth],
        [0.0, -0.03, shelf_depth + shelf_rise],
        [0.0, 0.03, shelf_depth + shelf_rise],
        [-0.03, 0.03, shelf_depth],
    ]
    .into();
    // A reversed shelf also makes the context visible in the neutral and normal palettes.
    for triangle in shelf.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
        triangle.swap(1, 2);
    }
    shelf.material = Some(scene.add_material(unlit([0.08, 0.22, 0.85, 1.0])));
    part(&mut scene, named("shelf"), None, shelf);
    scene
}

#[test]
fn ghost_fragments_do_not_participate_in_ssao() {
    // Keep the shelf inside the sampling radius when it is rendered as solid geometry.
    let mut scene = overlap(0.002, 0.0);
    // The target must receive SSAO so the shelf's contribution is observable.
    scene.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Shaded);
    let options = PreviewInspection::default().with_focus_part("target");
    let legacy = render_scene_preview(&scene, &config, None).unwrap();
    let legacy_ao = render_scene_preview(&scene, &config.with_ssao(true), None).unwrap();
    assert!(pixel(&legacy.image, 82, 64)[0] > pixel(&legacy_ao.image, 82, 64)[0] + 6);
    let focus = inspect(&scene, config, &options);
    let focus_ao = inspect(&scene, config.with_ssao(true), &options);
    assert_ne!(pixel(&focus.image, 68, 64), pixel(&focus.image, 87, 64));
    assert!(
        focus.image == focus_ao.image,
        "ghosts changed the focused SSAO"
    );
}

#[test]
fn focus_ghosting_supports_each_display_mode_and_preserves_flat_evidence() {
    let scene = overlap(0.018, 0.008);
    let options = PreviewInspection::default().with_focus_part("target");
    let high = options.clone().with_ghost_alpha(1.0);
    let config = bare(PreviewView::Front);
    for mode in [
        PreviewMode::Clay,
        PreviewMode::Normals,
        PreviewMode::Wireframe,
        PreviewMode::Meshlets,
        PreviewMode::Albedo,
        PreviewMode::Shaded,
    ] {
        let low = inspect(&scene, config.with_mode(mode), &options);
        let high = inspect(&scene, config.with_mode(mode), &high);
        let without_highlight = inspect(
            &scene,
            config.with_mode(mode).with_highlight_backfaces(false),
            &options,
        );
        assert!(
            low.image == without_highlight.image,
            "{mode:?} tinted the ghost backface"
        );
        assert!(low.image != high.image, "{mode:?} ignored ghost opacity");
        assert_eq!(
            pixel(&low.image, 100, 64),
            pixel(&high.image, 100, 64),
            "{mode:?}"
        );
    }
    for mode in [PreviewMode::PartId, PreviewMode::Contact] {
        let config = config.with_mode(mode);
        let low = inspect(&scene, config, &options);
        assert!(
            low == inspect(&scene, config, &high),
            "{mode:?} used ghost opacity"
        );
        assert!(
            low.image == render_scene_preview(&scene, &config, None).unwrap().image,
            "{mode:?} changed evidence colors"
        );
        if mode == PreviewMode::PartId {
            assert_eq!(pixel(&low.image, 56, 64), [0xb9, 0x72, 0x5c, 255]);
            assert_eq!(pixel(&low.image, 100, 64), [0x8d, 0xc7, 0xe9, 255]);
        } else {
            assert!(low.report.contacts.is_some());
        }
    }
}

#[test]
fn named_focus_uses_canonical_labels_for_batches_and_sampled_visibility() {
    let mut scene = Scene::new();
    let root = scene.add_root_node(named("assembly"));
    let node = scene.add_child_node(root, named("pin")).unwrap();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![cuboid([-0.25; 3], [0.25; 3])]));
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].instance_transforms = Some(vec![
        translation(-2.0, 0.0, 0.0),
        translation(2.0, 0.0, 0.0),
    ]);
    assert_eq!(
        visible_occurrence_labels(&scene, 1024, None).unwrap(),
        ["assembly/pin#1", "assembly/pin#2"],
    );
    assert!(matches!(
        visible_occurrence_labels(&scene, 64, None),
        Err(EvalError::LimitExceeded(_)),
    ));
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::Pointer("/nodes/0/extensions/KHR_node_visibility/visible".into()),
            AnimationInterpolation::Step,
            vec![0.0, 1.0],
            AnimationValues::Bool(vec![true, false]),
        )],
    ));
    let config = bare(PreviewView::Front);
    let options = PreviewInspection::default().with_focus_part("assembly/pin#2");
    let second = inspect(&scene, config, &options);
    assert_eq!(
        second.report.coverage.recenter_offset_world,
        [2.0, 0.0, 0.0]
    );
    assert_eq!(
        second.report.coverage.framed_bounds_min,
        Some([1.75, -0.25, -0.25])
    );
    let render = |options: &PreviewInspection| {
        render_scene_preview_with_inspection(
            &scene,
            &config,
            &PreviewTextures::default(),
            options,
            None,
        )
    };
    for label in ["pin", "assembly/pin"] {
        let batch = render(&PreviewInspection::default().with_focus_part(label)).unwrap();
        assert_eq!(
            batch.report.coverage.framed_bounds_min,
            Some([-2.25, -0.25, -0.25])
        );
        assert_eq!(
            batch.report.coverage.framed_bounds_max,
            Some([2.25, 0.25, 0.25])
        );
    }
    for label in ["assembly/Pin#2", "pin#2", "assembly/pin#3"] {
        assert!(
            matches!(render(&PreviewInspection::default().with_focus_part(label)), Err(PreviewError::InvalidConfig(message)) if message.contains(label) && message.contains("available parts: assembly/pin#1, assembly/pin#2"))
        );
    }
    for alpha in [-0.01, 1.001, f32::NAN, f32::INFINITY] {
        assert!(
            matches!(render(&options.clone().with_ghost_alpha(alpha)), Err(PreviewError::InvalidConfig(message)) if message.contains("ghost_alpha"))
        );
    }
    let mut pose = ScenePose::default();
    SceneEvaluator::new()
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    assert!(scene[root].visible);
    assert!(
        matches!(render_pose_preview_with_inspection(&scene, &pose, &config, &PreviewTextures::default(), &options, None), Err(PreviewError::InvalidConfig(message)) if message.contains("assembly/pin#2") && message.contains("available parts: none"))
    );
}

#[test]
fn focus_by_group_name_or_path_frames_all_visible_descendants() {
    let mut scene = Scene::new();
    let base = scene.add_root_node(named("base"));
    let link1 = scene.add_child_node(base, named("link1")).unwrap();
    let group = scene.add_child_node(link1, named("link2")).unwrap();
    let solid = || cuboid([-0.25; 3], [0.25; 3]);
    let barrel = part(&mut scene, named("barrel_geo"), Some(group), solid());
    scene[barrel].transform = translation(-1.0, 0.0, 0.0);
    scene.meshes[0].name = Some("m12_barrel".into());
    let cap = part(&mut scene, named("cap_geo"), Some(group), solid());
    scene[cap].transform = translation(1.0, 0.0, 0.0);
    let hidden = part(&mut scene, named("hidden"), Some(group), solid());
    scene[hidden].visible = false;
    scene[hidden].transform = translation(-20.0, 0.0, 0.0);
    let context = part(&mut scene, named("link20"), Some(link1), solid());
    scene[context].transform = translation(10.0, 0.0, 0.0);

    let config = bare(PreviewView::Front).with_mode(PreviewMode::Shaded);
    let frame = |scene, query| {
        let options = PreviewInspection::default()
            .with_focus_part(query)
            .with_ghost_alpha(0.0);
        inspect(scene, config, &options)
    };
    let mut isolated = scene.clone();
    isolated[context].visible = false;
    let expected = render_scene_preview(&isolated, &config, None).unwrap();
    for query in ["base/link1/link2", "link2"] {
        let group = frame(&scene, query);
        assert_eq!(
            group.report.coverage.framed_bounds_min,
            Some([-1.25, -0.25, -0.25])
        );
        assert_eq!(
            group.report.coverage.framed_bounds_max,
            Some([1.25, 0.25, 0.25])
        );
        assert!(group.image == expected.image, "{query}");
    }
    for query in ["base/link1/link2/barrel_geo", "barrel_geo", "m12_barrel"] {
        let barrel = frame(&scene, query);
        assert_eq!(
            barrel.report.coverage.framed_bounds_min,
            Some([-1.25, -0.25, -0.25])
        );
        assert_eq!(
            barrel.report.coverage.framed_bounds_max,
            Some([-0.75, 0.25, 0.25])
        );
    }
    assert_eq!(
        visible_occurrence_labels(&scene, 4096, None).unwrap(),
        [
            "base/link1/link2/barrel_geo",
            "base/link1/link2/cap_geo",
            "base/link1/link20"
        ],
    );
}

#[test]
fn missing_focus_label_has_a_bounded_utf8_excerpt() {
    let mut scene = Scene::new();
    part(
        &mut scene,
        named("target"),
        None,
        cuboid([-0.5; 3], [0.5; 3]),
    );
    let config = bare(PreviewView::Front).with_width(8).with_height(8);
    let config = config.with_budget(config.budget.with_max_memory_bytes(4096));
    let label = "界".repeat(3414);
    let expected_excerpt = "界".repeat(21);
    let options = PreviewInspection::default().with_focus_part(label);
    let error = render_scene_preview_with_inspection(
        &scene,
        &config,
        &PreviewTextures::default(),
        &options,
        None,
    )
    .unwrap_err();
    let PreviewError::InvalidConfig(message) = error else {
        panic!("{error}");
    };
    assert!(message.len() < 160);
    assert!(message.contains(&format!("{expected_excerpt:?}...")));
    assert!(message.contains("10242 bytes"));
}

#[test]
fn focus_admits_ghost_memory_before_allocating_the_queue() {
    let (scene, _) = chassis_and_screw();
    let pose = ScenePose::from_rest(&scene).unwrap();
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Shaded);
    let options = PreviewInspection::default().with_focus_part("assembly/screw");
    let textures = PreviewTextures::default();
    let render = |limit, options: &PreviewInspection| {
        render_pose_preview_with_inspection(
            &scene,
            &pose,
            &config.with_budget(config.budget.with_max_memory_bytes(limit)),
            &textures,
            options,
            None,
        )
    };
    let minimum = |options: &PreviewInspection| {
        let mut limit = 0;
        for _ in 0..8 {
            match render(limit, options) {
                Ok(_) => return limit,
                Err(PreviewError::BudgetExceeded {
                    resource: "memory_bytes",
                    requested,
                    ..
                }) => {
                    assert!(requested > limit);
                    limit = requested;
                }
                Err(error) => panic!("{error}"),
            }
        }
        panic!("could not reach exact admission limit");
    };
    let opaque_limit = minimum(&PreviewInspection::default());
    let ghost_limit = minimum(&options);
    assert!(ghost_limit > opaque_limit + 10 * (config.width * config.height) as usize);
    assert!(
        matches!(render(ghost_limit - 1, &options), Err(PreviewError::BudgetExceeded { resource: "memory_bytes", requested, limit }) if requested == ghost_limit && limit == ghost_limit - 1)
    );
    assert_eq!(
        render(ghost_limit, &options)
            .unwrap()
            .report
            .coverage
            .rendered_triangles,
        24
    );
}

#[test]
fn context_behind_a_translucent_focus_blends_in_depth_order() {
    let mut scene = Scene::new();
    let mut overlay = unlit([0.9, 0.05, 0.0, 0.5]);
    overlay.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    let mut target = quad([-0.03; 2], [0.03; 2], 0.0);
    target.material = Some(scene.add_material(overlay));
    part(&mut scene, named("target"), None, target);
    let mut context = quad([-0.03; 2], [0.03; 2], -0.02);
    context.material = Some(scene.add_material(unlit([0.0, 0.05, 0.95, 1.0])));
    let context = part(&mut scene, named("context"), None, context);
    let options = PreviewInspection::default()
        .with_focus_part("target")
        .with_ghost_alpha(0.5);
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Shaded);
    let both = inspect(&scene, config, &options);
    scene[context].visible = false;
    let only = inspect(&scene, config, &options);
    let [red, _, blue, _] = pixel(&both.image, 80, 64);
    let [clear_red, _, clear_blue, _] = pixel(&only.image, 80, 64);
    assert!(red.abs_diff(clear_red) <= 3 && blue > clear_blue + 60);
}
