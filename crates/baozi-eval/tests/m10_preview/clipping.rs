use baozi_core::{
    AttributeDomain, Axis, ColorChannel, ColorInterpretation, Image, ImageData, LogicalMesh,
    Material, PbrMetallicRoughness, Primitive, Scene, TangentAttribute, TangentBasis,
    TexcoordChannel, TexcoordValues, Texture, TextureBinding, TextureRole, TopologyKind,
    TypedAttribute, UvOrigin,
};
use baozi_eval::ScenePose;
use baozi_eval::preview::{
    PreviewBudget, PreviewClipPlane, PreviewConfig, PreviewError, PreviewInspection, PreviewMode,
    PreviewTexture, PreviewTextures, PreviewView, SectionPlane,
    render_pose_preview_with_inspection, render_pose_preview_with_textures, render_scene_preview,
    render_scene_preview_with_inspection, render_scene_preview_with_textures,
};

use crate::{bare, cuboid, inspect, named, part, pixel, quad, translation};

fn cut(normal: [f64; 3], offset_m: f64) -> PreviewInspection {
    PreviewInspection::default().with_clip_plane(PreviewClipPlane::new(normal, offset_m).unwrap())
}

#[test]
fn section_opens_a_hollow_box_and_preserves_interior_facing() {
    let mut scene = Scene::new();
    let outer = cuboid([-1.0; 3], [1.0; 3]);
    let mut inner = cuboid([-0.82; 3], [0.82; 3]);
    for triangle in inner.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
        triangle.swap(1, 2);
    }
    scene.add_mesh(LogicalMesh::new(vec![outer, inner]));
    let config = bare(PreviewView::orbit_deg(28.0, 16.0).unwrap());
    let full = render_scene_preview(&scene, &config, None).unwrap();
    let options = cut([0.0, 0.0, 20.0], 0.0);
    let clipped = inspect(&scene, config, &options);
    let untinted = inspect(&scene, config.with_highlight_backfaces(false), &options);
    let coverage = &clipped.report.coverage;
    assert_ne!(full.image, clipped.image);
    assert_ne!(clipped.image, untinted.image);
    assert_eq!(full.report.coverage.backfacing_pixel_count, 0);
    assert!(coverage.backfacing_pixel_count > 50 && coverage.covered_pixel_count > 3000);
    assert_eq!(coverage.rendered_triangles, 28);
    assert_eq!(coverage.bounds_min, full.report.coverage.bounds_min);
    assert_eq!(coverage.bounds_max, full.report.coverage.bounds_max);
}

#[test]
fn capped_section_hatches_the_walls_and_leaves_the_nested_cavity_open() {
    let mut scene = Scene::new();
    let outer = cuboid([-1.0; 3], [1.0; 3]);
    let mut inner = cuboid([-0.4; 3], [0.4; 3]);
    for triangle in inner.indices.as_mut().unwrap().as_chunks_mut::<3>().0 {
        triangle.swap(1, 2);
    }
    scene.add_mesh(LogicalMesh::new(vec![outer, inner]));
    let section = PreviewInspection::default().with_section_plane(SectionPlane {
        axis: Axis::PosZ,
        coord: 0.0,
        keep_positive: false,
    });
    let config = bare(PreviewView::Front);
    for mode in [PreviewMode::Clay, PreviewMode::Shaded] {
        let config = config.with_mode(mode);
        let clipped = inspect(&scene, config, &cut([0.0, 0.0, 1.0], 0.0));
        let capped = inspect(&scene, config, &section);
        assert!(capped.report.coverage.section_cap_pixels > 8000);
        assert_eq!(pixel(&clipped.image, 80, 64), pixel(&capped.image, 80, 64));
        assert_eq!(pixel(&capped.image, 124, 64), [243, 213, 158, 255]);
        assert_eq!(pixel(&capped.image, 128, 64), [117, 102, 76, 255]);
    }

    scene.meshes[0].primitives[0]
        .indices
        .as_mut()
        .unwrap()
        .truncate(33);
    let open = inspect(&scene, config, &section);
    assert_eq!(open.report.coverage.section_cap_pixels, 0);
}

