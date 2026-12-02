use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
use baozi::scene::{
    AnimationChannel, AnimationClipId, AnimationInterpolation, AnimationTarget, AnimationValues,
};
use baozi::{ExportMode, Exporter, Pipeline, Scene, SceneSpace};

use super::{POSITION_PRECISION, UNIT_SCALE, roundtrip_glb, strict_fbx};

const IN_BETWEEN: &[u8] = include_bytes!(
    "../../../../../crates/baozi-format-fbx/tests/fixtures/deform_inbetween_cubic.fbx"
);

#[test]
fn independent_fbx_morph_tracks_keep_step_edges_in_glb() {
    let source = strict_fbx(
        "independent_morphs.fbx",
        include_bytes!("independent_morphs.fbx"),
    );
    use AnimationInterpolation::{Linear, Step};
    assert_sparse_tracks(
        &source,
        &[
            ("Switch", Step, &[0.0, 0.5, 1.0]),
            ("Ramp", Linear, &[0.0, 0.25, 1.0]),
        ],
    );

    let name = "independent_morphs.glb";
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes(name, &source)
        .unwrap_err();
    assert_eq!(error.code(), POSITION_PRECISION.0, "{error}");
    let (copy, _) = roundtrip_glb(
        name,
        &source,
        &[
            POSITION_PRECISION,
            (
                "gltf.animation_morph_resample",
                "common glTF weights timeline",
            ),
        ],
    );
    let track = assert_grouped_track(&copy, Linear, 3);
    let before_half = f64::from(0.5_f32.next_down());
    let before_end = f64::from(1.0_f32.next_down());
    for time in [0.25, before_half, 0.5, before_end, 1.0] {
        assert!(
            track.timestamps.contains(&time),
            "missing GLB key at {time}"
        );
    }

    let source = in_gltf_space(source);
    for (time, switch, ramp) in [
        (None, 0.15, 0.35),
        (Some(0.0), 0.0, 0.2),
        (Some(0.125), 0.0, 0.4),
        (Some(0.25), 0.0, 0.6),
        (Some(0.375), 0.0, 0.65),
        (Some(before_half), 0.0, 0.7),
        (Some(0.5), 1.0, 0.7),
        (Some(0.625), 1.0, 0.75),
        (Some(0.875), 1.0, 0.85),
        (Some(before_end), 1.0, 0.9),
        (Some(1.0), 0.25, 0.9),
    ] {
        let expected = [[0.0, 0.0, switch], [1.0, 0.0, ramp], [0.0, 1.0, 0.375]];
        assert_pose_parity(&source, &copy, time, expected);
    }
}

#[test]
fn fbx_cubic_in_between_keeps_all_crossings_and_deformation_in_glb() {
    let source = strict_fbx("deform_inbetween_cubic.fbx", IN_BETWEEN);
    use AnimationInterpolation::CubicSpline;
    let crossings = [0.0, 0.25, 0.5, 0.75, 1.0];
    assert_sparse_tracks(
        &source,
        &[
            ("First", CubicSpline, &crossings),
            ("Middle", CubicSpline, &crossings),
            ("Primary", CubicSpline, &crossings),
        ],
    );

    let (copy, _) = roundtrip_glb(
        "deform_inbetween_cubic.glb",
        &source,
        &[
            UNIT_SCALE,
            POSITION_PRECISION,
            ("gltf.animation_time_precision", "32-bit timestamps"),
        ],
    );
    assert_eq!(
        assert_grouped_track(&copy, CubicSpline, 3).timestamps,
        crossings
    );

    let source = in_gltf_space(source);
    for time in [
        None,
        Some(0.0),
        Some(0.125),
        Some(0.25),
        Some(0.375),
        Some(0.5),
        Some(0.625),
        Some(0.75),
        Some(0.875),
        Some(1.0),
    ] {
        // The authored percent is 45 at rest. Both cubic end slopes are 176 percent/s.
        let percent = time.map_or(45.0, |t| 60.0 + 256.0 * (t - 0.25) * (t - 0.5) * (t - 0.75));
        let origin = if percent <= 60.0 {
            let middle = ((percent - 30.0) / 30.0) as f32;
            [0.01 * (1.0 - middle), 0.01 * middle, 0.0]
        } else {
            let primary = ((percent - 60.0) / 40.0) as f32;
            [0.0, 0.01 * (1.0 - primary), 0.01 * primary]
        };
        assert_pose_parity(
            &source,
            &copy,
            time,
            [origin, [0.01, 0.0, 0.0], [0.0, 0.01, 0.0]],
        );
    }
}

