use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, AuthoredTransform, Axis, CancellationToken, FrontFaceWinding, Handedness,
    InfluenceRows, LogicalMesh, Mat4, MeshInstanceId, Node, Primitive, Quat, Scene, Skin,
    TopologyKind, TypedAttribute,
};
use baozi_eval::preview::{
    PreviewBudget, PreviewConfig, PreviewError, PreviewLayout, PreviewMode, PreviewOutput,
    PreviewView, render_pose_preview, render_scene_preview,
};
use baozi_eval::{EvalError, SceneEvaluator, ScenePose};

fn box_primitive(inverted: bool) -> Primitive {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [-0.5_f32, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [-0.5, 0.5, -0.5],
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
        ]
        .into(),
    );
    let mut indices = vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0, 1, 5, 0, 5, 4,
        3, 7, 6, 3, 6, 2,
    ];
    if inverted {
        for face in indices.as_chunks_mut::<3>().0 {
            face.swap(1, 2);
        }
    }
    primitive.indices = Some(indices);
    primitive
}

fn transform(translation: [f32; 3], scale: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: translation.into(),
        rotation: Quat::IDENTITY,
        scale: scale.into(),
    }
}

fn placed(primitive: Primitive, placement: AuthoredTransform) -> (Scene, MeshInstanceId) {
    let mut scene = Scene::new();
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let mut node = Node::new();
    node.transform = placement;
    let node = scene.add_root_node(node);
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    (scene, instance)
}

fn bare(view: PreviewView) -> PreviewConfig {
    PreviewConfig::single(view)
        .with_width(112)
        .with_height(96)
        .with_show_grid(false)
        .with_show_overlay(false)
}

fn render(scene: &Scene, config: PreviewConfig) -> PreviewOutput {
    render_scene_preview(scene, &config, None).unwrap()
}

fn assert_budget_error(scene: &Scene, config: PreviewConfig, expected: (&str, usize, usize)) {
    let error = render_scene_preview(scene, &config, None).unwrap_err();
    let PreviewError::BudgetExceeded {
        resource,
        requested,
        limit,
    } = error
    else {
        panic!("expected a budget error, got {error}");
    };
    assert_eq!((resource, requested, limit), expected);
}

fn pixel(output: &PreviewOutput, x: u32, y: u32) -> &[u8] {
    let offset = (y * output.image.width + x) as usize * 4;
    &output.image.rgba[offset..offset + 4]
}

#[test]
fn point_only_scene_reports_unrendered_points() {
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(vec![Primitive::new(
        TopologyKind::Points,
        vec![[0.0_f32; 3], [1.0; 3], [2.0; 3]].into(),
    )]));
    let output = render(&scene, bare(PreviewView::Iso));
    let coverage = output.report.coverage;
    assert!(!coverage.is_empty_scene);
    assert_eq!(coverage.covered_pixel_count, 0);
    assert_eq!(coverage.unrendered_point_primitives, 1);
    assert_eq!(coverage.unrendered_points, 3);
    assert_eq!(coverage.bounds_max, Some([2.0; 3]));
    assert_eq!(coverage.unplaced_meshes_rendered, 0);
}

#[test]
fn large_world_offset_1e9_renders_cleanly() {
    let center = [1e9_f32, -2e9, 5e8];
    let (scene, _) = placed(box_primitive(false), transform(center, [1.0; 3]));
    let (origin, _) = placed(box_primitive(false), transform([0.0; 3], [1.0; 3]));
    let config = bare(PreviewView::Iso);
    let output = render(&scene, config);
    let coverage = &output.report.coverage;
    assert_eq!(coverage.recenter_offset_world, center.map(f64::from));
    assert_eq!(
        coverage.bounds_min,
        Some(center.map(|v| f64::from(v) - 0.5))
    );
    assert_eq!(
        coverage.bounds_max,
        Some(center.map(|v| f64::from(v) + 0.5))
    );
    assert!(coverage.covered_pixel_count > 2500);
    assert_eq!(output.image, render(&origin, config).image);

    let mut unplaced = Scene::new();
    let mut primitive = box_primitive(false);
    primitive.positions = (0..8)
        .map(|index| {
            let point = primitive.positions.get_f64(index);
            std::array::from_fn(|i| point[i] + f64::from(center[i]))
        })
        .collect::<Vec<_>>()
        .into();
    unplaced.add_mesh(LogicalMesh::new(vec![primitive]));
    let fallback = render(&unplaced, config);
    assert_eq!(fallback.image, output.image);
    assert_eq!(fallback.report.coverage.unplaced_meshes_rendered, 1);
}

