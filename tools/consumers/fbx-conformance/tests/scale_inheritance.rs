use baozi::eval::{SceneEvaluator, ScenePose};
use baozi::scene::AnimationClipId;
use baozi::{ImportMode, Importer, Vec3};

#[test]
fn animated_uniform_rrs_matches_pinned_ufbx_world_basis() {
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes(
            "rrs-uniform.fbx",
            include_bytes!("../../../../fuzz/corpus/fbx_import/rrs-uniform.fbx"),
        )
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    let child = scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("Child"))
        .unwrap()
        .0;
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    // ufbx 5955c5c samples of Child.node_to_world. Translation uses the parent's animated
    // scale, and the basis retains the child's authored scale across the complete clip.
    for (time, position) in [
        (0.0, [2.0, 4.0, 6.0]),
        (0.173, [2.346, 4.692, 7.038]),
        (0.5, [3.0, 6.0, 9.0]),
        (0.843, [3.686, 7.372, 11.058]),
        (1.0, [4.0, 8.0, 12.0]),
    ] {
        evaluator
            .evaluate_clip(&scene, AnimationClipId::new(0), time, &mut pose)
            .unwrap();
        let world = pose.worlds()[child];
        for (actual, expected) in world
            .transform_point3(Vec3::ZERO)
            .to_array()
            .into_iter()
            .zip(position)
        {
            assert!((actual - expected).abs() < 2e-6, "time {time}");
        }
        for (axis, expected) in [
            ([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            ([0.0, 1.0, 0.0], [0.0, 2.0, 0.0]),
            ([0.0, 0.0, 1.0], [0.0, 0.0, 3.0]),
        ] {
            for (actual, expected) in world
                .transform_vector3(Vec3::from_array(axis))
                .to_array()
                .into_iter()
                .zip(expected)
            {
                assert!((actual - expected).abs() < 3e-5, "time {time}");
            }
        }
    }
}