fn assert_sparse_tracks(scene: &Scene, expected: &[(&str, AnimationInterpolation, &[f64])]) {
    assert_eq!(scene.animations.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 1);
    let (instance, mesh_instance) = scene.mesh_instances_iter().next().unwrap();
    let mesh = &scene[mesh_instance.mesh];
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 1.0);
    assert_eq!(clip.channels.len(), expected.len());
    for &(name, interpolation, timestamps) in expected {
        let target_index = mesh
            .morph_targets
            .iter()
            .position(|target| target.name.as_deref() == Some(name))
            .unwrap();
        let target = AnimationTarget::SparseMorphWeight {
            instance,
            target_index: target_index as u32,
        };
        let channel = clip
            .channels
            .iter()
            .find(|channel| channel.target == target)
            .unwrap();
        assert_eq!(channel.interpolation, interpolation, "{name}");
        assert!(
            matches!(channel.values, AnimationValues::Scalar(_)),
            "{name}"
        );
        assert_eq!(channel.timestamps.len(), timestamps.len(), "{name}");
        for (&actual, &expected) in channel.timestamps.iter().zip(timestamps) {
            assert!(
                (actual - expected).abs() <= 1e-12,
                "{name}: {actual} != {expected}"
            );
        }
    }
}

fn assert_grouped_track(
    scene: &Scene,
    interpolation: AnimationInterpolation,
    count: usize,
) -> &AnimationChannel {
    assert_eq!(scene.mesh_instances.len(), 1);
    let (instance, mesh_instance) = scene.mesh_instances_iter().next().unwrap();
    assert_eq!(scene[mesh_instance.mesh].morph_targets.len(), count);
    assert_eq!(scene.animations.len(), 1);
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 1.0);
    let [channel] = clip.channels.as_slice() else {
        panic!("expected one glTF weights channel, got {:?}", clip.channels);
    };
    assert_eq!(
        channel.target,
        AnimationTarget::MeshInstanceMorphWeights(instance)
    );
    assert_eq!(channel.interpolation, interpolation);
    assert!(matches!(
        channel.values,
        AnimationValues::MorphWeights { target_count, .. } if target_count == count
    ));
    channel
}

fn in_gltf_space(mut scene: Scene) -> Scene {
    Pipeline::new()
        .with_target_space(SceneSpace::GLTF)
        .run(&mut scene)
        .unwrap();
    scene
}

fn assert_pose_parity(source: &Scene, copy: &Scene, time: Option<f64>, expected: [[f32; 3]; 3]) {
    let source = triangle_at(source, time);
    assert_triangle(source, expected, time, "authored FBX");
    assert_triangle(triangle_at(copy, time), source, time, "Strict GLB readback");
}

fn triangle_at(scene: &Scene, time: Option<f64>) -> [[f32; 3]; 3] {
    let (instance, mesh_instance) = scene.mesh_instances_iter().next().unwrap();
    let [primitive] = scene[mesh_instance.mesh].primitives.as_slice() else {
        panic!("expected one triangle primitive");
    };
    assert_eq!(primitive.face_count(), 1);
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    if let Some(time) = time {
        evaluator
            .evaluate_clip(scene, AnimationClipId::new(0), time, &mut pose)
            .unwrap();
    } else {
        evaluator.evaluate_rest(scene, &mut pose).unwrap();
    }
    let mut deformed = EvaluatedPrimitive::default();
    evaluator
        .deform_positions_at(scene, &pose, instance, 0, 0, &mut deformed)
        .unwrap();
    primitive
        .triangle_corners(0)
        .unwrap()
        .map(|corner| deformed.positions[primitive.vertex_index(corner)])
}

fn assert_triangle(actual: [[f32; 3]; 3], expected: [[f32; 3]; 3], time: Option<f64>, stage: &str) {
    assert!(
        (0..3).any(|start| {
            actual.iter().enumerate().all(|(index, point)| {
                point
                    .iter()
                    .zip(expected[(index + start) % 3])
                    .all(|(a, b)| (a - b).abs() <= 2e-6)
            })
        }),
        "{stage} at {time:?}: {actual:?} differs from {expected:?}"
    );
}