#[test]
fn animated_hidden_node_and_mirrored_and_skinned_render_accurately() {
    let mut scene = Scene::new();
    let parent = scene.add_root_node(Node::new());
    let owner = scene.add_child_node(parent, Node::new()).unwrap();
    let joint = scene.add_root_node(Node::new());
    let skin = scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY]));
    let mut primitive = box_primitive(false);
    primitive.influences = Some(InfluenceRows::new(
        (0..=8).collect(),
        vec![0; 8],
        vec![1.0; 8],
    ));
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let instance = scene.add_mesh_instance(owner, mesh).unwrap();
    scene[instance].skin = Some(skin);
    scene[instance].instance_transforms = Some(vec![transform([0.0; 3], [-1.0, 1.0, 1.0])]);
    let clip = scene.add_animation(AnimationClip::new(
        2.0,
        vec![
            AnimationChannel::new(
                AnimationTarget::Pointer("/nodes/0/extensions/KHR_node_visibility/visible".into()),
                AnimationInterpolation::Step,
                vec![0.0, 2.0],
                AnimationValues::Bool(vec![true, false]),
            ),
            AnimationChannel::new(
                AnimationTarget::NodeTranslation(joint),
                AnimationInterpolation::Linear,
                vec![0.0, 2.0],
                AnimationValues::Vec3(vec![[0.0; 3], [6.0, 4.0, 0.0]]),
            ),
        ],
    ));
    scene.validate().unwrap();
    let config = bare(PreviewView::Iso);
    let rest = render(&scene, config).report.coverage;
    assert!(rest.covered_pixel_count > 2500);
    assert_eq!(rest.backfacing_pixel_count, 0);
    assert_eq!(rest.reflected_faces, 12);
    assert_eq!(rest.rendered_instances, 1);
    assert_eq!(rest.visible_mesh_instances, 1);

    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    evaluator
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();
    let animated = render_pose_preview(&scene, &pose, &config, None)
        .unwrap()
        .report
        .coverage;
    assert_eq!(animated.recenter_offset_world, [-3.0, 2.0, 0.0]);
    assert_eq!(animated.bounds_min, Some([-3.5, 1.5, -0.5]));
    assert_eq!(animated.covered_pixel_count, rest.covered_pixel_count);
    assert_eq!(animated.backfacing_pixel_count, 0);
    assert_eq!(animated.reflected_faces, 12);

    evaluator
        .evaluate_clip(&scene, clip, 2.0, &mut pose)
        .unwrap();
    assert_eq!(pose.local_visibility(), &[false, true, true]);
    let hidden = render_pose_preview(&scene, &pose, &config, None)
        .unwrap()
        .report
        .coverage;
    assert_eq!(hidden.hidden_instances, 1);
    assert_eq!(hidden.visible_mesh_instances, 0);
    assert_eq!(hidden.covered_pixel_count, 0);
    assert_eq!(hidden.bounds_min, None);
    assert!(hidden.is_empty_scene);
}

#[test]
fn high_instancing_exceeding_budget_fails_before_expansion() {
    let mut positions = vec![[0.0_f32; 3]; 1000];
    // A deformation pass would fail. Admission must use stream lengths alone here.
    positions[999][0] = f32::NAN;
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = Some(vec![0, 1, 2]);
    let (mut scene, instance) = placed(primitive, transform([0.0; 3], [1.0; 3]));
    scene[instance].instance_transforms = Some(vec![transform([0.0; 3], [1.0; 3]); 5000]);
    let config = bare(PreviewView::Front);
    let budget = PreviewBudget::default();
    for (budget, expected) in [
        (budget, ("vertices", 5_000_000, 2_000_000)),
        (budget.with_max_instances(4999), ("instances", 5000, 4999)),
        (
            budget.with_max_vertices(5_000_000).with_max_triangles(4999),
            ("triangles", 5000, 4999),
        ),
    ] {
        assert_budget_error(&scene, config.with_budget(budget), expected);
    }

    let budget = PreviewBudget::default()
        .with_max_vertices(5_000_000)
        .with_max_memory_bytes(16 * 1024 * 1024);
    assert!(matches!(
        render_scene_preview(&scene, &config.with_budget(budget), None),
        Err(PreviewError::BudgetExceeded {
            resource: "memory_bytes",
            ..
        })
    ));
}

