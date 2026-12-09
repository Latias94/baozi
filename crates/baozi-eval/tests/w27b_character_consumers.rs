//! Preview and contact regressions for the lowered character geometry.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::f32::consts::FRAC_1_SQRT_2;

use baozi_core::{
    AnimationChannel, AnimationClip, AnimationClipId, AnimationInterpolation, AnimationTarget,
    AnimationValues, AttributeDomain, AuthoredTransform, InfluenceRows, LogicalMesh,
    MeshInstanceId, Node, Primitive, Quat, Scene, SceneSpace, Skin, TopologyKind, TypedAttribute,
    Vec3,
};
use baozi_eval::preview::{
    PreviewConfig, PreviewImage, PreviewMode, PreviewOutput, PreviewView, ShadingStyle,
    render_pose_preview,
};
use baozi_eval::{
    ContactAuditConfig, ContactAuditReport, EvaluatedPrimitive, SceneEvaluator, ScenePose,
    analyze_pose_contacts, analyze_scene_contacts,
};

// Captured from the character language recipe in w27b_external_character_oracle.rs.
// The columns are bind position, projected normal, and arm weights (bone_heat for
// the lining and transfer for the tunic). Rows were rounded and coincident UV seams welded.
#[rustfmt::skip]
const VERTICES: [([f64; 3], [f32; 3], [f32; 2]); 34] = [
    ([0.3858667, -0.432, 0.0], [0.8160124, -0.5780343, 0.0], [0.2577488, 0.2005596]),
    ([0.175, -0.6, 0.1833333], [0.3146992, -0.7598699, 0.5688251], [0.1497256, 0.1857129]),
    ([0.175, -0.6, -0.1833333], [0.3146992, -0.7598699, -0.5688251], [0.1497256, 0.1582701]),
    ([0.0, -0.72, 0.0], [-0.0712236, -0.9974604, 0.0], [0.1197805, 0.1645686]),
    ([0.0111111, -0.4533333, 0.2640741], [-0.0409418, -0.5733751, 0.8182694], [0.1654005, 0.2491052]),
    ([-0.165, -0.6, 0.1833333], [-0.4072255, -0.7311594, 0.5473329], [0.1497256, 0.1785172]),
    ([-0.3618667, -0.432, 0.0], [-0.8410134, -0.5410143, 0.0], [0.2577488, 0.1974179]),
    ([-0.165, -0.6, -0.1833333], [-0.4072255, -0.7311594, -0.5473329], [0.1497256, 0.157293]),
    ([0.0111111, -0.4533333, -0.2640741], [-0.0409418, -0.5733751, -0.8182694], [0.1654005, 0.1824126]),
    ([0.3918519, 0.4533333, 0.0], [0.807283, 0.5901645, 0.0], [0.7499004, 0.6392145]),
    ([0.3008333, 0.6, -0.16], [0.5435717, 0.7026942, -0.4590758], [0.7667814, 0.6812047]),
    ([0.3008333, 0.6, 0.16], [0.5435717, 0.7026942, 0.4590758], [0.7667814, 0.6345749]),
    ([0.06, 0.72, 0.0], [0.0712236, 0.9974604, 0.0], [0.7623251, 0.6345749]),
    ([0.048, 0.432, -0.3422667], [0.032685, 0.4577409, -0.8884847], [0.6345749, 0.6345749]),
    ([-0.1908333, 0.6, -0.16], [-0.4669424, 0.7403044, -0.4836468], [0.7667814, 0.670231]),
    ([-0.2940741, 0.4533333, 0.0], [-0.7746827, 0.6323502, 0.0], [0.7499004, 0.6387989]),
    ([-0.1908333, 0.6, 0.16], [-0.4669424, 0.7403044, 0.4836468], [0.7667814, 0.6345749]),
    ([0.048, 0.432, 0.3422667], [0.032685, 0.4577409, 0.8884847], [0.6345749, 0.6345749]),
    ([0.19, -0.24, -0.3033333], [0.3312856, -0.2899708, -0.8978679], [0.2056982, 0.2256767]),
    ([0.2933333, 0.0, -0.2358333], [0.6155568, 0.0, -0.7880926], [0.3797586, 0.3572543]),
    ([0.025, -0.12, -0.3791667], [-0.0091478, -0.128112, -0.9917175], [0.2815556, 0.2815556]),
    ([0.5016667, 0.12, 0.0], [0.9891589, 0.1468495, 0.0], [0.5916257, 0.4441253]),
    ([0.4133333, 0.24, -0.16], [0.8193644, 0.2993451, -0.4889115], [0.6871069, 0.5740901]),
    ([-0.15, -0.24, -0.3033333], [-0.3673798, -0.2858343, -0.8850598], [0.2056982, 0.2256835]),
    ([-0.2333333, 0.0, -0.2358333], [-0.6155568, 0.0, -0.7880926], [0.3797586, 0.3464703]),
    ([-0.4316667, 0.12, 0.0], [-0.9886921, 0.1499596, 0.0], [0.5916257, 0.4244743]),
    ([-0.3333333, 0.24, -0.16], [-0.8045458, 0.310111, -0.5064951], [0.6871069, 0.5460512]),
    ([-0.15, -0.24, 0.3033333], [-0.3673798, -0.2858343, 0.8850598], [0.2056982, 0.2815556]),
    ([-0.2333333, 0.0, 0.2358333], [-0.6155568, 0.0, 0.7880926], [0.3797586, 0.3132276]),
    ([0.025, -0.12, 0.3791667], [-0.0091478, -0.128112, 0.9917175], [0.2815556, 0.2815556]),
    ([-0.3333333, 0.24, 0.16], [-0.8045458, 0.310111, 0.5064951], [0.6871069, 0.4948598]),
    ([0.19, -0.24, 0.3033333], [0.3312856, -0.2899708, 0.8978679], [0.2056982, 0.2815556]),
    ([0.2933333, 0.0, 0.2358333], [0.6155568, 0.0, 0.7880926], [0.3797586, 0.3296365]),
    ([0.4133333, 0.24, 0.16], [0.8193644, 0.2993451, 0.4889115], [0.6871069, 0.5175671]),
];

