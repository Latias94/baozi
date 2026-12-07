use baozi_core::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    Scene,
};
use baozi_eval::preview::{
    PreviewClipPlane, PreviewInspection, PreviewMode, PreviewView,
    render_pose_preview_with_inspection,
};
use baozi_eval::{
    ContactAuditConfig, SceneEvaluator, ScenePose, analyze_pose_contacts, analyze_scene_contacts,
    render_contact_preview_with_analysis_and_inspection,
};

use crate::{bare, cuboid, inspect, named, part, translation};

#[test]
fn prepared_contact_evidence_survives_focus_and_section_at_rest_and_at_a_sample() {
    let mut scene = Scene::new();
    part(
        &mut scene,
        named("target"),
        None,
        cuboid([0.0; 3], [1.0; 3]),
    );
    let mut neighbor = named("neighbor");
    neighbor.transform = translation(1.002, 0.0, 0.0);
    let neighbor = part(&mut scene, neighbor, None, cuboid([0.0; 3], [1.0; 3]));
    let clip = scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::NodeTranslation(neighbor),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![[1.002, 0.0, 0.0], [1.003, 0.0, 0.0]]),
        )],
    ));
    let mut pose = ScenePose::default();
    SceneEvaluator::new()
        .evaluate_clip(&scene, clip, 1.0, &mut pose)
        .unwrap();

    let mut tolerance = ContactAuditConfig::default();
    tolerance.contact_tolerance_meters = 0.004;
    let config = bare(PreviewView::Front);
    let contact_config = config.with_mode(PreviewMode::Contact);
    let inspection = PreviewInspection::default()
        .with_focus_part("target")
        .with_clip_plane(PreviewClipPlane::new([0.0, 1.0, 0.0], 0.75).unwrap());
    let textures = Default::default();

    for sample in [None, Some(&pose)] {
        let (analysis, default_output) = match sample {
            Some(pose) => (
                analyze_pose_contacts(&scene, pose, &tolerance, None).unwrap(),
                render_pose_preview_with_inspection(
                    &scene,
                    pose,
                    &contact_config,
                    &textures,
                    &inspection,
                    None,
                )
                .unwrap(),
            ),
            None => (
                analyze_scene_contacts(&scene, &tolerance, None).unwrap(),
                inspect(&scene, contact_config, &inspection),
            ),
        };
        assert_eq!(analysis.report.status_counts.contact, 1);
        let output = render_contact_preview_with_analysis_and_inspection(
            &scene,
            sample,
            &config,
            &analysis,
            &inspection,
            None,
        )
        .unwrap();
        assert_eq!(output.report.mode, PreviewMode::Contact);
        assert_eq!(output.report.contacts.as_ref(), Some(&analysis.report));
        assert_eq!(
            default_output
                .report
                .contacts
                .unwrap()
                .status_counts
                .near_gap,
            1
        );
        assert_eq!(output.report.coverage, default_output.report.coverage);
        let prepared_pixels = output.image.rgba.as_chunks::<4>().0;
        let default_pixels = default_output.image.rgba.as_chunks::<4>().0;
        assert!(prepared_pixels.contains(&[30, 205, 170, 255]));
        assert!(default_pixels.contains(&[255, 177, 38, 255]));
    }
}