#[test]
fn inverted_winding_box_detected_in_backfacing_pixels() {
    let (outward, _) = placed(box_primitive(false), transform([0.0; 3], [1.0; 3]));
    let (inward, _) = placed(box_primitive(true), transform([0.0; 3], [1.0; 3]));
    let config = bare(PreviewView::Iso);
    let front = render(&outward, config).report.coverage;
    let back = render(&inward, config).report.coverage;
    assert!(front.covered_pixel_count > 2500);
    assert_eq!(front.covered_pixel_count, back.covered_pixel_count);
    assert_eq!(front.backfacing_pixel_count, 0);
    assert_eq!(back.backfacing_pixel_count, back.covered_pixel_count);
    let without_highlight = render(&inward, config.with_highlight_backfaces(false));
    assert_eq!(back, without_highlight.report.coverage);
    assert_ne!(without_highlight.image, render(&inward, config).image);
}

#[test]
fn all_modes_and_layouts_succeed_deterministically() {
    use PreviewView::{Back, Front, Iso, Right, Top};
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(vec![box_primitive(false)]));
    for (layout, views) in [
        (PreviewLayout::Quad, &[Front, Right, Top, Iso][..]),
        (PreviewLayout::Single(Back), &[Back][..]),
    ] {
        let mut images = Vec::new();
        for mode in [
            PreviewMode::Clay,
            PreviewMode::Normals,
            PreviewMode::Wireframe,
            PreviewMode::Meshlets,
        ] {
            let config = PreviewConfig::default()
                .with_width(177)
                .with_height(145)
                .with_layout(layout)
                .with_mode(mode);
            let output = render(&scene, config);
            assert_eq!(output, render(&scene, config));
            let rgba = &output.image.rgba;
            assert_eq!(rgba.len(), 177 * 145 * 4);
            assert!(rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
            let (coverage, panels) = (&output.report.coverage, &output.report.panels);
            assert_eq!(coverage.total_pixel_count, 177 * 145);
            assert_eq!(coverage.rendered_triangles, 12);
            assert_eq!(coverage.backfacing_pixel_count, 0);
            assert!(panels.iter().map(|p| p.view).eq(views.iter().copied()));
            for panel in panels {
                assert_eq!(panel.label, panel.view.label());
                assert!(panel.covered_pixels > 1600);
                assert_eq!(panel.backfacing_pixels, 0);
            }
            let panel_total: usize = panels.iter().map(|p| p.covered_pixels).sum();
            assert_eq!(coverage.covered_pixel_count, panel_total);
            if layout == PreviewLayout::Quad {
                for (panel, (x, y)) in panels.iter().zip([(0, 0), (89, 0), (0, 73), (89, 73)]) {
                    assert_eq!(
                        (panel.x, panel.y, panel.width, panel.height),
                        (x, y, 88, 72)
                    );
                }
                assert_eq!(pixel(&output, 88, 25), &[0x36, 0x41, 0x54, 255]);
                assert_eq!(pixel(&output, 25, 72), &[0x36, 0x41, 0x54, 255]);
            }
            assert!(!images.contains(&output.image));
            images.push(output.image);
        }
    }
}

