use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    AttributeDomain, AuthoredTransform, Axis, CancellationToken, FrontFaceWinding, Handedness,
    InfluenceRows, LogicalMesh, Mat4, Material, MeshInstanceId, Node, PbrMetallicRoughness,
    Primitive, Quat, Scene, Skin, TopologyKind, TypedAttribute,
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
fn albedo_renders_distinct_materials_without_a_texture_map() {
    let mut scene = Scene::new();
    for (x, base_color) in [(-0.75, [1.0, 0.0, 0.0, 1.0]), (0.75, [0.0, 0.0, 1.0, 1.0])] {
        let mut primitive = box_primitive(false);
        primitive.material = Some(scene.add_material(Material::pbr_metallic_roughness(
            PbrMetallicRoughness {
                base_color,
                ..Default::default()
            },
        )));
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        let mut node = Node::new();
        node.transform = transform([x, 0.0, 0.0], [1.0; 3]);
        let node = scene.add_root_node(node);
        scene.add_mesh_instance(node, mesh).unwrap();
    }
    let output = render(
        &scene,
        bare(PreviewView::Front).with_mode(PreviewMode::Albedo),
    );
    let red = pixel(&output, 26, 48);
    let blue = pixel(&output, 86, 48);
    assert!(red[0] > 200 && red[1] == 0 && red[2] == 0, "{red:?}");
    assert!(blue[2] > 200 && blue[0] == 0 && blue[1] == 0, "{blue:?}");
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
            PreviewMode::Albedo,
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
fn signed_zero_depth_prefers_the_frontface_in_either_order() {
    let triangle = |z, reverse| {
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[-3.0_f32, -3.0, z], [-1.0, -3.0, z], [-2.0, -1.0, z]].into(),
        );
        if reverse {
            primitive.indices = Some(vec![0, 2, 1]);
        }
        primitive
    };
    let back = triangle(0.0, true);
    let front = triangle(-0.0, false);
    for [first, second] in [[&back, &front], [&front, &back]] {
        let mut scene = Scene::new();
        // Center at the origin so both zero signs survive recentering and projection.
        let bounds = Primitive::new(
            TopologyKind::Points,
            vec![[3.0_f32, 3.0, -1.0], [3.0, 3.0, 1.0]].into(),
        );
        scene.add_mesh(LogicalMesh::new(vec![
            first.clone(),
            second.clone(),
            bounds,
        ]));
        let coverage = render(&scene, bare(PreviewView::Front)).report.coverage;
        assert_eq!(coverage.rendered_triangles, 2);
        assert!(coverage.covered_pixel_count > 300);
        assert_eq!(coverage.backfacing_pixel_count, 0);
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

#[cfg(test)]
mod albedo {
    use super::*;
    use baozi_core::{
        AlphaMode, ColorChannel, ColorInterpretation, Image, ImageData, ImageId, LegacyMaterial,
        PbrSpecularGlossiness, Sampler, ShadingModel, TexcoordChannel, TexcoordValues, TexelFilter,
        Texture, TextureAddressMode, TextureBinding, TextureRole, UvOrigin, Vec2,
    };
    use baozi_eval::preview::{
        PreviewTexture, PreviewTextures, render_pose_preview_with_textures,
        render_scene_preview_with_textures,
    };

    fn config(view: PreviewView) -> PreviewConfig {
        bare(view).with_mode(PreviewMode::Albedo)
    }

    fn quad(z: f32) -> Primitive {
        let mut quad = Primitive::new(
            TopologyKind::Triangles,
            vec![
                [-1.0, -1.0, z],
                [1.0, -1.0, z],
                [1.0, 1.0, z],
                [-1.0, 1.0, z],
            ]
            .into(),
        );
        quad.indices = Some(vec![0, 1, 2, 0, 2, 3]);
        quad
    }

    fn checkerboard() -> (Scene, PreviewTextures, ImageId) {
        let mut scene = Scene::new();
        scene.space.uv_origin = Some(UvOrigin::TopLeft);
        let image = scene.add_image(Image::new(ImageData::External {
            uri: "checkerboard.png".into(),
            media_type: None,
        }));
        let mut sampler = Sampler::default();
        sampler.magnification = TexelFilter::Nearest;
        let mut texture = Texture::new(image);
        texture.sampler = Some(scene.add_sampler(sampler));
        let texture = scene.add_texture(texture);
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
        let mut binding = TextureBinding::new(TextureRole::Diffuse, texture);
        binding.uv_set = 1;
        material.bindings.push(binding);
        let mut front = quad(0.0);
        front.material = Some(scene.add_material(material));
        front.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0.0; 2]; 4]),
        ));
        front.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec3(vec![
                [0.0, 1.0, 7.0],
                [1.0, 1.0, 7.0],
                [1.0, 0.0, 7.0],
                [0.0, 1.0, 7.0],
                [1.0, 0.0, 7.0],
                [0.0, 0.0, 7.0],
            ]),
        ));
        scene.add_mesh(LogicalMesh::new(vec![front]));
        let mut textures = PreviewTextures::default();
        let pixels = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [255, 255, 0, 0],
        ];
        textures
            .images
            .insert(image, PreviewTexture::new(2, 2, pixels.concat()).unwrap());
        (scene, textures, image)
    }

    fn textured(scene: &Scene, textures: &PreviewTextures) -> PreviewOutput {
        render_scene_preview_with_textures(scene, &config(PreviewView::Front), textures, None)
            .unwrap()
    }

    fn quadrants(output: &PreviewOutput) -> [[bool; 3]; 4] {
        [(32, 24), (80, 24), (32, 72), (80, 72)].map(|(x, y)| {
            let p = pixel(output, x, y);
            std::array::from_fn(|i| p[i] > 200)
        })
    }

    const RED: [bool; 3] = [true, false, false];
    const GREEN: [bool; 3] = [false, true, false];
    const BLUE: [bool; 3] = [false, false, true];
    const YELLOW: [bool; 3] = [true, true, false];

    #[test]
    fn specular_glossiness_uses_its_diffuse_factor_binding_and_alpha() {
        let (mut scene, mut textures, diffuse) = checkerboard();
        textures.images.insert(
            diffuse,
            PreviewTexture::new(1, 1, vec![0, 0, 128, 192]).unwrap(),
        );
        let base = scene.add_image(scene[diffuse].clone());
        let base_texture = scene.add_texture(Texture::new(base));
        textures.images.insert(
            base,
            PreviewTexture::new(1, 1, vec![255, 0, 0, 255]).unwrap(),
        );
        let material = &mut scene.materials[0];
        material.shading_model = ShadingModel::PbrSpecularGlossiness;
        material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
            base_color: [1.0, 0.0, 0.0, 1.0],
            ..Default::default()
        });
        material.pbr_specular_glossiness = Some(PbrSpecularGlossiness {
            diffuse: [0.0, 0.0, 1.0, 0.75],
            ..Default::default()
        });
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, base_texture));
        material.alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
        let blue = textured(&scene, &textures);
        assert_eq!(pixel(&blue, 56, 48), &[0, 0, 118, 255]);
        assert_eq!(blue.report.coverage.textured_triangles, 2);
        assert_eq!(blue.report.coverage.fallback_texture_triangles, 0);

        scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.6 };
        assert_eq!(
            textured(&scene, &textures)
                .report
                .coverage
                .covered_pixel_count,
            0
        );

        scene.materials[0].shading_model = ShadingModel::PbrMetallicRoughness;
        assert_eq!(quadrants(&textured(&scene, &textures)), [RED; 4]);
    }

    #[test]
    fn legacy_uses_diffuse_and_opacity_with_base_color_fallbacks() {
        let (mut scene, textures, _) = checkerboard();
        let material = &mut scene.materials[0];
        material.shading_model = ShadingModel::LegacyPhong;
        material.legacy = Some(LegacyMaterial {
            diffuse: [0.0, 0.0, 1.0],
            opacity: 0.75,
            ..Default::default()
        });
        material.alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
        material.bindings.push(TextureBinding::new(
            TextureRole::BaseColor,
            material.bindings[0].texture,
        ));
        let blue = textured(&scene, &textures);
        assert_eq!(pixel(&blue, 32, 72), &[0, 0, 237, 255]);

        scene.materials[0].legacy.as_mut().unwrap().opacity = 0.25;
        assert_eq!(
            textured(&scene, &textures)
                .report
                .coverage
                .covered_pixel_count,
            0
        );

        scene.materials[0].legacy = None;
        scene.materials[0].bindings.remove(0);
        assert_eq!(quadrants(&textured(&scene, &textures)), [RED; 4]);
    }

    #[test]
    fn triangles_use_their_own_face_colors() {
        let mut scene = Scene::new();
        let mut front = quad(0.0);
        front.material = Some(scene.add_material(Material::pbr_metallic_roughness(
            PbrMetallicRoughness::default(),
        )));
        front.colors.push(ColorChannel::new(
            AttributeDomain::Face,
            ColorInterpretation::LinearColor,
            vec![[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]],
        ));
        scene.add_mesh(LogicalMesh::new(vec![front]));
        let output = render(&scene, config(PreviewView::Front));
        assert_eq!(pixel(&output, 80, 72), &[237, 0, 0, 255]);
        assert_eq!(pixel(&output, 32, 24), &[0, 0, 237, 255]);
    }

    #[test]
    fn face_uvs_follow_logical_faces_through_triangulation() {
        for topology in [TopologyKind::Triangles, TopologyKind::Polygons] {
            let (mut scene, textures, _) = checkerboard();
            let mut surface = Primitive::new(
                topology,
                vec![
                    [-1.0_f32, -1.0, 0.0],
                    [0.0, -1.0, 0.0],
                    [1.0, -1.0, 0.0],
                    [-1.0, 1.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [1.0, 1.0, 0.0],
                ]
                .into(),
            );
            let left = [0.25, 0.25];
            let right = [0.75, 0.25];
            let uvs = if topology == TopologyKind::Polygons {
                surface.polygon_face_sizes = Some(vec![4, 4]);
                surface.indices = Some(vec![0, 1, 4, 3, 1, 2, 5, 4]);
                vec![left, right]
            } else {
                surface.indices = Some(vec![0, 1, 4, 0, 4, 3, 1, 2, 5, 1, 5, 4]);
                vec![left, left, right, right]
            };
            surface.texcoords.push(TexcoordChannel::new(
                AttributeDomain::Face,
                TexcoordValues::Vec2(uvs),
            ));
            surface.material = scene.meshes[0].primitives[0].material;
            scene.meshes[0].primitives[0] = surface;
            scene.materials[0].bindings[0].uv_set = 0;
            let output = textured(&scene, &textures);
            assert_eq!(output.report.coverage.textured_triangles, 4, "{topology:?}");
            assert_eq!(
                output.report.coverage.fallback_texture_triangles, 0,
                "{topology:?}"
            );
            for y in [24, 72] {
                assert_eq!(pixel(&output, 32, y), &[237, 0, 0, 255]);
                assert_eq!(pixel(&output, 80, y), &[0, 237, 0, 255]);
            }
        }
    }

    #[test]
    fn texture_strength_scales_linear_rgb_and_preserves_mask_alpha() {
        let (mut scene, mut textures, image) = checkerboard();
        textures.images.insert(
            image,
            PreviewTexture::new(1, 1, vec![128, 128, 128, 160]).unwrap(),
        );
        scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
        for (strength, gray) in [(0.0, 0), (0.5, 85), (1.0, 118)] {
            scene.materials[0].bindings[0].strength = strength;
            let output = textured(&scene, &textures);
            assert_eq!(pixel(&output, 56, 48), &[gray, gray, gray, 255]);
            assert_eq!(output.report.coverage.textured_triangles, 2);
        }
    }

    fn sample_at(scene: &mut Scene, textures: &PreviewTextures, uv: [f32; 2]) -> PreviewOutput {
        scene.materials[0].bindings[0].transform.offset = Vec2::from_array(uv);
        textured(scene, textures)
    }

    #[test]
    fn decal_disables_sampling_outside_the_transformed_uv_interval() {
        let (mut scene, textures, _) = checkerboard();
        scene.samplers[0].address_u = TextureAddressMode::Decal;
        scene.samplers[0].address_v = TextureAddressMode::Decal;
        scene.materials[0].bindings[0].uv_set = 0;
        scene.materials[0].bindings[0].strength = 0.5;
        scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
        let material = render(&scene, config(PreviewView::Front));
        for uv in [[-0.1, 0.25], [1.1, 0.25], [0.25, -0.1], [0.25, 1.1]] {
            let output = sample_at(&mut scene, &textures, uv);
            assert_eq!(pixel(&output, 56, 48), pixel(&material, 56, 48), "{uv:?}");
            assert_eq!(output.report.coverage.textured_triangles, 0);
        }
        scene.samplers[0].magnification = TexelFilter::Linear;
        let edge = sample_at(&mut scene, &textures, [0.0, 0.25]);
        assert_eq!(pixel(&edge, 56, 48), &[174, 0, 0, 255]);
    }

    #[test]
    fn clamp_to_border_uses_transparent_black_for_outside_texels() {
        let (mut scene, mut textures, image) = checkerboard();
        textures.images.insert(
            image,
            PreviewTexture::new(1, 1, vec![255, 0, 0, 255]).unwrap(),
        );
        scene.samplers[0].address_u = TextureAddressMode::ClampToBorder;
        scene.samplers[0].address_v = TextureAddressMode::ClampToBorder;
        scene.materials[0].bindings[0].uv_set = 0;
        for uv in [[-0.25, 0.5], [1.25, 0.5], [0.5, -0.25], [0.5, 1.25]] {
            let output = sample_at(&mut scene, &textures, uv);
            assert_eq!(pixel(&output, 56, 48), &[0, 0, 0, 255], "{uv:?}");
        }
        scene.samplers[0].magnification = TexelFilter::Linear;
        for (uv, red) in [([0.0, 0.5], 174), ([-0.25, 0.5], 127), ([1.0, 1.0], 127)] {
            let output = sample_at(&mut scene, &textures, uv);
            assert_eq!(pixel(&output, 56, 48), &[red, 0, 0, 255], "{uv:?}");
        }
        scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.3 };
        let corner = sample_at(&mut scene, &textures, [0.0, 0.0]);
        assert_eq!(corner.report.coverage.covered_pixel_count, 0);
        let edge = sample_at(&mut scene, &textures, [0.0, 0.5]);
        assert!(edge.report.coverage.covered_pixel_count > 0);
    }

    #[test]
    fn checkerboard_respects_uv_origin_transform_and_addressing() {
        let (mut scene, textures, _) = checkerboard();
        let top = textured(&scene, &textures);
        assert_eq!(quadrants(&top), [RED, GREEN, BLUE, YELLOW]);
        assert_eq!(top.report.coverage.textured_triangles, 2);
        assert_eq!(top.report.coverage.fallback_texture_triangles, 0);
        let pose = ScenePose::from_rest(&scene).unwrap();
        assert_eq!(
            top,
            render_pose_preview_with_textures(
                &scene,
                &pose,
                &config(PreviewView::Front),
                &textures,
                None
            )
            .unwrap()
        );

        scene.space.uv_origin = Some(UvOrigin::BottomLeft);
        assert_eq!(
            quadrants(&textured(&scene, &textures)),
            [BLUE, YELLOW, RED, GREEN]
        );
        scene.space.uv_origin = Some(UvOrigin::TopLeft);

        let transform = &mut scene.materials[0].bindings[0].transform;
        transform.offset = Vec2::new(1.0, 0.0);
        transform.scale = Vec2::new(0.5, 1.0);
        assert_eq!(
            quadrants(&textured(&scene, &textures)),
            [RED, RED, BLUE, BLUE]
        );
        scene.samplers[0].address_u = TextureAddressMode::ClampToEdge;
        assert_eq!(
            quadrants(&textured(&scene, &textures)),
            [GREEN, GREEN, YELLOW, YELLOW]
        );
        scene.samplers[0].address_u = TextureAddressMode::MirroredRepeat;
        scene.materials[0].bindings[0].transform.scale = Vec2::ONE;
        assert_eq!(
            quadrants(&textured(&scene, &textures)),
            [GREEN, RED, YELLOW, BLUE]
        );

        let transform = &mut scene.materials[0].bindings[0].transform;
        transform.offset = Vec2::ZERO;
        transform.pivot = Vec2::new(0.5, 0.5);
        transform.rotation = std::f32::consts::FRAC_PI_2;
        assert_eq!(
            quadrants(&textured(&scene, &textures)),
            [GREEN, YELLOW, RED, BLUE]
        );
    }

    #[test]
    fn masked_texels_leave_background_and_allow_later_geometry_through() {
        let (mut scene, textures, _) = checkerboard();
        let opaque = textured(&scene, &textures);
        scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
        let masked = textured(&scene, &textures);
        let empty = render(&Scene::new(), config(PreviewView::Front));
        assert_eq!(pixel(&masked, 80, 72), pixel(&empty, 80, 72));
        assert_eq!(pixel(&masked, 32, 24), pixel(&opaque, 32, 24));
        assert!(
            masked.report.coverage.covered_pixel_count < opaque.report.coverage.covered_pixel_count
        );
        assert_eq!(masked.report.coverage.textured_triangles, 2);

        let mut behind = quad(-0.5);
        behind.material = Some(scene.add_material(Material::pbr_metallic_roughness(
            PbrMetallicRoughness {
                base_color: [1.0, 0.0, 1.0, 1.0],
                ..Default::default()
            },
        )));
        scene.meshes[0].primitives.push(behind);
        let layered = textured(&scene, &textures);
        assert_eq!(quadrants(&layered), [RED, GREEN, BLUE, [true, false, true]]);
        assert_eq!(
            layered.report.coverage.covered_pixel_count,
            opaque.report.coverage.covered_pixel_count
        );
    }

    #[test]
    fn unavailable_images_and_missing_uvs_fall_back_to_material_color() {
        let (mut scene, mut textures, image) = checkerboard();
        let missing = render(&scene, config(PreviewView::Front));
        assert_eq!(missing.report.coverage.fallback_texture_triangles, 2);
        assert_eq!(missing.report.coverage.textured_triangles, 0);
        assert!(missing.report.coverage.covered_pixel_count > 0);
        assert_eq!(quadrants(&missing), [[true; 3]; 4]);
        textures.unsupported_images.insert(image);
        assert_eq!(missing, textured(&scene, &textures));
        textures.unsupported_images.remove(&image);
        scene.meshes[0].primitives[0].texcoords.pop();
        assert_eq!(missing, textured(&scene, &textures));
    }

    #[test]
    fn corner_color_and_texture_transfer_multiply_in_linear_space() {
        let (mut scene, mut textures, image) = checkerboard();
        textures.images.insert(
            image,
            PreviewTexture::new(1, 1, vec![128, 128, 128, 255]).unwrap(),
        );
        scene.materials[0]
            .pbr_metallic_roughness
            .as_mut()
            .unwrap()
            .base_color = [1.0, 0.5, 1.0, 1.0];
        scene.meshes[0].primitives[0].colors.push(ColorChannel::new(
            AttributeDomain::Corner,
            ColorInterpretation::LinearColor,
            vec![[0.5, 1.5, f32::NAN, 1.0]; 6],
        ));
        let srgb = textured(&scene, &textures);
        let p = pixel(&srgb, 56, 48);
        assert!(
            (75..95).contains(&p[0]) && p[0] == p[1] && p[2] == 0,
            "{p:?}"
        );
        scene.materials[0].bindings[0].color_interpretation = ColorInterpretation::LinearColor;
        let linear = textured(&scene, &textures);
        let p = pixel(&linear, 56, 48);
        assert!(
            (115..135).contains(&p[0]) && p[0] == p[1] && p[2] == 0,
            "{p:?}"
        );
    }

    #[test]
    fn double_sided_backfaces_keep_their_color_and_diagnostic_count() {
        let mut scene = Scene::new();
        let mut front = quad(0.0);
        front.material = Some(scene.add_material(Material::pbr_metallic_roughness(
            PbrMetallicRoughness {
                base_color: [0.0, 0.0, 1.0, 1.0],
                ..Default::default()
            },
        )));
        scene.add_mesh(LogicalMesh::new(vec![front]));
        let config = config(PreviewView::Back);
        let highlighted = render(&scene, config);
        let crimson = pixel(&highlighted, 56, 48);
        assert!(crimson[0] > crimson[2] && crimson[0] > 130, "{crimson:?}");
        assert!(highlighted.report.coverage.backfacing_pixel_count > 0);
        let plain = render(&scene, config.with_highlight_backfaces(false));
        scene.materials[0].double_sided = true;
        let double_sided = render(&scene, config);
        assert_eq!(plain, double_sided);
        assert_eq!(quadrants(&double_sided), [BLUE; 4]);
        assert_eq!(highlighted.report.coverage, double_sided.report.coverage);
    }

    #[test]
    fn albedo_geometry_is_charged_and_texture_dimensions_are_validated() {
        let (scene, textures, _) = checkerboard();
        let config = config(PreviewView::Front);
        let clay = config.with_mode(PreviewMode::Clay).with_budget(
            config
                .budget
                .with_max_memory_bytes(config.width as usize * config.height as usize * 8),
        );
        let PreviewError::BudgetExceeded { requested, .. } =
            render_scene_preview(&scene, &clay, None).unwrap_err()
        else {
            panic!("expected a clay memory budget error");
        };
        let budget = config.budget.with_max_memory_bytes(requested);
        render(&scene, clay.with_budget(budget));
        assert!(matches!(
            render_scene_preview_with_textures(&scene, &config.with_budget(budget), &textures, None),
            Err(PreviewError::BudgetExceeded { resource: "memory_bytes", requested, limit }) if requested > limit
        ));
        for (width, height, pixels) in [
            (0, 1, vec![]),
            (1, 1, vec![0; 3]),
            (u32::MAX, u32::MAX, vec![]),
        ] {
            assert!(matches!(
                PreviewTexture::new(width, height, pixels),
                Err(PreviewError::InvalidTexture)
            ));
        }
    }
}
