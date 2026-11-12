//! Direct Space edits preserve actual payload sharing, generations and physical owners.

use super::super::super::tests::{
    PublishedEdit, build_populated_spatial_scene, publish_space_edit, try_build_single_trs_scene,
};
use super::*;
use crate::canonical_scene::store::construction::TestDimension;
use crate::canonical_scene::store::construction::node_scene::tests::{test_account, test_factory};

use crate::{Axis, FrontFaceWinding, Handedness};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::AtomicU64;

fn target(units: f64, winding: FrontFaceWinding) -> TargetSpace {
    TargetSpace::try_new(
        Handedness::Right,
        Axis::PositiveY,
        Axis::NegativeZ,
        units,
        winding,
    )
    .unwrap()
}

fn assert_step(before: &ValidatedScene, after: &ValidatedScene) {
    let source = &before.as_node_scene().tables.profile;
    let output = &after.as_node_scene().tables.profile;
    assert!(std::ptr::eq(
        source.sources.as_ref(),
        output.sources.as_ref()
    ));
    assert!(std::ptr::eq(
        source.metadata.as_ref(),
        output.metadata.as_ref()
    ));
    assert_eq!(
        source.state.as_ref().source_origins.len(),
        output.state.as_ref().source_origins.len()
    );
    assert_eq!(
        source.state.as_ref().metadata_entries.len(),
        output.state.as_ref().metadata_entries.len()
    );
    assert_ne!(before.generation(), after.generation());
}

#[test]
fn chained_space_edits_share_actual_sources_without_growing_stored_records() {
    let factory = test_factory();
    let original =
        try_build_single_trs_scene(test_account(&factory, 1024), SceneGenerationId::reserve)
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let first = publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
    assert_step(&input, &first.scene);
    let second = publish_space_edit(
        &first.scene,
        target(0.5, FrontFaceWinding::CounterClockwise),
        None,
    );
    assert_step(&first.scene, &second.scene);
    let before = input.metadata_owner();
    drop(input);
    drop(original.report);
    drop(first);
    assert!(matches!(
        second.scene.source_origin(before),
        Err(crate::SourceOriginLookupError::GenerationMismatch { .. })
    ));
    assert_eq!(second.scene.nodes().len(), 1);
    drop(second);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn sibling_edits_share_actual_payloads_and_reject_other_generations() {
    let factory = test_factory();
    let original =
        try_build_single_trs_scene(test_account(&factory, 1024), SceneGenerationId::reserve)
            .unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let left = publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
    let right = publish_space_edit(
        &input,
        target(0.5, FrontFaceWinding::CounterClockwise),
        Some(TargetSpace::STANDARD),
    );
    assert_step(&input, &left.scene);
    assert_step(&input, &right.scene);
    assert!(matches!(
        left.scene.source_origin(right.scene.metadata_owner()),
        Err(crate::SourceOriginLookupError::GenerationMismatch { .. })
    ));
    drop(input);
    drop(original.report);
    assert_eq!(left.scene.nodes().len(), 1);
    assert_eq!(right.scene.nodes().len(), 1);
    drop((left, right));
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn source_first_and_derived_first_release_keep_spatial_values_and_evidence_readable() {
    for source_first in [true, false] {
        let factory = test_factory();
        let account = test_account(&factory, 1024);
        let original = build_populated_spatial_scene(account, &AtomicU64::new(1000));
        let input = ValidatedScene::from_node_scene(original.scene);
        let target = target(1.0, FrontFaceWinding::Clockwise);
        let PublishedEdit {
            scene,
            evidence,
            snapshot,
        } = publish_space_edit(&input, target, None);
        assert!(std::ptr::eq(
            input.as_node_scene().read_nodes(),
            scene.as_node_scene().read_nodes()
        ));
        let assert_spatial = |scene: &ValidatedScene| {
            let spatial = scene.as_node_scene().tables.spatial.as_ref();
            assert_eq!(spatial.cameras.len(), 1);
            assert_eq!(spatial.lights.len(), 1);
            assert_eq!(spatial.lights[0].kind().range(), Some(50.0));
            assert_eq!(spatial.lights[0].intensity().to_bits(), 10.0_f32.to_bits());
            assert_eq!(scene.as_node_scene().read_nodes().nodes.len(), 2);
        };
        if source_first {
            drop(input);
            drop(original.report);
            assert_spatial(&scene);
            drop(scene);
        } else {
            drop(scene);
            assert_spatial(&input);
            drop(input);
            drop(original.report);
        }
        assert!(
            snapshot
                .as_ref()
                .dimension(TestDimension::Work as usize)
                .is_some_and(|dimension| dimension.consumed() > 0)
        );
        drop(snapshot);
        let SceneEditEvidence::SpaceConversion(evidence) = evidence else {
            panic!("actual spatial evidence")
        };
        assert_eq!(evidence.target(), target);
        assert_eq!(evidence.triangle_corner_order(), [0, 2, 1]);
        assert_ne!(evidence.input_generation(), evidence.output_generation());
        assert_eq!(
            factory.snapshot().live_accounts(),
            0,
            "space facts retain no allocation"
        );
    }
}

#[test]
fn host_unwind_releases_the_published_branch_and_keeps_the_source_readable() {
    let factory = test_factory();
    let account = test_account(&factory, 1024);
    let original = try_build_single_trs_scene(account, SceneGenerationId::reserve).unwrap();
    let input = ValidatedScene::from_node_scene(original.scene);
    let baseline = input.as_node_scene().lineage().account().snapshot();
    let panic = catch_unwind(AssertUnwindSafe(|| {
        let _published =
            publish_space_edit(&input, TargetSpace::STANDARD, Some(TargetSpace::STANDARD));
        panic!("host after actual edit publication")
    }));
    assert!(panic.is_err());
    drop(panic);
    assert_eq!(
        input
            .as_node_scene()
            .lineage()
            .account()
            .snapshot()
            .live_retained_bytes(),
        baseline.live_retained_bytes()
    );
    assert_eq!(
        input
            .as_node_scene()
            .lineage()
            .account()
            .snapshot()
            .live_retained_allocations(),
        baseline.live_retained_allocations()
    );
    assert_eq!(input.as_node_scene().read_nodes().nodes.len(), 2);
    drop(input);
    drop(original.report);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}