#[test]
fn topology_reports_distinguish_surface_faces_points_and_segments() {
    let square = [
        [-1.0_f32, -1.0, 0.0],
        [1.0, -1.0, 0.0],
        [1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
    ];
    let primitive = |topology| Primitive::new(topology, square.to_vec().into());
    let fan = primitive(TopologyKind::TriangleFan);
    let mut strip = primitive(TopologyKind::TriangleStrip);
    strip.indices = Some(vec![0, 1, 3, 2, 2]);
    let mut polygons = primitive(TopologyKind::Polygons);
    polygons.indices = Some(vec![0, 0, 0, 1, 2, 3, 0, 1, 1]);
    polygons.polygon_face_sizes = Some(vec![2, 4, 3]);
    let mesh = LogicalMesh::new(vec![
        fan,
        strip,
        polygons,
        primitive(TopologyKind::Lines),
        primitive(TopologyKind::LineStrip),
        primitive(TopologyKind::LineLoop),
    ]);
    let mut scene = Scene::new();
    scene.add_mesh(mesh);
    let coverage = render(&scene, bare(PreviewView::Front)).report.coverage;
    assert_eq!(coverage.unrendered_line_primitives, 3);
    assert_eq!(coverage.unrendered_line_segments, 2 + 3 + 4);
    assert_eq!(coverage.skipped_degenerate_triangles, 2);
    assert_eq!(coverage.skipped_polygon_faces, 2);
    assert_eq!(coverage.rendered_triangles, 6);
    assert_eq!(coverage.backfacing_pixel_count, 0);
}

#[test]
fn vertex_normals_and_declared_winding_are_used_in_world_space() {
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[-1.0_f32, 0.0, -1.0], [1.0, 0.0, -1.0], [0.0, 0.0, 1.0]].into(),
    );
    primitive.indices = Some(vec![0, 2, 1]);
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.6, -0.8, 0.0]; 3],
    ));
    let (mut scene, _) = placed(primitive, transform([1e9, 0.0, 0.0], [1.0; 3]));
    scene.space.up_axis = Some(Axis::PosZ);
    scene.space.front_axis = Some(Axis::NegY);
    scene.space.front_face_winding = Some(FrontFaceWinding::Clockwise);
    let config = bare(PreviewView::Front).with_mode(PreviewMode::Normals);
    let output = render(&scene, config);
    assert_eq!(output.report.coverage.backfacing_pixel_count, 0);
    assert_eq!(pixel(&output, 56, 48), &[204, 25, 128, 255]);
    scene.space.handedness = Some(Handedness::LeftHanded);
    let output = render(&scene, config);
    assert!(output.report.coverage.backfacing_pixel_count > 2000);
}

#[test]
fn dimensions_memory_and_cancellation_are_checked() {
    let scene = Scene::new();
    let config = bare(PreviewView::Top);
    for bad in [
        config.with_width(0),
        config.with_height(0),
        config.with_layout(PreviewLayout::Quad).with_width(1),
    ] {
        assert!(matches!(
            render_scene_preview(&scene, &bad, None),
            Err(PreviewError::InvalidConfig(_))
        ));
    }
    let budget = PreviewBudget::default()
        .with_max_width(111)
        .with_max_height(95);
    let bounded = config.with_budget(budget);
    assert_budget_error(&scene, bounded, ("width", 112, 111));
    assert_budget_error(&scene, bounded.with_width(111), ("height", 96, 95));
    let budget = PreviewBudget::default().with_max_memory_bytes(799);
    let small = config.with_width(10).with_height(10).with_budget(budget);
    assert_budget_error(&scene, small, ("memory_bytes", 800, 799));
    let tiny = render(
        &scene,
        config
            .with_width(2)
            .with_height(2)
            .with_layout(PreviewLayout::Quad),
    );
    assert!(tiny.report.coverage.is_empty_scene);
    let panels = &tiny.report.panels;
    assert_eq!(panels.len(), 4);
    assert!(
        panels
            .iter()
            .all(|panel| panel.width == 1 && panel.height == 1)
    );

    let token = CancellationToken::new();
    token.cancel();
    let pose = ScenePose::from_rest(&scene).unwrap();
    for result in [
        render_scene_preview(&scene, &config, Some(&token)),
        render_pose_preview(&scene, &pose, &config, Some(&token)),
    ] {
        assert!(matches!(result, Err(PreviewError::Cancelled)));
    }
}