fn textured_triangle() -> (Scene, PreviewTextures) {
    let mut scene = Scene::new();
    scene.space.uv_origin = Some(UvOrigin::TopLeft);
    let mut textures = PreviewTextures::default();
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        metallic: 0.1,
        roughness: 0.5,
        ..Default::default()
    });
    for (role, width, height, data) in [
        (
            TextureRole::BaseColor,
            4,
            4,
            (0..16)
                .flat_map(|i| [65 + i * 11, 210 - i * 9, 35 + i * 13, 255])
                .collect(),
        ),
        (
            TextureRole::Normal,
            2,
            2,
            [
                156, 191, 214, 255, 188, 76, 225, 255, 76, 142, 230, 255, 127, 200, 220, 255,
            ]
            .to_vec(),
        ),
    ] {
        let image = scene.add_image(Image::new(ImageData::External {
            uri: "fixture.png".into(),
            media_type: None,
        }));
        let texture = scene.add_texture(Texture::new(image));
        textures
            .images
            .insert(image, PreviewTexture::new(width, height, data).unwrap());
        material.bindings.push(TextureBinding::new(role, texture));
    }
    let mut primitive = Primitive::new(
        TopologyKind::Triangles,
        vec![[-1.0_f64, -1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, 1.0, 0.0]].into(),
    );
    primitive.material = Some(scene.add_material(material));
    primitive.colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::LinearColor,
        vec![
            [1.0, 0.7, 0.4, 1.0],
            [0.3, 1.0, 0.5, 1.0],
            [0.7, 0.4, 1.0, 1.0],
        ],
    ));
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Corner,
        TexcoordValues::Vec2(vec![[0.04, 0.13], [0.92, 0.22], [0.18, 0.98]]),
    ));
    primitive.normals = Some(TypedAttribute::new(
        AttributeDomain::Vertex,
        vec![[0.0, 0.0, 1.0], [0.32, 0.53, 0.78], [-0.2, 0.4, 0.89]],
    ));
    primitive.tangents = Some(TangentAttribute::new(
        AttributeDomain::Vertex,
        vec![
            [1.0, 0.0, 0.0, 1.0],
            [0.78, 0.0, -0.32, 1.0],
            [0.89, 0.2, 0.2, 1.0],
        ],
        TangentBasis::MikkTSpace(0),
    ));
    part(&mut scene, named("sample"), None, primitive);
    (scene, textures)
}

#[test]
fn section_preserves_barycentric_uv_color_normal_and_tangent_at_the_cut() {
    let (scene, textures) = textured_triangle();
    let pose = ScenePose::from_rest(&scene).unwrap();
    let options = cut([1.0, 0.0, 0.0], 0.0);
    for (mode, tolerance) in [
        (PreviewMode::Albedo, 1),
        (PreviewMode::Shaded, 1),
        (PreviewMode::Normals, 1),
    ] {
        let config = bare(PreviewView::Front).with_mode(mode);
        let full = render_scene_preview_with_textures(&scene, &config, &textures, None).unwrap();
        let legacy_pose =
            render_pose_preview_with_textures(&scene, &pose, &config, &textures, None).unwrap();
        let defaults = PreviewInspection::default();
        assert_eq!(
            full,
            render_scene_preview_with_inspection(&scene, &config, &textures, &defaults, None)
                .unwrap()
        );
        assert_eq!(
            legacy_pose,
            render_pose_preview_with_inspection(&scene, &pose, &config, &textures, &defaults, None)
                .unwrap()
        );
        let rest = render_scene_preview_with_inspection(&scene, &config, &textures, &options, None)
            .unwrap();
        let clipped =
            render_pose_preview_with_inspection(&scene, &pose, &config, &textures, &options, None)
                .unwrap();
        assert_eq!(rest, clipped);
        assert_eq!(clipped.report.coverage.rendered_triangles, 2);
        if mode != PreviewMode::Normals {
            assert_eq!(clipped.report.coverage.textured_triangles, 2);
        }
        assert_eq!(clipped.report.coverage.fallback_tangent_triangles, 0);
        for y in 75..114 {
            for x in 38..80 {
                let mut old = pixel(&full.image, x, y);
                if mode == PreviewMode::Albedo && x == 79 {
                    // Albedo adds its standard outline to the new silhouette.
                    for (channel, ink) in old.iter_mut().zip([15.0, 19.0, 27.0]) {
                        *channel = (0.79 * f32::from(*channel) + 0.21 * ink).round() as u8;
                    }
                }
                let new = pixel(&clipped.image, x, y);
                assert!(
                    old.into_iter()
                        .zip(new)
                        .all(|(a, b)| a.abs_diff(b) <= tolerance),
                    "{mode:?} at {x},{y}: {old:?} vs {new:?}"
                );
            }
        }
        let background = pixel(&clipped.image, 0, 92);
        assert_ne!(pixel(&full.image, 85, 92), background);
        assert_eq!(pixel(&clipped.image, 85, 92), background);
    }
}

#[test]
fn section_handles_zero_through_three_inside_vertices_and_plane_validation() {
    let (scene, _) = textured_triangle();
    let config = bare(PreviewView::Front);
    for (normal, offset, count) in [
        ([1.0, 0.0, 0.0], -1.5, 0),
        ([1.0, 0.0, 0.0], -1.0, 0), // An edge on the plane has no area.
        ([-1.0, 0.0, 0.0], 0.0, 1),
        ([1.0, 0.0, 0.0], 0.0, 2),
        ([1.0, 0.0, 0.0], 1.0, 1),
        ([f64::MAX, 0.0, 0.0], 0.0, 2),
        ([f64::from_bits(1), 0.0, 0.0], 0.0, 2),
    ] {
        let output = inspect(&scene, config, &cut(normal, offset));
        assert_eq!(
            output.report.coverage.rendered_triangles, count,
            "normal={normal:?} offset={offset}"
        );
        assert_eq!(output.report.coverage.covered_pixel_count == 0, count == 0);
    }
    for (normal, offset_m) in [
        ([0.0; 3], 0.0),
        ([f64::NAN, 0.0, 1.0], 0.0),
        ([1.0, 0.0, 0.0], f64::INFINITY),
    ] {
        assert!(matches!(
            PreviewClipPlane::new(normal, offset_m),
            Err(PreviewError::InvalidConfig(_))
        ));
        let options =
            PreviewInspection::default().with_clip_plane(PreviewClipPlane { normal, offset_m });
        assert!(matches!(
            render_scene_preview_with_inspection(
                &scene,
                &config,
                &PreviewTextures::default(),
                &options,
                None
            ),
            Err(PreviewError::InvalidConfig(_))
        ));
    }
}

