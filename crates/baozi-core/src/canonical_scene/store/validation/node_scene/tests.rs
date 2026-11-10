//! The actual typed tables must validate before a generation-bound proof enables reads.

use std::sync::atomic::AtomicU64;

use crate::canonical_scene::store::construction::node_scene::{
    NodeSceneValidationTestControl as Control, SceneEvidenceCounts,
    central_validation_fixture_for_test, replace_scene_proof_for_test,
    revalidate_scene_for_test as revalidate,
};
use crate::identity::SceneGenerationId;

#[test]
fn freshly_validated_tables_require_the_published_generation_before_semantic_reads() {
    let generations = AtomicU64::new(10_000);
    let (mut parts, _account) = central_validation_fixture_for_test();
    let published = *parts.scene.read_proof();
    let fresh = revalidate(
        &parts.scene,
        &mut Control::default(),
        published.counts(),
        published.source_root_count(),
    )
    .expect("actual fixture tables validate without a directory or evidence member");
    assert_eq!(fresh.generation(), None);
    assert_eq!(fresh.source_node_count(), published.source_node_count());
    assert_eq!(fresh.source_root_count(), published.source_root_count());
    assert_eq!(fresh.source_edge_count(), published.source_edge_count());
    assert_eq!(fresh.profile_counts(), published.profile_counts());
    assert_eq!(
        fresh.profile_maximum_provenance_depth(),
        published.profile_maximum_provenance_depth(),
    );

    replace_scene_proof_for_test(&mut parts.scene, fresh);
    assert!(parts.scene.semantic_view().is_err());

    let generation = parts.scene.generation();
    replace_scene_proof_for_test(&mut parts.scene, fresh.bind_generation(generation));
    assert_eq!(parts.scene.read_proof().generation(), Some(generation));
    assert!(parts.scene.semantic_view().is_ok());

    let foreign_generation = SceneGenerationId::reserve_from(&generations)
        .expect("foreign generation reservation")
        .into_id();
    assert_ne!(generation, foreign_generation);
    replace_scene_proof_for_test(&mut parts.scene, fresh.bind_generation(foreign_generation));
    assert!(parts.scene.semantic_view().is_err());
}

#[test]
fn sealed_source_root_count_must_match_the_actual_forest_even_with_equal_table_counts() {
    let (parts, _account) = central_validation_fixture_for_test();
    let proof = parts.scene.read_proof();
    let wrong_roots = proof.source_root_count() + 1;
    assert!(
        revalidate(
            &parts.scene,
            &mut Control::default(),
            proof.counts(),
            wrong_roots,
        )
        .is_none()
    );
}

#[test]
fn actual_domain_validation_and_sealed_counts_must_agree_before_minting_a_proof() {
    let (parts, _account) = central_validation_fixture_for_test();
    let proof = parts.scene.read_proof();
    let counts = proof.counts();
    for mismatched in [
        SceneEvidenceCounts {
            skin_count: counts.skin_count + 1,
            ..counts
        },
        SceneEvidenceCounts {
            animation_channel_count: counts.animation_channel_count + 1,
            ..counts
        },
        SceneEvidenceCounts {
            profile_parent_count: counts.profile_parent_count + 1,
            ..counts
        },
    ] {
        assert!(
            revalidate(
                &parts.scene,
                &mut Control::default(),
                mismatched,
                proof.source_root_count(),
            )
            .is_none()
        );
    }
}

#[test]
fn stopping_typed_validation_never_returns_a_partial_proof() {
    let (parts, _account) = central_validation_fixture_for_test();
    let proof = parts.scene.read_proof();
    let mut complete = Control::default();
    assert!(
        revalidate(
            &parts.scene,
            &mut complete,
            proof.counts(),
            proof.source_root_count(),
        )
        .is_some()
    );
    assert!(complete.completed > 1);
    for stop_before in [0, complete.completed / 2, complete.completed - 1] {
        let mut stopped = Control {
            stop_before: Some(stop_before),
            ..Control::default()
        };
        assert!(
            revalidate(
                &parts.scene,
                &mut stopped,
                proof.counts(),
                proof.source_root_count(),
            )
            .is_none()
        );
        assert_eq!(stopped.completed, stop_before);
    }
}