const INDICES: [u32; 192] = [
    0, 1, 2, 1, 3, 2, 4, 5, 1, 5, 3, 1, 6, 7, 5, 7, 3, 5, 8, 2, 7, 2, 3, 7, 9, 10, 11, 10, 12, 11,
    13, 14, 12, 13, 12, 10, 15, 16, 14, 16, 12, 14, 17, 11, 12, 17, 12, 16, 0, 2, 18, 0, 18, 19, 8,
    20, 18, 8, 18, 2, 13, 19, 20, 19, 18, 20, 0, 19, 21, 19, 22, 21, 13, 10, 22, 13, 22, 19, 9, 21,
    22, 9, 22, 10, 8, 7, 23, 8, 23, 20, 6, 24, 23, 6, 23, 7, 13, 20, 24, 20, 23, 24, 6, 25, 24, 25,
    26, 24, 15, 14, 26, 15, 26, 25, 13, 24, 26, 13, 26, 14, 6, 5, 27, 6, 27, 28, 4, 29, 27, 4, 27,
    5, 17, 28, 29, 28, 27, 29, 6, 28, 25, 28, 30, 25, 17, 16, 30, 17, 30, 28, 15, 25, 30, 15, 30,
    16, 4, 1, 31, 4, 31, 29, 0, 32, 31, 0, 31, 1, 17, 29, 32, 29, 31, 32, 0, 21, 32, 21, 33, 32, 9,
    11, 33, 9, 33, 21, 17, 32, 33, 17, 33, 11,
];

fn translation(value: [f32; 3]) -> AuthoredTransform {
    AuthoredTransform::Trs {
        translation: value.into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

fn translated_node(name: &str, value: [f32; 3]) -> Node {
    let mut node = Node::new();
    node.name = Some(name.into());
    node.transform = translation(value);
    node
}

fn character() -> (Scene, [MeshInstanceId; 2]) {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    let spine = scene.add_root_node(translated_node("spine", [0.0, -0.5, -0.82]));
    let arm = scene
        .add_child_node(spine, translated_node("arm", [0.0, 0.5, 0.0]))
        .unwrap();
    let tip = scene
        .add_child_node(arm, translated_node("tip", [0.0, 0.5, 0.0]))
        .unwrap();
    let inverse_binds = [0.5, 0.0, -0.5].map(|y| translation([0.0, y, 0.82]).to_matrix());
    let skin = scene.add_skin(Skin::new(vec![spine, arm, tip], inverse_binds.to_vec()));
    let ids = [("lining", 0, 0.85, -0.82), ("tunic", 1, 1.0, 0.0)].map(
        |(name, weight_column, scale, depth)| {
            let positions = VERTICES
                .iter()
                .map(|&([x, y, z], _, _)| [x * scale, y * scale, z * scale + depth])
                .collect::<Vec<_>>();
            let mut draw = Primitive::new(TopologyKind::Triangles, positions.into());
            draw.indices = Some(INDICES.to_vec());
            draw.normals = Some(TypedAttribute::new(
                AttributeDomain::Vertex,
                VERTICES.iter().map(|&(_, normal, _)| normal).collect(),
            ));
            draw.influences = Some(InfluenceRows::new(
                (0..=VERTICES.len() as u32).map(|i| 2 * i).collect(),
                [0, 1].repeat(VERTICES.len()),
                VERTICES
                    .iter()
                    .flat_map(|&(_, _, weights)| {
                        let arm = weights[weight_column];
                        [1.0 - arm, arm]
                    })
                    .collect(),
            ));
            let mesh = scene.add_mesh(LogicalMesh::new(vec![draw]));
            let node = scene.add_root_node(translated_node(name, [0.0; 3]));
            let id = scene.add_mesh_instance(node, mesh).unwrap();
            scene[id].skin = Some(skin);
            id
        },
    );
    scene.animations.push(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeRotation(arm),
            AnimationInterpolation::Slerp,
            vec![0.0, 1.0],
            AnimationValues::Quat(vec![
                Quat::IDENTITY.to_array(),
                [0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2],
            ]),
        )],
    ));
    scene.validate().unwrap();
    (scene, ids)
}

