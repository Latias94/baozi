use super::mating::{horizontal_pair, mating_config, mating_patch};
use crate::{
    assert_close, assert_finding, cuboid, has_finding, instanced_pair, only_pair, triangle,
};
use baozi_eval::{
    ContactClassification,
    audit::{AuditSeverity, audit_scene},
};

#[test]
fn a_tilted_near_gap_outside_the_mating_patch_keeps_its_warning() {
    let flat = triangle([[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    for height in [0.004, 0.008] {
        let tilted = triangle([[0.0, 0.0, 0.002], [1.0, 0.0, height], [0.0, 1.0, height]]);
        let scene = instanced_pair(vec![flat.clone()], vec![tilted]);
        let mut patch = mating_patch(
            scene.mesh_instances[0].node,
            scene.mesh_instances[1].node,
            0.002,
        );
        patch.footprint_max_uv = [0.05; 2];
        let mut config = mating_config(patch);
        config.contacts.warn_on_near_gap = true;
        let audit = audit_scene(&scene, &config, None, None).unwrap();
        let pair = only_pair(audit.contacts.as_ref().unwrap());
        assert_eq!(pair.classification, ContactClassification::NearGap);
        assert_close(pair.min_surface_distance_m.unwrap(), 0.002, 1e-12);
        assert!(!pair.exempted_mating, "height {height}");
        assert_finding(&audit, "contact.near_gap", AuditSeverity::Warning);
    }
}

#[test]
fn twenty_micrometer_on_top_exemption_is_independent_of_reporting_radius() {
    let gap = 0.000_020;
    let (mut scene, [target, child]) = horizontal_pair(gap);
    let target_mesh = scene[target].mesh;
    let child_mesh = scene[child].mesh;
    scene[target_mesh]
        .primitives
        .push(cuboid([2.0, 0.0, -1.0], [3.0, 1.0, 0.0]));
    scene[child_mesh]
        .primitives
        .push(cuboid([2.25, 0.25, 0.000_15], [2.75, 0.75, 0.5]));
    let mut config = mating_config(mating_patch(scene[target].node, scene[child].node, gap));
    config.contacts.contact_tolerance_meters = 0.000_001;
    config.contacts.warn_on_near_gap = true;
    for radius in [0.000_03, 0.000_20, 0.001, 0.005] {
        config.contacts.near_gap_threshold_meters = radius;
        let audit = audit_scene(&scene, &config, None, None).unwrap();
        let pair = only_pair(audit.contacts.as_ref().unwrap());
        assert_eq!(pair.classification, ContactClassification::NearGap);
        assert_close(pair.min_surface_distance_m.unwrap(), gap, 1e-12);
        assert!(pair.exempted_mating, "reporting radius {radius} m");
        assert!(!has_finding(&audit, "contact.near_gap"));
    }
}