#[test]
fn cyclic_ancestry_returns_an_evaluation_error() {
    let (mut scene, instance) = placed(box_primitive(false), AuthoredTransform::default());
    let owner = scene[instance].node;
    scene[owner].parent = Some(owner);
    let config = bare(PreviewView::Front);
    let pose = ScenePose::from_rest(&scene).unwrap();
    for result in [
        render_scene_preview(&scene, &config, None),
        render_pose_preview(&scene, &pose, &config, None),
    ] {
        assert!(matches!(
            result,
            Err(PreviewError::Eval(EvalError::InvalidData(_)))
        ));
    }
}

#[test]
fn thin_shell_keeps_the_nearer_face() {
    for inverted in [false, true] {
        let (scene, _) = placed(
            box_primitive(inverted),
            transform([0.0; 3], [1.0, 1.0, 1e-12]),
        );
        let coverage = render(&scene, bare(PreviewView::Front)).report.coverage;
        assert!(coverage.covered_pixel_count > 6000);
        let expected = usize::from(inverted) * coverage.covered_pixel_count;
        assert_eq!(coverage.backfacing_pixel_count, expected);
    }
}

#[test]
fn mixed_skin_reflections_are_resolved_per_face() {
    let points = [[1.0_f32, -1.0, 0.0], [3.0, -1.0, 0.0], [2.0, 1.0, 0.0]];
    let mut primitive = Primitive::new(TopologyKind::Triangles, points.repeat(2).into());
    primitive.influences = Some(InfluenceRows::new(
        vec![0, 1, 2, 3, 3, 3, 3],
        vec![0; 3],
        vec![1.0; 3],
    ));
    let (mut scene, instance) = placed(primitive, AuthoredTransform::default());
    let mut joint = Node::new();
    joint.transform = transform([0.0; 3], [-1.0, 1.0, 1.0]);
    let joint = scene.add_root_node(joint);
    scene[instance].skin = Some(scene.add_skin(Skin::new(vec![joint], vec![Mat4::IDENTITY])));
    let coverage = render(&scene, bare(PreviewView::Front)).report.coverage;
    assert_eq!(coverage.reflected_faces, 1);
    assert_eq!(coverage.rendered_triangles, 2);
    assert!(coverage.covered_pixel_count > 900);
    assert_eq!(coverage.backfacing_pixel_count, 0);
}

#[test]
fn ground_grid_uses_world_height_and_respects_geometry_depth() {
    let config = bare(PreviewView::Top);
    let (near, _) = placed(box_primitive(false), transform([0.0, 0.55, 0.0], [1.0; 3]));
    let base = render(&near, config);
    let grid = render(&near, config.with_show_grid(true));
    assert_ne!(base.image, grid.image);
    assert_eq!(pixel(&base, 56, 48), pixel(&grid, 56, 48));
    assert_eq!(base.report, grid.report);

    let (far, _) = placed(box_primitive(false), transform([0.0, 100.0, 0.0], [1.0; 3]));
    assert_eq!(
        render(&far, config),
        render(&far, config.with_show_grid(true))
    );
}

#[test]
fn meshlet_mode_colors_partitions_within_one_primitive() {
    let side = 12_u32;
    let positions = (0..side * side)
        .map(|index| [(index % side) as f32, (index / side) as f32, 0.0])
        .collect::<Vec<_>>();
    let indices = (0..side * (side - 1))
        .filter(|index| index % side != side - 1)
        .flat_map(|i| [i, i + 1, i + side, i + 1, i + side + 1, i + side])
        .collect();
    let mut primitive = Primitive::new(TopologyKind::Triangles, positions.into());
    primitive.indices = Some(indices);
    let (scene, _) = placed(primitive, AuthoredTransform::default());
    let output = render(
        &scene,
        bare(PreviewView::Front).with_mode(PreviewMode::Meshlets),
    );
    let colors = (14..98)
        .map(|x| pixel(&output, x, 48))
        .collect::<std::collections::BTreeSet<_>>();
    assert!(colors.len() >= 3);
    assert_eq!(output.report.coverage.rendered_triangles, 242);
    assert_eq!(output.report.coverage.backfacing_pixel_count, 0);
}
