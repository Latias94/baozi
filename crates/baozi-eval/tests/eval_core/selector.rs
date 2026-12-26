use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    CancellationToken, Node, Scene, Vec3,
};
use baozi_eval::{
    ClipSelector, EvalError, PoseRequest, SceneEvaluator, ScenePose, evaluate_pose_request,
    resolve_clip,
};

#[test]
fn decimal_arguments_keep_index_precedence_over_numeric_names() {
    let mut scene = Scene::new();
    for name in ["idle", "0", "spin"] {
        let mut clip = AnimationClip::new(1.0, vec![]);
        clip.name = Some(name.into());
        scene.add_animation(clip);
    }
    for (raw, expected, index) in [
        ("0", ClipSelector::Index(0), 0),
        ("000", ClipSelector::Index(0), 0),
        ("name:0", ClipSelector::Name("0".into()), 1),
        ("spin", ClipSelector::Name("spin".into()), 2),
    ] {
        let parsed = ClipSelector::parse_cli_arg(raw).unwrap();
        assert_eq!(parsed, expected);
        assert_eq!(
            resolve_clip(&scene, &parsed).unwrap().unwrap().index(),
            index
        );
    }
    assert_eq!(
        ClipSelector::parse_cli_arg("+1").unwrap(),
        ClipSelector::Name("+1".into())
    );
    assert!(ClipSelector::parse_cli_arg("").is_err());
    assert!(ClipSelector::parse_cli_arg(&"9".repeat(64)).is_err());
    assert!(matches!(
        resolve_clip(&scene, &ClipSelector::Name("Spin".into())),
        Err(EvalError::ClipNotFound(_))
    ));
    assert!(matches!(
        resolve_clip(&scene, &ClipSelector::Index(99)),
        Err(EvalError::ClipIndexOutOfRange {
            index: 99,
            count: 3
        })
    ));
    scene.add_animation(scene.animations[2].clone());
    assert!(matches!(
        resolve_clip(&scene, &ClipSelector::Name("spin".into())),
        Err(EvalError::AmbiguousClipName(_))
    ));
}

#[test]
fn sampled_and_rest_requests_reuse_pose_and_respect_cancellation() {
    let mut scene = Scene::new();
    let node = scene.add_root_node(Node::new());
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    let request = PoseRequest::AtTime {
        clip: ClipSelector::DefaultFirst,
        time_seconds: 0.5,
    };
    assert_eq!(
        evaluate_pose_request(&evaluator, &scene, &request, &mut pose, None).unwrap(),
        None
    );
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(node),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[0.0; 3], [4.0, 0.0, 0.0]]),
        )],
    ));
    assert_eq!(
        evaluate_pose_request(&evaluator, &scene, &request, &mut pose, None).unwrap(),
        Some(clip)
    );
    assert_eq!(pose.worlds()[node].transform_point3(Vec3::ZERO).x, 2.0);
    assert_eq!(
        evaluate_pose_request(&evaluator, &scene, &PoseRequest::Rest, &mut pose, None).unwrap(),
        None
    );
    assert_eq!(pose.worlds()[node].transform_point3(Vec3::ZERO), Vec3::ZERO);
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        evaluate_pose_request(&evaluator, &scene, &request, &mut pose, Some(&cancel)),
        Err(EvalError::Cancelled)
    );
}
