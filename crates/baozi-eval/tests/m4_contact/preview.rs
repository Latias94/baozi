use baozi_core::Scene;
use baozi_eval::{
    ContactAuditConfig, ContactClassification, ScenePose, analyze_pose_contacts,
    preview::{
        PreviewConfig, PreviewMode, PreviewOutput, PreviewView, render_pose_contact_preview,
    },
};

use super::mating::{horizontal_pair, mating_patch};
use crate::{cuboid, instanced_pair, only_pair, triangle};

pub(super) const AMBER: [u8; 4] = [255, 177, 38, 255];
const RED: [u8; 4] = [255, 44, 53, 255];
const TEAL: [u8; 4] = [30, 205, 170, 255];
const MAGENTA: [u8; 4] = [238, 58, 220, 255];

pub(super) fn render_contact(
    scene: &Scene,
    pose: &ScenePose,
    contacts: &ContactAuditConfig,
) -> PreviewOutput {
    let config = PreviewConfig::single(PreviewView::Iso)
        .with_width(144)
        .with_height(144)
        .with_show_grid(false)
        .with_show_overlay(false);
    let audit = analyze_pose_contacts(scene, pose, contacts, None).unwrap();
    let output = render_pose_contact_preview(scene, pose, &config, contacts, None).unwrap();
    assert_eq!(output.report.mode, PreviewMode::Contact);
    assert_eq!(output.report.contacts.as_ref(), Some(&audit.report));
    assert!(output.report.coverage.covered_pixel_count > 0);
    output
}

pub(super) fn assert_color(output: &PreviewOutput, expected: [u8; 4]) {
    assert!(
        output.image.rgba.as_chunks::<4>().0.contains(&expected),
        "no {expected:?} pixel in {:?}",
        output.report.contacts,
    );
}

#[test]
fn contact_colors_survive_pair_report_truncation() {
    let first = cuboid([0.0; 3], [1.0; 3]);
    let open = triangle([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    for (scene, classification, color) in [
        (
            instanced_pair(
                vec![first.clone()],
                vec![cuboid([0.5, 0.25, 0.125], [1.5, 1.25, 1.125])],
            ),
            ContactClassification::Intersecting,
            RED,
        ),
        (
            instanced_pair(
                vec![first.clone()],
                vec![cuboid([1.002, 0.0, 0.0], [2.002, 1.0, 1.0])],
            ),
            ContactClassification::NearGap,
            AMBER,
        ),
        (
            instanced_pair(vec![first], vec![cuboid([1.0, 0.0, 0.0], [2.0, 1.0, 1.0])]),
            ContactClassification::Contact,
            TEAL,
        ),
        (
            instanced_pair(vec![open.clone()], vec![open]),
            ContactClassification::Unknown,
            MAGENTA,
        ),
    ] {
        let pose = ScenePose::from_rest(&scene).unwrap();
        let mut config = ContactAuditConfig::default();
        let with_pair = render_contact(&scene, &pose, &config);
        assert_eq!(
            only_pair(with_pair.report.contacts.as_ref().unwrap()).classification,
            classification
        );
        assert_color(&with_pair, color);

        config.max_reported_pairs = 0;
        let truncated = render_contact(&scene, &pose, &config);
        assert!(truncated.report.contacts.as_ref().unwrap().pairs.is_empty());
        assert_eq!(with_pair.image, truncated.image);
    }
}

#[test]
fn contact_tints_containment_when_no_surfaces_cross() {
    let first = cuboid([-1.0; 3], [1.0; 3]);
    let embedded = instanced_pair(vec![first.clone()], vec![cuboid([-0.25; 3], [0.25; 3])]);
    let separate = instanced_pair(
        vec![first],
        vec![cuboid([3.0, -0.25, -0.25], [3.5, 0.25, 0.25])],
    );
    let config = ContactAuditConfig::default();
    let embedded_image = render_contact(
        &embedded,
        &ScenePose::from_rest(&embedded).unwrap(),
        &config,
    );
    let report = embedded_image.report.contacts.as_ref().unwrap();
    let pair = only_pair(report);
    assert_eq!(pair.classification, ContactClassification::Intersecting);
    assert_eq!(pair.min_surface_distance_m, None);
    let red_tint = |output: &PreviewOutput| {
        output
            .image
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[0].saturating_sub(pixel[1]) > 70)
            .count()
    };
    assert!(red_tint(&embedded_image) > 500);
    let separate_image = render_contact(
        &separate,
        &ScenePose::from_rest(&separate).unwrap(),
        &config,
    );
    assert_eq!(red_tint(&separate_image), 0);
    assert_eq!(
        separate_image
            .report
            .contacts
            .unwrap()
            .status_counts
            .disjoint,
        1
    );
}

#[test]
fn mating_gap_is_teal_with_its_physical_near_gap_report_intact() {
    let gap = 0.002;
    let (scene, [target, child]) = horizontal_pair(gap);
    let pose = ScenePose::from_rest(&scene).unwrap();
    let mut config = ContactAuditConfig::default();
    config
        .mating_exemptions
        .push(mating_patch(scene[target].node, scene[child].node, gap));
    let output = render_contact(&scene, &pose, &config);
    let pair = only_pair(output.report.contacts.as_ref().unwrap());
    assert_eq!(pair.classification, ContactClassification::NearGap);
    assert!(pair.exempted_mating);
    assert_color(&output, TEAL);
    assert!(!output.image.rgba.as_chunks::<4>().0.contains(&AMBER));
}