fn pose(scene: &Scene, time: f64) -> ScenePose {
    let mut pose = ScenePose::from_rest(scene).unwrap();
    SceneEvaluator::new()
        .evaluate_clip(scene, AnimationClipId::new(0), time, &mut pose)
        .unwrap();
    pose
}

fn pixel(image: &PreviewImage, [x, y]: [usize; 2]) -> [u8; 4] {
    image.rgba.as_chunks::<4>().0[y * image.width as usize + x]
}

fn luminance([r, g, b, _]: [u8; 4]) -> f32 {
    (54.0 * f32::from(r) + 183.0 * f32::from(g) + 19.0 * f32::from(b)) / 256.0
}

fn luminance_span(image: &PreviewImage, mask: &PreviewImage, subject: [u8; 4]) -> f32 {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for (&pixel, &part) in image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(mask.rgba.as_chunks::<4>().0)
    {
        if part == subject {
            assert_eq!(pixel[3], 255);
            let value = luminance(pixel);
            assert!(value.is_finite());
            min = min.min(value);
            max = max.max(value);
        }
    }
    assert!(min.is_finite() && max.is_finite());
    max - min
}

#[track_caller]
fn assert_covered(output: &PreviewOutput, label: &str, time: f64) {
    let coverage = &output.report.coverage;
    assert_eq!(coverage.rendered_instances, 2, "{label} at {time}s");
    assert_eq!(coverage.rendered_triangles, 2 * INDICES.len() / 3);
    assert_eq!(coverage.backfacing_pixel_count, 0, "{label} at {time}s");
    assert_eq!(coverage.skipped_degenerate_triangles, 0);
    assert_eq!(coverage.skipped_polygon_faces, 0);
    assert!(coverage.covered_pixel_count > 10_000);
    assert_eq!(output.image.rgba.len(), 192 * 192 * 4);
}

#[test]
fn all_shaded_previews_preserve_coverage_and_toon_softens_edge_jumps() {
    let (scene, [_, tunic]) = character();
    let mut faceted = scene.clone();
    faceted.meshes[scene[tunic].mesh.index()].primitives[0].normals = None;
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(192)
        .with_height(192)
        .with_mode(PreviewMode::Shaded)
        .with_show_grid(false)
        .with_show_overlay(false);
    // Adjacent pixel centers on opposite sides of visible face edges in the front view.
    // The part-ID render checks that both sides still lie on the tunic in each pose.
    for (time, edges) in [
        (
            0.0,
            [
                ([96, 51], [97, 51]),
                ([65, 100], [66, 100]),
                ([113, 127], [114, 127]),
            ],
        ),
        (
            0.5,
            [
                ([81, 35], [82, 35]),
                ([129, 92], [130, 92]),
                ([102, 106], [103, 106]),
            ],
        ),
    ] {
        let sample = pose(&scene, time);
        let mask = render_pose_preview(
            &scene,
            &sample,
            &config.with_mode(PreviewMode::PartId),
            None,
        )
        .unwrap()
        .image;
        let subject = pixel(&mask, [96, 96]);
        assert_ne!(subject, pixel(&mask, [0, 0]));
        let [shaded, toon, _, ssao] = [
            ("Shaded", ShadingStyle::Pbr, false),
            ("Toon", ShadingStyle::Toon, false),
            ("Matcap", ShadingStyle::Matcap, false),
            ("SSAO", ShadingStyle::Pbr, true),
        ]
        .map(|(label, style, ssao)| {
            let config = config.with_shading_style(style).with_ssao(ssao);
            let out = render_pose_preview(&scene, &sample, &config, None)
                .unwrap_or_else(|error| panic!("{label} at {time}s: {error}"));
            assert_covered(&out, label, time);
            assert_eq!(out.report.coverage.fallback_normal_triangles, 0);
            assert!(
                luminance_span(&out.image, &mask, subject) > 10.0,
                "{label} at {time}s"
            );
            out
        });
        let toon_config = config.with_shading_style(ShadingStyle::Toon);
        let flat =
            render_pose_preview(&faceted, &pose(&faceted, time), &toon_config, None).unwrap();
        assert_covered(&flat, "faceted Toon", time);
        assert_eq!(
            flat.report.coverage.fallback_normal_triangles,
            INDICES.len() / 3
        );
        assert_eq!(flat.report.panels, toon.report.panels);
        for (a, b) in edges {
            assert_eq!(pixel(&mask, a), subject);
            assert_eq!(pixel(&mask, b), subject);
            let jump = |image| (luminance(pixel(image, a)) - luminance(pixel(image, b))).abs();
            let (before, after) = (jump(&flat.image), jump(&toon.image));
            assert!(
                before >= 35.0 && after < before * 0.3,
                "{time}s {a:?}–{b:?}: {before} vs {after}"
            );
        }
        let darkened = ssao
            .image
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(shaded.image.rgba.as_chunks::<4>().0)
            .zip(mask.rgba.as_chunks::<4>().0)
            .filter(|&((&ao, &raw), &part)| part == subject && luminance(ao) < luminance(raw))
            .count();
        assert!(
            darkened > 100,
            "SSAO darkened {darkened} tunic pixels at {time}s"
        );
    }
}