#[test]
fn metric_section_uses_wide_world_coordinates_independently_of_focus() {
    let mut scene = Scene::new();
    scene.space.unit_scale_to_meters = Some(0.01);
    let mut root = named("root");
    root.transform = translation(1.0e9, 0.0, 0.0);
    let root = scene.add_root_node(root);
    let mut left = named("left");
    left.transform = translation(-0.25, 0.0, 0.0);
    part(&mut scene, left, Some(root), cuboid([-0.1; 3], [0.1; 3]));
    let mut right = named("right");
    right.transform = translation(0.75, 0.0, 0.0);
    part(&mut scene, right, Some(root), cuboid([-0.1; 3], [0.1; 3]));
    let config = bare(PreviewView::Front);
    let options = cut([10.0, 0.0, 0.0], 1.0e7 + 0.0025);
    let full = inspect(&scene, config, &options);
    let left = inspect(
        &scene,
        config,
        &options.clone().with_focus_part("root/left"),
    );
    let right = inspect(&scene, config, &options.with_focus_part("root/right"));
    for output in [&full, &left, &right] {
        assert_eq!(output.report.coverage.rendered_triangles, 12);
        assert_eq!(
            output.report.coverage.bounds_min,
            full.report.coverage.bounds_min
        );
        assert_eq!(
            output.report.coverage.bounds_max,
            full.report.coverage.bounds_max
        );
    }
    assert_eq!(right.report.coverage.covered_pixel_count, 0);
    assert!(
        left.report.coverage.covered_pixel_count > 5 * full.report.coverage.covered_pixel_count
    );
    assert_eq!(left.report.coverage.recenter_offset_world[0], 1.0e9 - 0.25);
}

#[test]
fn section_expansion_is_prebilled_only_when_enabled() {
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(vec![quad([-1.0; 2], [1.0; 2], 0.0)]));
    let config = bare(PreviewView::Front);
    let budget = PreviewBudget::default();
    let tight = config.with_budget(budget.with_max_triangles(2).with_max_vertices(4));
    render_scene_preview(&scene, &tight, None).unwrap();
    let options = cut([1.0, 0.0, 0.0], 1.0);
    let render = |config: PreviewConfig| {
        render_scene_preview_with_inspection(
            &scene,
            &config,
            &PreviewTextures::default(),
            &options,
            None,
        )
    };
    for (limits, expected) in [
        (
            budget.with_max_triangles(3).with_max_vertices(12),
            ("triangles", 4, 3),
        ),
        (
            budget.with_max_triangles(4).with_max_vertices(11),
            ("vertices", 12, 11),
        ),
    ] {
        let error = render(config.with_budget(limits)).unwrap_err();
        assert!(
            matches!(error, PreviewError::BudgetExceeded { resource, requested, limit } if (resource, requested, limit) == expected),
            "{error}"
        );
    }
    let exact = config.with_budget(budget.with_max_triangles(4).with_max_vertices(12));
    assert_eq!(render(exact).unwrap().report.coverage.rendered_triangles, 2);
}

#[test]
fn indexed_section_budgets_input_positions_and_output_corners_separately() {
    let mut positions = vec![[0.0_f64; 3]; 100];
    positions[..3].copy_from_slice(&[[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, 1.0, 0.0]]);
    let mut triangle = Primitive::new(TopologyKind::Triangles, positions.into());
    triangle.indices = Some(vec![0, 1, 2]);
    let mut scene = Scene::new();
    part(&mut scene, named("triangle"), None, triangle);

    let options = cut([1.0, 0.0, 0.0], 0.0);
    let config = bare(PreviewView::Front);
    let budget = PreviewBudget::default().with_max_triangles(2);
    let output = inspect(
        &scene,
        config.with_budget(budget.with_max_vertices(110)),
        &options,
    );
    assert_eq!(output.report.coverage.rendered_triangles, 2);

    let error = render_scene_preview_with_inspection(
        &scene,
        &config.with_budget(budget.with_max_vertices(99)),
        &PreviewTextures::default(),
        &options,
        None,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        PreviewError::BudgetExceeded {
            resource: "vertices",
            requested: 100,
            limit: 99,
        }
    ));
}
