use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    JointMimic, KinematicJoint, KinematicJointKind, Node, Scene,
};
use baozi_eval::preview::{PreviewView, render_pose_preview, render_scene_preview};
use baozi_eval::{ClipSelector, PoseRequest, SceneEvaluator, ScenePose, evaluate_pose_request};

use crate::{bare, part, quad, translation};

#[test]
fn a_sampled_animation_drives_prismatic_and_rotational_preview_followers() {
    for (kind, axis) in [
        (KinematicJointKind::Prismatic, [1.0, 0.0, 0.0]),
        (KinematicJointKind::Revolute, [0.0, 0.0, 1.0]),
    ] {
        let mut scene = Scene::new();
        scene.space.unit_scale_to_meters = Some(0.01);
        let root = scene.add_root_node(Node::new());
        let mut leader = Node::new();
        leader.joint = Some(KinematicJoint::new("leader", kind, axis));
        let leader = scene.add_child_node(root, leader).unwrap();
        let mut follower = Node::new();
        let mut joint = KinematicJoint::new("follower", kind, axis);
        joint.mimic = Some(JointMimic {
            joint: "leader".into(),
            multiplier: -2.0,
            offset: 0.0,
        });
        follower.joint = Some(joint);
        follower.transform = translation(4.0, 0.0, 0.0);
        part(
            &mut scene,
            follower,
            Some(root),
            quad([1.0, 0.0], [3.0, 1.0], 0.0),
        );
        let (target, values) = if kind == KinematicJointKind::Prismatic {
            (
                AnimationTarget::NodeTranslation(leader),
                AnimationValues::Vec3(vec![[0.0; 3], [2.0, 0.0, 0.0]]),
            )
        } else {
            let half = std::f32::consts::FRAC_1_SQRT_2;
            (
                AnimationTarget::NodeRotation(leader),
                AnimationValues::Quat(vec![[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, half, half]]),
            )
        };
        let clip = scene.add_animation(AnimationClip::new(
            1.0,
            vec![AnimationChannel::new(
                target,
                AnimationInterpolation::Linear,
                vec![0.0, 1.0],
                values,
            )],
        ));

        let config = bare(PreviewView::Front);
        let rest = render_scene_preview(&scene, &config, None).unwrap();
        let mut pose = ScenePose::default();
        let sampled = evaluate_pose_request(
            &SceneEvaluator::new(),
            &scene,
            &PoseRequest::AtTime {
                clip: ClipSelector::default(),
                time_seconds: 0.5,
            },
            &mut pose,
            None,
        )
        .unwrap();
        assert_eq!(sampled, Some(clip));
        let posed = render_pose_preview(&scene, &pose, &config, None).unwrap();
        let expected_min = if kind == KinematicJointKind::Prismatic {
            [3.0, 0.0, 0.0]
        } else {
            [4.0, -3.0, 0.0]
        };
        assert_eq!(rest.report.coverage.bounds_min, Some([5.0, 0.0, 0.0]));
        let actual = posed.report.coverage.bounds_min.unwrap();
        assert!(
            actual
                .into_iter()
                .zip(expected_min)
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "{kind:?}: {actual:?}"
        );
    }
}
