use crate::animation::{AnimationExtrapolation, AnimationInterpolation, AnimationTimeDomain};
use crate::canonical_scene::store::typed_storage::animation::build::AnimationConstruction;
use crate::canonical_scene::store::typed_storage::animation::{
    AnimationStorage, StoredAnimationChannel, StoredAnimationClip,
};

use super::super::{
    AnimationAuthoringBatch, AnimationAuthoringFailure, AnimationAuthoringLimit,
    AnimationAuthoringSemanticError, AnimationChannelAuthoring, AnimationClipAuthoring,
    AnimationTargetAuthoring, AuthoringRange, NodeLocalId, Presence,
};
use super::{SceneValidationLimits, TestControl, TestControlError};

fn expected_bytes(rows: [usize; 2], payloads: [usize; 5]) -> u64 {
    (std::mem::size_of::<AnimationStorage>()
        + rows[0] * std::mem::size_of::<StoredAnimationClip>()
        + rows[1] * std::mem::size_of::<StoredAnimationChannel>()
        + payloads[0] * std::mem::size_of::<f64>()
        + (payloads[1] + payloads[2] + payloads[3]) * std::mem::size_of::<f32>()
        + payloads[4]) as u64
}

#[test]
fn descriptor_measurement_borrows_lengths_without_semantic_prepass_or_scratch() {
    let channels = [AnimationChannelAuthoring::new(
        19,
        AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(u32::MAX)),
        AnimationInterpolation::CubicSpline,
        AnimationExtrapolation::Linear,
        AnimationExtrapolation::Repeat,
        &[f64::NAN, f64::NEG_INFINITY],
        &[f32::INFINITY; 3],
        Presence::Present(&[]),
        Presence::Absent,
    )];
    let clips = [AnimationClipAuthoring::new(
        11,
        f64::NAN,
        AnimationTimeDomain::Frames { rate: -1.0 },
        AuthoringRange::new(5, 3),
    )
    .with_name("步\n")];
    let input = AnimationAuthoringBatch::new(&clips, &channels);
    let mut control = TestControl::default();
    let allocations = allocation_counter::measure(|| {
        let construction = AnimationConstruction::measure(
            input,
            SceneValidationLimits::default().with_max_scratch_bytes(0),
            &mut control,
        )
        .unwrap();
        assert_eq!(construction.row_counts(), [1, 1]);
        assert_eq!(
            construction
                .capacities()
                .unwrap()
                .map(|plan| plan.desired_capacity()),
            [1, 1, 2, 3, 0, 0, 4]
        );
        assert_eq!(construction.name_bytes(), 4);
        assert_eq!(construction.semantic_cell_count(), 5);
        assert_eq!(construction.scratch_bytes(), 0);
        assert_eq!(construction.work().unwrap(), 11);
        assert_eq!(construction.construction_work(), 13);
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(control.work, 2);
    assert_eq!(control.reserves, 0);
    assert_eq!(control.resizes, 0);
    assert_eq!(control.live.get(), 0);
}

#[test]
fn empty_owner_header_obeys_canonical_limit_before_any_descriptor_action() {
    let expected = expected_bytes([0; 2], [0; 5]);
    let limits = SceneValidationLimits::default()
        .with_max_canonical_bytes(expected)
        .with_max_work(0)
        .with_max_scratch_bytes(0);
    let mut control = TestControl::default();
    let construction =
        AnimationConstruction::measure(AnimationAuthoringBatch::empty(), limits, &mut control)
            .unwrap();
    assert_eq!(construction.canonical_bytes(), expected);
    assert_eq!(construction.entity_count(), 0);
    assert_eq!(construction.semantic_cell_count(), 0);
    assert_eq!(construction.construction_work(), 0);
    assert_eq!(construction.scratch_bytes(), 0);
    assert!(matches!(
        AnimationConstruction::measure(AnimationAuthoringBatch::empty(), limits.with_max_canonical_bytes(expected - 1), &mut control),
        Err(AnimationAuthoringFailure::Semantic(AnimationAuthoringSemanticError::LimitExceeded {
            limit: AnimationAuthoringLimit::CanonicalBytes, actual, maximum,
        })) if actual == expected && maximum == expected - 1
    ));
    assert_eq!(control.work, 0);
    assert_eq!(control.reserves, 0);
}

#[test]
fn f64_times_cubic_pools_and_real_construction_work_obey_exact_limits() {
    let times = [-3.5, -0.0, f64::from_bits(1.0_f64.to_bits() + 1)];
    let values = [0.0_f32, -0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
    let channels = [AnimationChannelAuthoring::new(
        8,
        AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
        AnimationInterpolation::CubicSpline,
        AnimationExtrapolation::Linear,
        AnimationExtrapolation::Repeat,
        &times,
        &values,
        Presence::Present(&[-2.0; 9]),
        Presence::Present(&[3.0; 9]),
    )];
    let clips = [AnimationClipAuthoring::new(
        2,
        1.5,
        AnimationTimeDomain::Ticks { rate: None },
        AuthoringRange::new(0, 1),
    )
    .with_name("步行")];
    let input = AnimationAuthoringBatch::new(&clips, &channels);
    let bytes = expected_bytes([1, 1], [3, 9, 9, 9, 6]);
    // Two descriptor actions, two row writes, thirty scalar writes, six name bytes.
    let limits = SceneValidationLimits::default()
        .with_max_entities(2)
        .with_max_edges(2)
        .with_max_references(2)
        .with_max_payload_cells(30)
        .with_max_canonical_bytes(bytes)
        .with_max_work(40)
        .with_max_scratch_bytes(0);
    let mut control = TestControl::default();
    let construction = AnimationConstruction::measure(input, limits, &mut control).unwrap();
    assert_eq!(construction.row_counts()[0], 1);
    assert_eq!(construction.row_counts()[1], 1);
    assert_eq!(construction.entity_count(), 2);
    assert_eq!(construction.edge_count(), 2);
    assert_eq!(construction.reference_count(), 2);
    assert_eq!(construction.semantic_cell_count(), 30);
    assert_eq!(construction.canonical_bytes(), bytes);
    assert_eq!(construction.construction_work(), 40);
    assert_eq!(construction.work().unwrap(), 38);
    assert_eq!(
        construction
            .capacities()
            .unwrap()
            .map(|plan| plan.desired_capacity()),
        [1, 1, 3, 9, 9, 9, 6]
    );
    for (limits, expected_limit, expected_actual) in [
        (
            limits.with_max_entities(1),
            AnimationAuthoringLimit::Entities,
            2,
        ),
        (limits.with_max_edges(1), AnimationAuthoringLimit::Edges, 2),
        (
            limits.with_max_references(1),
            AnimationAuthoringLimit::References,
            2,
        ),
        (
            limits.with_max_payload_cells(29),
            AnimationAuthoringLimit::SemanticCells,
            30,
        ),
        (
            limits.with_max_canonical_bytes(bytes - 1),
            AnimationAuthoringLimit::CanonicalBytes,
            bytes,
        ),
        (limits.with_max_work(39), AnimationAuthoringLimit::Work, 40),
    ] {
        let mut control = TestControl::default();
        assert!(
            matches!(AnimationConstruction::measure(input, limits, &mut control),
                Err(AnimationAuthoringFailure::Semantic(AnimationAuthoringSemanticError::LimitExceeded { limit, actual, maximum }))
                    if limit == expected_limit && actual == expected_actual && maximum + 1 == actual
            )
        );
        assert_eq!(control.reserves, 0);
        assert_eq!(control.live.get(), 0);
    }
}

#[test]
fn inline_rates_and_optional_names_only_change_their_actual_bytes() {
    for domain in [
        AnimationTimeDomain::Seconds,
        AnimationTimeDomain::Frames { rate: 23.976 },
        AnimationTimeDomain::Ticks { rate: None },
        AnimationTimeDomain::Ticks { rate: Some(59.94) },
    ] {
        for name in [None, Some(""), Some("步行 α")] {
            let mut clip = AnimationClipAuthoring::new(7, -0.0, domain, AuthoringRange::new(0, 0));
            if let Some(name) = name {
                clip = clip.with_name(name);
            }
            let clips = [clip];
            let mut control = TestControl::default();
            let construction = AnimationConstruction::measure(
                AnimationAuthoringBatch::new(&clips, &[]),
                SceneValidationLimits::default(),
                &mut control,
            )
            .unwrap();
            let bytes = name.map_or(0, str::len);
            assert_eq!(construction.row_counts(), [1, 0]);
            assert_eq!(construction.name_bytes(), bytes);
            assert_eq!(
                construction.canonical_bytes(),
                expected_bytes([1, 0], [0, 0, 0, 0, bytes])
            );
            assert_eq!(construction.semantic_cell_count(), 0);
            assert_eq!(construction.construction_work(), 2 + bytes as u64);
            assert_eq!(control.work, 1);
        }
    }
}

#[test]
fn descriptor_denial_and_cancellation_leave_no_live_allocation_or_reservation() {
    let clips = [AnimationClipAuthoring::new(
        1,
        0.0,
        AnimationTimeDomain::Seconds,
        AuthoringRange::new(0, 0),
    ); 300];
    let input = AnimationAuthoringBatch::new(&clips, &[]);
    for mut control in [
        TestControl {
            reject_work_after: Some(1),
            ..TestControl::default()
        },
        TestControl {
            cancel_on_poll: Some(2),
            ..TestControl::default()
        },
    ] {
        let allocations = allocation_counter::measure(|| {
            assert!(matches!(
                AnimationConstruction::measure(
                    input,
                    SceneValidationLimits::default(),
                    &mut control
                ),
                Err(AnimationAuthoringFailure::Control(
                    TestControlError::WorkRejected | TestControlError::Cancelled
                ))
            ));
        });
        assert!(control.work <= crate::SCENE_VALIDATION_POLL_INTERVAL);
        assert_eq!(control.reserves, 0);
        assert_eq!(control.live.get(), 0);
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.count_total, 0);
    }
}
