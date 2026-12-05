use baozi_core::{LogicalMesh, MorphTargetInfo, Node, Scene};
use baozi_eval::{
    ContactAuditConfig, ContactClassification, ScenePose, analyze_pose_contacts,
    analyze_scene_contacts,
    audit::audit_scene_with_contact_report,
    preview::{
        PreviewBudget, PreviewConfig, PreviewError, PreviewMode, PreviewOutput, PreviewView,
        render_contact_preview_with_analysis, render_pose_contact_preview, render_pose_preview,
        render_scene_preview,
    },
};

use super::mating::{horizontal_pair, mating_patch};
use crate::{attach, contact_audit_config, cuboid, instanced_pair, only_pair, triangle};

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

#[test]
fn a_containing_body_keeps_its_pierced_faces_bright_red() {
    let mut scene = instanced_pair(
        vec![cuboid([-1.0; 3], [1.0; 3])],
        vec![cuboid([-0.25; 3], [0.25; 3])],
    );
    let piercer = scene.add_root_node(Node::new());
    attach(
        &mut scene,
        piercer,
        vec![triangle([
            [0.5, -0.5, 0.5],
            [0.625, -0.5, 1.125],
            [0.5, -0.375, 1.125],
        ])],
    );
    let config = PreviewConfig::single(PreviewView::Front)
        .with_width(144)
        .with_height(144)
        .with_mode(PreviewMode::Contact)
        .with_show_grid(false)
        .with_show_overlay(false)
        .with_highlight_backfaces(false);
    let output = render_scene_preview(&scene, &config, None).unwrap();
    assert_eq!(
        output
            .report
            .contacts
            .as_ref()
            .unwrap()
            .status_counts
            .intersecting,
        2
    );
    let red_pixels = output
        .image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| **p == RED)
        .count();
    // The piercer projects to a few pixels. Bright red over half the box must come from A.
    assert!(red_pixels > 2000, "{red_pixels} bright-red pixels");
}

#[test]
fn contact_preview_skips_bad_indices_and_preserves_magenta_evidence() {
    let mut invalid = triangle([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    invalid.indices = Some(vec![0, 1, 99, 0, 1, 2]);
    let scene = instanced_pair(
        vec![invalid],
        vec![triangle([
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
        ])],
    );
    let pose = ScenePose::from_rest(&scene).unwrap();
    let output = render_contact(&scene, &pose, &ContactAuditConfig::default());
    assert_eq!(output.report.coverage.rendered_triangles, 2);
    assert_eq!(output.report.contacts.unwrap().status_counts.unknown, 1);
    assert!(output.image.rgba.as_chunks::<4>().0.contains(&MAGENTA));
}

#[test]
fn rest_preview_admits_its_hidden_morph_weights_before_sampling() {
    let mut scene = Scene::new();
    let leaf = scene.add_root_node(Node::new());
    attach(&mut scene, leaf, vec![cuboid([0.0; 3], [1.0; 3])]);
    let mut hidden = Node::new();
    hidden.visible = false;
    let hidden = scene.add_root_node(hidden);
    let mut mesh = LogicalMesh::new(Vec::new());
    mesh.morph_targets.resize(2048, MorphTargetInfo::default());
    mesh.default_morph_weights.resize(2048, 0.0);
    let mesh = scene.add_mesh(mesh);
    for _ in 0..16 {
        let child = scene.add_child_node(hidden, Node::new()).unwrap();
        scene.add_mesh_instance(child, mesh).unwrap();
    }
    let pose = ScenePose::from_rest(&scene).unwrap();
    for mode in [PreviewMode::Shaded, PreviewMode::Contact] {
        let config = PreviewConfig::single(PreviewView::Front)
            .with_mode(mode)
            .with_width(32)
            .with_height(32)
            .with_budget(PreviewBudget::default().with_max_memory_bytes(32 * 1024));
        assert!(
            render_pose_preview(&scene, &pose, &config, None).is_ok(),
            "{mode:?}"
        );
        assert!(
            matches!(
                render_scene_preview(&scene, &config, None),
                Err(PreviewError::BudgetExceeded {
                    resource: "memory_bytes",
                    ..
                })
            ),
            "{mode:?}"
        );
    }
}

#[test]
fn standalone_contact_analysis_uses_the_preview_memory_limit() {
    let mut mesh = triangle([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    mesh.indices = Some([0, 1, 2].repeat(300));
    let mut scene = Scene::new();
    scene.add_mesh(LogicalMesh::new(vec![mesh]));
    scene.add_mesh(LogicalMesh::new(vec![triangle([
        [0.0, 0.0, 0.002],
        [1.0, 0.0, 0.002],
        [0.0, 1.0, 0.002],
    ])]));
    let pose = ScenePose::from_rest(&scene).unwrap();
    let audit = analyze_pose_contacts(&scene, &pose, &ContactAuditConfig::default(), None).unwrap();
    assert_eq!(audit.report.status_counts.near_gap, 1);
    let config = PreviewConfig::single(PreviewView::Front)
        .with_mode(PreviewMode::Contact)
        .with_width(32)
        .with_height(32)
        .with_budget(PreviewBudget::default().with_max_memory_bytes(48 * 1024));
    for output in [
        render_pose_preview(&scene, &pose, &config, None),
        render_scene_preview(&scene, &config, None),
    ] {
        let output = output.unwrap();
        assert_eq!(output.report.coverage.rendered_triangles, 301);
        assert_eq!(
            output
                .report
                .contacts
                .as_ref()
                .unwrap()
                .status_counts
                .unknown,
            1
        );
        assert_color(&output, MAGENTA);
    }
}

#[test]
fn precomputed_analysis_drives_lint_and_preview_at_the_same_sample() {
    let (scene, _) = horizontal_pair(0.002);
    let pose = ScenePose::from_rest(&scene).unwrap();
    let config = PreviewConfig::single(PreviewView::Iso)
        .with_mode(PreviewMode::Contact)
        .with_width(128)
        .with_height(128)
        .with_show_grid(false)
        .with_show_overlay(false);
    let standalone = render_pose_preview(&scene, &pose, &config, None).unwrap();
    assert_eq!(
        standalone
            .report
            .contacts
            .as_ref()
            .unwrap()
            .status_counts
            .near_gap,
        1
    );
    assert_color(&standalone, AMBER);

    for sample in [None, Some(&pose)] {
        let mut audit_config = contact_audit_config();
        audit_config.contacts.contact_tolerance_meters = 0.002;
        let analysis = match sample {
            Some(pose) => analyze_pose_contacts(&scene, pose, &audit_config.contacts, None),
            None => analyze_scene_contacts(&scene, &audit_config.contacts, None),
        }
        .unwrap();
        assert_eq!(analysis.report.status_counts.contact, 1);

        // Lint's current work limit would preclude a fresh candidate query.
        audit_config.contacts.max_triangle_checks = 0;
        let lint = audit_scene_with_contact_report(
            &scene,
            sample,
            &audit_config,
            None,
            &analysis.report,
            None,
        )
        .unwrap();
        assert_eq!(lint.contacts.as_ref(), Some(&analysis.report));
        assert!(
            !lint
                .findings
                .iter()
                .any(|finding| finding.code.starts_with("contact."))
        );

        let reused =
            render_contact_preview_with_analysis(&scene, sample, &config, analysis, None).unwrap();
        assert_eq!(reused.report.contacts, lint.contacts);
        assert_color(&reused, TEAL);
        assert!(!reused.image.rgba.as_chunks::<4>().0.contains(&AMBER));
    }
}