fn magnitude([x, y, z]: [f64; 3]) -> f64 {
    x.hypot(y).hypot(z)
}

#[test]
fn skinning_preserves_vertex_normals_and_applies_the_blended_normal_transform() {
    let (scene, [lining, tunic]) = character();
    let evaluator = SceneEvaluator::new();
    for time in [0.0, 0.5] {
        let sample = pose(&scene, time);
        let mut moved = 0;
        for (column, id) in [lining, tunic].into_iter().enumerate() {
            let mut output = EvaluatedPrimitive::default();
            evaluator
                .deform_primitive(&scene, &sample, id, 0, &mut output)
                .unwrap();
            let actual = output.normals().unwrap();
            assert_eq!(actual.len(), VERTICES.len());
            let (sin, cos) = (time * std::f64::consts::FRAC_PI_2).sin_cos();
            for (&actual, &(_, base, weights)) in actual.iter().zip(&VERTICES) {
                let [x, y, z] = base.map(f64::from);
                let arm = f64::from(weights[column]);
                let a = 1.0 - arm + arm * cos;
                let b = arm * sin;
                // Apply the inverse transpose of (1 - arm) I + arm Rz.
                let expected = [a * x - b * y, b * x + a * y, (a * a + b * b) * z];
                let length = magnitude(expected);
                let expected = expected.map(|v| v / length);
                assert!(
                    magnitude(std::array::from_fn(|i| f64::from(actual[i]) - expected[i])) <= 1e-5,
                    "{time}s {actual:?} vs {expected:?}"
                );
                moved += usize::from(
                    magnitude(std::array::from_fn(|i| f64::from(actual[i] - base[i]))) > 0.1,
                );
            }
        }
        assert_eq!(moved > VERTICES.len() / 2, time > 0.0);
    }
}

#[track_caller]
fn clearance(report: &ContactAuditReport) -> f64 {
    assert!(!report.incomplete, "{report:?}");
    assert_eq!(report.status_counts.unknown, 0);
    assert_eq!(report.status_counts.intersecting, 0);
    assert_eq!(report.body_count, 2);
    assert!(report.bodies.iter().all(|body| body.deformed));
    assert_eq!(report.candidate_pairs, 1);
    assert!(report.triangle_checks > 0);
    assert_eq!(report.status_counts.near_gap, 1);
    let [pair] = report.pairs.as_slice() else {
        panic!("expected one lining–tunic pair")
    };
    let gap = pair.min_surface_distance_m.unwrap();
    assert!((0.11..0.13).contains(&gap), "clearance: {gap} m");
    gap
}

#[test]
fn authored_and_sampled_contacts_resolve_the_lining_and_tunic_gap() {
    let (scene, _) = character();
    let mut config = ContactAuditConfig::default();
    config.near_gap_threshold_meters = 0.18;
    let rest = analyze_scene_contacts(&scene, &config, None)
        .unwrap()
        .report;
    let [at_zero, at_half] = [0.0, 0.5].map(|time| {
        analyze_pose_contacts(&scene, &pose(&scene, time), &config, None)
            .unwrap()
            .report
    });
    let rest_gap = clearance(&rest);
    assert!((clearance(&at_zero) - rest_gap).abs() <= 1e-6);
    assert!((clearance(&at_half) - rest_gap).abs() > 5e-5);
}
