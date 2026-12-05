use super::mating::{mating_config, mating_patch};
use crate::{assert_close, assert_finding, instanced_pair, only_pair, triangle};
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
