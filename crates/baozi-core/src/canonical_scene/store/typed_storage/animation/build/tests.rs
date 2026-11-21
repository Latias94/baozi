use std::convert::Infallible;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::SceneValidationLimits;
use crate::canonical_scene::store::production::{
    AnimationAuthoringBatch, AnimationChannelAuthoring, AnimationClipAuthoring, AuthoringRange,
    CanonicalAuthoringControl, DeformationAuthoringBatch, GeometryAuthoringBatch,
    GeometryLogicalMeshAuthoring, GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring,
    GeometryTopologyAuthoring, LogicalMeshLocalId, LogicalMorphAuthoring,
    MeshInstanceDeformationAuthoring, MorphTargetDefinitionAuthoring, MorphTargetIdentity,
    NodeLocalId, PrimitiveDeformationAuthoring, PrimitiveMorphTargetAuthoring,
    ScopedAuthoringControl,
};
use crate::canonical_scene::store::typed_storage::deformation::EMPTY_DEFORMATION_READ;
use crate::canonical_scene::store::typed_storage::deformation::construction::DeformationConstruction;
use crate::canonical_scene::store::typed_storage::geometry::build::GeometryConstruction;
use crate::canonical_scene::store::typed_storage::geometry::fixtures::{
    finish_output, fixture_operation,
};

use super::*;

struct AuthoringControl;

impl CanonicalAuthoringControl for AuthoringControl {
    type Error = Infallible;

    fn poll(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn run_unit<R>(&mut self, mut action: impl FnMut() -> R) -> Result<R, Self::Error> {
        Ok(action())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interrupted(usize);

#[derive(Default)]
struct Control {
    completed: usize,
    string_completed: usize,
    reject_before: Option<usize>,
    panic_before: Option<usize>,
}

impl Control {
    fn execute<R>(&mut self, string: bool, action: impl FnOnce() -> R) -> Result<R, Interrupted> {
        if self.reject_before == Some(self.completed) {
            return Err(Interrupted(self.completed));
        }
        if self.panic_before == Some(self.completed) {
            // Skip the global panic hook so the allocation probe observes only the
            // caught payload and partial builder buffers, not test-output capture.
            std::panic::resume_unwind(Box::new(Interrupted(self.completed)));
        }
        let result = action();
        self.completed += 1;
        self.string_completed += usize::from(string);
        Ok(result)
    }
}

impl TypedStorageBuildControl for Control {
    type Error = Interrupted;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        self.execute(false, action)
    }

    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        if bytes == 0 {
            return Ok(action());
        }
        for _ in 1..bytes {
            self.execute(true, || ())?;
        }
        self.execute(true, action)
    }
}

fn retain_geometry(
    input: GeometryAuthoringBatch<'_, '_>,
    authored_node_count: usize,
    limits: SceneValidationLimits,
) -> GeometryStorage {
    let mut operation = fixture_operation();
    let geometry = operation
        .with_output_execution(|execution| {
            let construction = GeometryConstruction::measure(
                input,
                limits,
                &mut ScopedAuthoringControl::new(execution),
            )
            .unwrap();
            execution
                .with_output_storage(|storage| construction.retain(storage, authored_node_count, 0))
        })
        .unwrap();
    finish_output(operation, geometry)
}

fn with_fixture<T>(
    action: impl FnOnce(AnimationAuthoringBatch<'_>, usize, &GeometryStorage, &DeformationStorage) -> T,
) -> T {
    let limits = SceneValidationLimits::default();
    let mut authoring = AuthoringControl;
    let authored_node_count = 3;
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 0),
    )];
    let instances = [
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(0), LogicalMeshLocalId::new(0)),
        GeometryMeshInstanceAuthoring::new(NodeLocalId::new(2), LogicalMeshLocalId::new(0)),
    ];
    let geometry_storage = retain_geometry(
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut [], &instances),
        authored_node_count,
        limits,
    );
    let definitions = [2, 0, 1].map(|identity| {
        MorphTargetDefinitionAuthoring::new(MorphTargetIdentity::new(identity), Presence::Absent)
    });
    let logical = [LogicalMorphAuthoring::new(
        AuthoringRange::new(0, 3),
        &[0.0; 3],
    )];
    let morph_targets = [PrimitiveMorphTargetAuthoring::new(&[]); 3];
    let primitive_deformations = [PrimitiveDeformationAuthoring::new(
        Presence::Absent,
        &morph_targets,
    )];
    let deformations =
        [MeshInstanceDeformationAuthoring::new(Presence::Absent, Presence::Absent); 2];
    let deformation_storage = DeformationConstruction::measure(
        DeformationAuthoringBatch::new(
            &[],
            &definitions,
            &logical,
            &primitive_deformations,
            &deformations,
        ),
        &geometry_storage,
        authored_node_count,
        limits,
        &mut authoring,
    )
    .unwrap()
    .build(&mut Control::default())
    .unwrap()
    .0;

    let ordinary_times = [-2.5, f64::from_bits(1.0_f64.to_bits() + 1)];
    let rotation_times = [-0.0, 0.125];
    let morph_times = [0.0, 2.0];
    let frame_times = [16_777_217.0, 16_777_217.5];
    let tick_times = [0.0, 3.5];
    let subnormal_time = [f64::from_bits(1)];
    let translation = [f32::from_bits(1), -0.0, 2.0, 3.0, 4.0, 5.0];
    let rotation = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0];
    let rotation_in = [-5.0, -0.0, f32::from_bits(1), 2.0, 1.0, 3.0, 0.0, 4.0];
    let rotation_out = [9.0, 8.0, 7.0, 6.0, -0.0, 5.0, 4.0, 3.0];
    let morph = [-0.0, 0.25, 1.5, 2.0, -3.0, 4.0];
    let scale = [1.0, 1.0, 1.0, 2.0, 3.0, 4.0];
    let morph_in = [-2.0, -0.0, 3.0, 4.0, 5.0, 6.0];
    let morph_out = [7.0, 8.0, 9.0, 10.0, 11.0, f32::from_bits(1)];
    let one_rotation = [0.0, 0.0, 0.0, 1.0];
    let channels = [
        AnimationChannelAuthoring::new(
            4,
            AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
            0,
            AnimationExtrapolation::SourceDefault,
            AnimationExtrapolation::Constant,
        ),
        AnimationChannelAuthoring::new(
            8,
            AnimationTargetAuthoring::NodeRotation(NodeLocalId::new(2)),
            1,
            AnimationExtrapolation::Linear,
            AnimationExtrapolation::Repeat,
        ),
        AnimationChannelAuthoring::new(
            15,
            AnimationTargetAuthoring::MeshInstanceMorphWeights(1),
            2,
            AnimationExtrapolation::Repeat,
            AnimationExtrapolation::SourceDefault,
        ),
        AnimationChannelAuthoring::new(
            42,
            AnimationTargetAuthoring::NodeScale(NodeLocalId::new(1)),
            3,
            AnimationExtrapolation::Constant,
            AnimationExtrapolation::Linear,
        ),
        AnimationChannelAuthoring::new(
            90,
            AnimationTargetAuthoring::MeshInstanceMorphWeights(0),
            4,
            AnimationExtrapolation::Linear,
            AnimationExtrapolation::Constant,
        ),
        AnimationChannelAuthoring::new(
            125,
            AnimationTargetAuthoring::NodeRotation(NodeLocalId::new(1)),
            5,
            AnimationExtrapolation::SourceDefault,
            AnimationExtrapolation::Repeat,
        ),
    ];
    let curves = [
        linear_curve(0, AnimationCurveKind::Translation, &translation),
        AnimationCurveAuthoring::new(
            1,
            AnimationCurveKind::Rotation,
            AnimationInterpolation::CubicSpline,
            &rotation,
            Presence::Present(&rotation_in),
            Presence::Present(&rotation_out),
        ),
        linear_curve(2, AnimationCurveKind::MorphWeights, &morph),
        AnimationCurveAuthoring::new(
            3,
            AnimationCurveKind::Scale,
            AnimationInterpolation::Step,
            &scale,
            Presence::Absent,
            Presence::Absent,
        ),
        AnimationCurveAuthoring::new(
            4,
            AnimationCurveKind::MorphWeights,
            AnimationInterpolation::CubicSpline,
            &morph,
            Presence::Present(&morph_in),
            Presence::Present(&morph_out),
        ),
        linear_curve(5, AnimationCurveKind::Rotation, &one_rotation),
    ];
    let time_tracks: [&[f64]; 6] = [
        &ordinary_times,
        &rotation_times,
        &morph_times,
        &frame_times,
        &tick_times,
        &subnormal_time,
    ];
    let unicode_name = String::from("步行");
    let tick_name = String::from("α");
    let clips = [
        AnimationClipAuthoring::new(
            3,
            f64::from_bits(2.0_f64.to_bits() + 1),
            AnimationTimeDomain::Seconds,
            AuthoringRange::new(0, 3),
        )
        .with_name(&unicode_name),
        AnimationClipAuthoring::new(
            9,
            16_777_218.0,
            AnimationTimeDomain::Frames {
                rate: f64::from_bits(24.0_f64.to_bits() + 1),
            },
            AuthoringRange::new(3, 1),
        )
        .with_name(""),
        AnimationClipAuthoring::new(
            40,
            3.5,
            AnimationTimeDomain::Ticks {
                rate: Some(f64::from_bits(60.0_f64.to_bits() + 1)),
            },
            AuthoringRange::new(4, 1),
        ),
        AnimationClipAuthoring::new(
            100,
            1.0,
            AnimationTimeDomain::Ticks { rate: None },
            AuthoringRange::new(5, 1),
        )
        .with_name(&tick_name),
        AnimationClipAuthoring::new(
            150,
            -0.0,
            AnimationTimeDomain::Seconds,
            AuthoringRange::new(6, 0),
        ),
    ];
    action(
        AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks),
        authored_node_count,
        &geometry_storage,
        &deformation_storage,
    )
}

fn measure(input: AnimationAuthoringBatch<'_>) -> AnimationConstruction<'_> {
    AnimationConstruction::measure(
        input,
        SceneValidationLimits::default(),
        &mut AuthoringControl,
    )
    .unwrap()
}

#[test]
fn build_owns_bits_names_domains_direct_targets_and_key_major_payloads() {
    let (storage, backing_bytes, control) =
        with_fixture(|input, authored_node_count, geometry, deformation| {
            let construction = measure(input);
            assert_eq!(construction.row_counts(), [5, 6]);
            assert_eq!(
                construction
                    .capacities()
                    .unwrap()
                    .map(|plan| plan.desired_capacity()),
                [5, 6, 6, 6, 11, 36, 14, 14, 8]
            );
            let mut control = Control::default();
            let (storage, backing_bytes) = construction
                .build(authored_node_count, geometry, deformation, &mut control)
                .unwrap();
            (storage, backing_bytes, control)
        });
    // All authored buffers, cross-domain fixture owners, and dynamic names left scope.
    // These reads borrow only the new owner.
    assert_eq!(control.completed, 106);
    assert_eq!(control.string_completed, 8);
    assert_eq!(storage.names, "步行α".as_bytes());
    assert_eq!(
        storage.clips[0].name.unwrap().get(&storage.names),
        Some("步行")
    );
    assert_eq!(storage.clips[1].name.unwrap().get(&storage.names), Some(""));
    assert!(storage.clips[2].name.is_none());
    assert_eq!(
        storage.clips[3].name.unwrap().get(&storage.names),
        Some("α")
    );
    assert!(storage.clips[4].name.is_none());
    assert_eq!(
        storage
            .clips
            .iter()
            .map(|row| row.source_index)
            .collect::<Vec<_>>(),
        [3, 9, 40, 100, 150]
    );
    assert_eq!(
        storage
            .channels
            .iter()
            .map(|row| row.source_index)
            .collect::<Vec<_>>(),
        [4, 8, 15, 42, 90, 125]
    );
    assert_eq!(storage.clips[0].channels, TableRange::new(0, 3));
    assert_eq!(storage.clips[1].channels, TableRange::new(3, 1));
    assert_eq!(storage.clips[2].channels, TableRange::new(4, 1));
    assert_eq!(storage.clips[3].channels, TableRange::new(5, 1));
    assert_eq!(storage.clips[4].channels, TableRange::new(6, 0));
    assert_eq!(storage.clips[0].duration.to_bits(), 2.0_f64.to_bits() + 1);
    assert_eq!(storage.clips[4].duration.to_bits(), (-0.0_f64).to_bits());
    assert_eq!(storage.clips[0].time_domain, AnimationTimeDomain::Seconds);
    let AnimationTimeDomain::Frames { rate } = storage.clips[1].time_domain else {
        panic!("frames must remain frames")
    };
    assert_eq!(rate.to_bits(), 24.0_f64.to_bits() + 1);
    let AnimationTimeDomain::Ticks { rate: Some(rate) } = storage.clips[2].time_domain else {
        panic!("known tick rate must remain declared")
    };
    assert_eq!(rate.to_bits(), 60.0_f64.to_bits() + 1);
    assert_eq!(
        storage.clips[3].time_domain,
        AnimationTimeDomain::Ticks { rate: None }
    );
    let targets = [
        StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1)),
        StoredAnimationTarget::NodeRotation(StoredNodeIndex(3)),
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(1)),
        StoredAnimationTarget::NodeScale(StoredNodeIndex(2)),
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(0)),
        StoredAnimationTarget::NodeRotation(StoredNodeIndex(2)),
    ];
    let interpolations = [
        AnimationInterpolation::Linear,
        AnimationInterpolation::CubicSpline,
        AnimationInterpolation::Linear,
        AnimationInterpolation::Step,
        AnimationInterpolation::CubicSpline,
        AnimationInterpolation::Linear,
    ];
    let extrapolations = [
        (
            AnimationExtrapolation::SourceDefault,
            AnimationExtrapolation::Constant,
        ),
        (
            AnimationExtrapolation::Linear,
            AnimationExtrapolation::Repeat,
        ),
        (
            AnimationExtrapolation::Repeat,
            AnimationExtrapolation::SourceDefault,
        ),
        (
            AnimationExtrapolation::Constant,
            AnimationExtrapolation::Linear,
        ),
        (
            AnimationExtrapolation::Linear,
            AnimationExtrapolation::Constant,
        ),
        (
            AnimationExtrapolation::SourceDefault,
            AnimationExtrapolation::Repeat,
        ),
    ];
    for (index, row) in storage.channels.iter().enumerate() {
        assert_eq!(row.target, targets[index]);
        assert_eq!(row.curve as usize, index);
        let curve = storage.curves[row.curve as usize];
        assert_eq!(curve.first_channel as usize, index);
        assert_eq!(curve.time_track as usize, index);
        assert_eq!(curve.interpolation, interpolations[index]);
        assert_eq!(
            (row.pre_extrapolation, row.post_extrapolation),
            extrapolations[index]
        );
        let key_count = storage.time_tracks[curve.time_track as usize].len();
        assert_eq!(
            curve.value_width(key_count),
            Some([3, 4, 3, 3, 3, 4][index])
        );
        assert_eq!(curve.in_tangents.is_some(), matches!(index, 1 | 4));
        assert_eq!(curve.out_tangents.is_some(), matches!(index, 1 | 4));
    }
    assert_eq!(storage.times[0].to_bits(), (-2.5_f64).to_bits());
    assert_eq!(storage.times[1].to_bits(), 1.0_f64.to_bits() + 1);
    assert_eq!(
        storage.time_tracks[3].get(&storage.times).unwrap(),
        [16_777_217.0, 16_777_217.5]
    );
    assert_eq!(storage.times[10].to_bits(), 1);
    assert_eq!(storage.values[0].to_bits(), 1);
    assert_eq!(storage.values[1].to_bits(), (-0.0_f32).to_bits());
    assert_eq!(
        storage.curves[2].values.get(&storage.values).unwrap(),
        [-0.0, 0.25, 1.5, 2.0, -3.0, 4.0]
    );
    let rotation_in = storage.curves[1]
        .in_tangents
        .unwrap()
        .get(&storage.in_tangents)
        .unwrap();
    assert_eq!(
        rotation_in,
        [-5.0, -0.0, f32::from_bits(1), 2.0, 1.0, 3.0, 0.0, 4.0]
    );
    assert_eq!(rotation_in[1].to_bits(), (-0.0_f32).to_bits());
    assert_eq!(storage.curves[4].in_tangents, Some(TableRange::new(8, 6)));
    assert_eq!(storage.curves[4].out_tangents, Some(TableRange::new(8, 6)));
    assert_eq!(storage.out_tangents[13].to_bits(), 1);
    assert_eq!(
        storage
            .times
            .iter()
            .copied()
            .map(f64::to_bits)
            .collect::<Vec<_>>(),
        [
            -2.5,
            f64::from_bits(1.0_f64.to_bits() + 1),
            -0.0,
            0.125,
            0.0,
            2.0,
            16_777_217.0,
            16_777_217.5,
            0.0,
            3.5,
            f64::from_bits(1),
        ]
        .map(f64::to_bits),
    );
    assert_eq!(
        storage
            .values
            .iter()
            .copied()
            .map(f32::to_bits)
            .collect::<Vec<_>>(),
        [
            f32::from_bits(1),
            -0.0,
            2.0,
            3.0,
            4.0,
            5.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
            1.0,
            0.0,
            0.0,
            -0.0,
            0.25,
            1.5,
            2.0,
            -3.0,
            4.0,
            1.0,
            1.0,
            1.0,
            2.0,
            3.0,
            4.0,
            -0.0,
            0.25,
            1.5,
            2.0,
            -3.0,
            4.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ]
        .map(f32::to_bits),
    );
    assert_eq!(
        storage
            .in_tangents
            .iter()
            .copied()
            .map(f32::to_bits)
            .collect::<Vec<_>>(),
        [
            -5.0,
            -0.0,
            f32::from_bits(1),
            2.0,
            1.0,
            3.0,
            0.0,
            4.0,
            -2.0,
            -0.0,
            3.0,
            4.0,
            5.0,
            6.0,
        ]
        .map(f32::to_bits),
    );
    assert_eq!(
        storage
            .out_tangents
            .iter()
            .copied()
            .map(f32::to_bits)
            .collect::<Vec<_>>(),
        [
            9.0,
            8.0,
            7.0,
            6.0,
            -0.0,
            5.0,
            4.0,
            3.0,
            7.0,
            8.0,
            9.0,
            10.0,
            11.0,
            f32::from_bits(1),
        ]
        .map(f32::to_bits),
    );
    assert_eq!(
        backing_bytes,
        (storage.clips.capacity() * std::mem::size_of::<StoredAnimationClip>()
            + storage.channels.capacity() * std::mem::size_of::<StoredAnimationChannel>()
            + storage.curves.capacity() * std::mem::size_of::<StoredAnimationCurve>()
            + storage.time_tracks.capacity() * std::mem::size_of::<TableRange<f64>>()
            + storage.times.capacity() * std::mem::size_of::<f64>()
            + (storage.values.capacity()
                + storage.in_tangents.capacity()
                + storage.out_tangents.capacity())
                * std::mem::size_of::<f32>()
            + storage.names.capacity()) as u64
    );
}

#[test]
fn interrupted_writes_release_partial_buffers_on_error_and_unwind() {
    with_fixture(|input, authored_node_count, geometry, deformation| {
        let mut completed = Control::default();
        measure(input)
            .build(authored_node_count, geometry, deformation, &mut completed)
            .unwrap();
        let work = completed.completed;
        // Entry, name copy, time/value writes, a later channel, and the last row.
        for before in [0, 1, 9, 50, work - 1] {
            let construction = measure(input);
            let mut control = Control {
                reject_before: Some(before),
                ..Control::default()
            };
            let allocations = allocation_counter::measure(|| {
                assert!(
                    matches!(construction.build(authored_node_count, geometry, deformation, &mut control),
                        Err(AnimationStorageBuildError::Storage(TypedStorageBuildError::Control(Interrupted(completed)))) if completed == before
                    )
                );
            });
            assert_eq!(control.completed, before);
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);

            let construction = measure(input);
            let mut control = Control {
                panic_before: Some(before),
                ..Control::default()
            };
            let allocations = allocation_counter::measure(|| {
                let unwind = catch_unwind(AssertUnwindSafe(|| {
                    construction.build(authored_node_count, geometry, deformation, &mut control)
                }));
                assert!(unwind.is_err());
                drop(unwind);
            });
            assert_eq!(control.completed, before);
            assert_eq!(allocations.count_current, 0);
            assert_eq!(allocations.bytes_current, 0);
        }
        let allocations = allocation_counter::measure(|| {
            let (storage, bytes) = measure(input)
                .build(
                    authored_node_count,
                    geometry,
                    deformation,
                    &mut Control::default(),
                )
                .unwrap();

            assert!(bytes >= 8 + 11 * 8 + (36 + 14 + 14) * 4);
            drop(storage);
        });
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
    });
}

#[test]
fn actual_length_helpers_reject_domain_and_capacity_overflow() {
    for rows in 0..TIMES {
        let mut lengths = [0; 9];
        lengths[rows] = u64::from(u32::MAX) + 1;
        assert!(matches!(
            animation_capacities(lengths),
            Err(StorePlanError::SizeOverflow)
        ));
    }
    assert!(animation_capacities([0, 0, 0, 0, u64::MAX, 0, 0, 0, 0]).is_err());
    assert!(animation_capacities([0, 0, 0, 0, 0, 0, 0, 0, u64::MAX]).is_err());
}

#[test]
fn derived_width_rejects_empty_misaligned_or_wrong_trs_shape_without_panicking() {
    let mut curve = StoredAnimationCurve {
        time_track: 0,
        first_channel: 0,
        kind: AnimationCurveKind::MorphWeights,
        interpolation: AnimationInterpolation::Linear,
        values: TableRange::new(0, 0),
        in_tangents: None,
        out_tangents: None,
    };
    assert_eq!(curve.value_width(0), None);
    assert_eq!(curve.value_width(2), None);
    curve.values = TableRange::new(0, 5);
    assert_eq!(curve.value_width(2), None);
    curve.values = TableRange::new(0, 6);
    assert_eq!(curve.value_width(2), Some(3));
    curve.kind = AnimationCurveKind::Rotation;
    assert_eq!(curve.value_width(2), None);
    curve.values = TableRange::new(0, 8);
    assert_eq!(curve.value_width(2), Some(4));
    curve.kind = AnimationCurveKind::Scale;
    assert_eq!(curve.value_width(2), None);
    curve.values = TableRange::new(0, 6);
    assert_eq!(curve.value_width(2), Some(3));
}

fn with_empty_targets<T>(
    action: impl FnOnce(usize, &GeometryStorage, &DeformationStorage) -> T,
) -> T {
    let limits = SceneValidationLimits::default();
    let authored_node_count = 1;
    let geometry = retain_geometry(GeometryAuthoringBatch::empty(), authored_node_count, limits);
    action(authored_node_count, &geometry, &EMPTY_DEFORMATION_READ)
}

fn binding(
    source_index: u32,
    target: AnimationTargetAuthoring,
    curve: u32,
) -> AnimationChannelAuthoring {
    AnimationChannelAuthoring::new(
        source_index,
        target,
        curve,
        AnimationExtrapolation::SourceDefault,
        AnimationExtrapolation::SourceDefault,
    )
}

fn linear_curve(
    time_track: u32,
    kind: AnimationCurveKind,
    values: &[f32],
) -> AnimationCurveAuthoring<'_> {
    AnimationCurveAuthoring::new(
        time_track,
        kind,
        AnimationInterpolation::Linear,
        values,
        Presence::Absent,
        Presence::Absent,
    )
}

fn clip(source_index: u32, offset: u32, count: u32) -> AnimationClipAuthoring<'static> {
    AnimationClipAuthoring::new(
        source_index,
        1.0,
        AnimationTimeDomain::Seconds,
        AuthoringRange::new(offset, count),
    )
}

fn build_input(
    input: AnimationAuthoringBatch<'_>,
    control: &mut Control,
) -> Result<(AnimationStorage, u64), AnimationStorageBuildError<Interrupted>> {
    with_empty_targets(|authored_node_count, geometry, deformation| {
        measure(input).build(authored_node_count, geometry, deformation, control)
    })
}

fn semantic_error(input: AnimationAuthoringBatch<'_>) -> AnimationAuthoringSemanticError {
    match build_input(input, &mut Control::default()) {
        Err(AnimationStorageBuildError::Semantic(error)) => error,
        Err(error) => panic!("unexpected storage failure: {error:?}"),
        Ok(_) => panic!("expected an authored animation error"),
    }
}

#[test]
fn writer_preserves_absent_empty_unicode_and_maximum_length_names() {
    let maximum = "x".repeat(MAX_ENTITY_NAME_BYTES);
    for name in [None, Some(""), Some("步行 α"), Some(maximum.as_str())] {
        let mut authored = clip(17, 0, 0);
        if let Some(name) = name {
            authored = authored.with_name(name);
        }
        let clips = [authored];
        let mut control = Control::default();
        let (storage, _) = build_input(
            AnimationAuthoringBatch::new(&clips, &[], &[], &[]),
            &mut control,
        )
        .unwrap();
        assert_eq!(storage.clips[0].source_index, 17);
        assert_eq!(
            storage.clips[0]
                .name
                .map(|name| name.get(&storage.names).unwrap()),
            name
        );
        assert_eq!(storage.names, name.unwrap_or("").as_bytes());
        assert_eq!(control.string_completed, name.map_or(0, str::len));
    }
}

#[test]
fn writer_rejects_names_with_original_utf8_offsets_and_releases_the_prefix() {
    let oversized = "x".repeat(MAX_ENTITY_NAME_BYTES + 1);
    for (name, expected) in [
        ("步\n", EntityNameError::ControlCharacter { offset: 3 }),
        (
            "步\u{0085}",
            EntityNameError::ControlCharacter { offset: 3 },
        ),
        (
            oversized.as_str(),
            EntityNameError::TooLong {
                actual: MAX_ENTITY_NAME_BYTES + 1,
                maximum: MAX_ENTITY_NAME_BYTES,
            },
        ),
    ] {
        let clips = [clip(11, 0, 0).with_name(name)];
        let allocations = allocation_counter::measure(|| {
            match semantic_error(AnimationAuthoringBatch::new(&clips, &[], &[], &[])) {
                AnimationAuthoringSemanticError::InvalidClipName { clip: 0, source } => {
                    assert_eq!(source, expected)
                }
                error => panic!("expected the exact clip name failure, got {error:?}"),
            }
        });
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
    }
}

#[test]
fn writer_rejects_invalid_duration_and_declared_rates() {
    for duration in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
        let clips = [AnimationClipAuthoring::new(
            7,
            duration,
            AnimationTimeDomain::Seconds,
            AuthoringRange::new(0, 0),
        )];
        assert!(matches!(
            semantic_error(AnimationAuthoringBatch::new(&clips, &[], &[], &[])),
            AnimationAuthoringSemanticError::InvalidDuration { clip: 0 }
        ));
    }
    for rate in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.0, 0.0, -1.0] {
        for (domain, expected_kind) in [
            (
                AnimationTimeDomain::Frames { rate },
                AnimationRateKind::Frames,
            ),
            (
                AnimationTimeDomain::Ticks { rate: Some(rate) },
                AnimationRateKind::Ticks,
            ),
        ] {
            let clips = [AnimationClipAuthoring::new(
                7,
                -0.0,
                domain,
                AuthoringRange::new(0, 0),
            )];
            assert!(
                matches!(semantic_error(AnimationAuthoringBatch::new(&clips, &[], &[], &[])), AnimationAuthoringSemanticError::InvalidRate { clip: 0, kind } if kind == expected_kind)
            );
        }
    }
}

#[test]
fn writer_enforces_channel_source_order_within_each_clip() {
    for actual in [3, 2] {
        let clips = [clip(3, 0, 0), clip(actual, 0, 0)];
        assert!(
            matches!(semantic_error(AnimationAuthoringBatch::new(&clips, &[], &[], &[])),
            AnimationAuthoringSemanticError::ClipSourceIndexOrder { clip: 1, previous: 3, actual: rejected } if rejected == actual)
        );
    }
    for actual in [5, 4] {
        let channels = [
            binding(
                5,
                AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
                0,
            ),
            binding(
                actual,
                AnimationTargetAuthoring::NodeScale(NodeLocalId::new(0)),
                1,
            ),
        ];
        let curves = [
            linear_curve(0, AnimationCurveKind::Translation, &[0.0; 3]),
            linear_curve(1, AnimationCurveKind::Scale, &[1.0; 3]),
        ];
        let time_tracks: [&[f64]; 2] = [&[0.0], &[0.0]];
        let one_clip = [clip(3, 0, 2)];
        let two_clips = [clip(3, 0, 1), clip(9, 1, 1)];
        assert!(
            matches!(semantic_error(AnimationAuthoringBatch::new(&one_clip, &channels, &curves, &time_tracks)),
            AnimationAuthoringSemanticError::ChannelSourceIndexOrder { channel: 1, previous: 5, actual: rejected } if rejected == actual)
        );
        let (storage, _) = build_input(
            AnimationAuthoringBatch::new(&two_clips, &channels, &curves, &time_tracks),
            &mut Control::default(),
        )
        .unwrap();
        assert_eq!(
            storage
                .channels
                .iter()
                .map(|row| row.source_index)
                .collect::<Vec<_>>(),
            [5, actual]
        );
    }
}

#[test]
fn writer_rejects_input_range_gaps_overlap_overflow_and_unowned_channels() {
    let channels = [
        binding(
            4,
            AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
            0,
        ),
        binding(
            8,
            AnimationTargetAuthoring::NodeScale(NodeLocalId::new(0)),
            1,
        ),
    ];
    let curves = [
        linear_curve(0, AnimationCurveKind::Translation, &[0.0; 3]),
        linear_curve(1, AnimationCurveKind::Scale, &[1.0; 3]),
    ];
    let time_tracks: [&[f64]; 2] = [&[0.0], &[0.0]];
    let clips = [clip(2, 1, 1)];
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &time_tracks
        )),
        AnimationAuthoringSemanticError::ClipChannelRangeOrder {
            clip: 0,
            expected: 0,
            actual: 1
        }
    ));
    for actual in [0, 2] {
        let clips = [clip(2, 0, 1), clip(9, actual, 0)];
        assert!(
            matches!(semantic_error(AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks)), AnimationAuthoringSemanticError::ClipChannelRangeOrder { clip: 1, expected: 1, actual: rejected } if rejected == actual)
        );
    }
    for clips in [
        [clip(2, 0, 3), clip(9, 0, 0)],
        [clip(2, 0, 1), clip(9, 1, u32::MAX)],
    ] {
        assert!(matches!(
            semantic_error(AnimationAuthoringBatch::new(
                &clips,
                &channels,
                &curves,
                &time_tracks
            )),
            AnimationAuthoringSemanticError::ClipChannelRangeOutOfBounds {
                channel_count: 2,
                ..
            }
        ));
    }
    let clips = [clip(2, 0, 1)];
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &time_tracks
        )),
        AnimationAuthoringSemanticError::UnownedChannels { unowned: 1 }
    ));
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &[],
            &channels,
            &curves,
            &time_tracks
        )),
        AnimationAuthoringSemanticError::UnownedChannels { unowned: 2 }
    ));
}

#[test]
fn writer_rejects_out_of_range_skipped_and_unowned_curve_and_time_rows() {
    use AnimationAuthoringSemanticError as Error;

    let clips = [clip(0, 0, 1)];
    let channel = |curve| {
        AnimationChannelAuthoring::new(
            0,
            AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
            curve,
            AnimationExtrapolation::SourceDefault,
            AnimationExtrapolation::SourceDefault,
        )
    };
    let curve = |time_track| {
        AnimationCurveAuthoring::new(
            time_track,
            AnimationCurveKind::Translation,
            AnimationInterpolation::Linear,
            &[0.0; 3],
            Presence::Absent,
            Presence::Absent,
        )
    };
    let tracks: [&[f64]; 2] = [&[0.0], &[1.0]];
    let curves = [curve(0), curve(1)];
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &[channel(2)],
            &curves,
            &tracks
        )),
        Error::ChannelCurveOutOfRange {
            clip: 0,
            channel: 0,
            curve: 2,
            curve_count: 2
        }
    ));
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &[channel(1)],
            &curves,
            &tracks
        )),
        Error::ChannelCurveOrder {
            clip: 0,
            channel: 0,
            expected: 0,
            actual: 1
        }
    ));
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &[channel(0)],
            &curves,
            &tracks
        )),
        Error::UnownedCurves { unowned: 1 }
    ));
    let channels = [channel(0)];
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &[curve(2)],
            &tracks
        )),
        Error::CurveTimeTrackOutOfRange {
            clip: 0,
            channel: 0,
            time_track: 2,
            time_track_count: 2
        }
    ));
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &[curve(1)],
            &tracks
        )),
        Error::CurveTimeTrackOrder {
            clip: 0,
            channel: 0,
            expected: 0,
            actual: 1
        }
    ));
    let unowned = AnimationAuthoringBatch::new(&[], &[], &[], &tracks);
    assert!(!unowned.is_empty());
    assert!(matches!(
        semantic_error(unowned),
        Error::UnownedTimeTracks { unowned: 2 }
    ));
}

#[test]
fn writer_requires_keys_and_preserves_precise_finite_times_outside_clip_duration() {
    let times = [
        -5.0,
        -0.0,
        f64::from_bits(1),
        f64::from_bits(1.0_f64.to_bits() + 1),
        f64::MAX,
    ];
    let channels = [binding(
        41,
        AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
        0,
    )];
    let curves = [linear_curve(0, AnimationCurveKind::Translation, &[0.0; 15])];
    let time_tracks: [&[f64]; 1] = [&times];
    let clips = [AnimationClipAuthoring::new(
        13,
        -0.0,
        AnimationTimeDomain::Ticks { rate: None },
        AuthoringRange::new(0, 1),
    )];
    let (storage, _) = build_input(
        AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(
        storage
            .times
            .iter()
            .map(|time| time.to_bits())
            .collect::<Vec<_>>(),
        times.map(f64::to_bits)
    );
    assert_eq!(storage.clips[0].duration.to_bits(), (-0.0_f64).to_bits());
    let channels = [binding(
        41,
        AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
        0,
    )];
    let curves = [linear_curve(0, AnimationCurveKind::Translation, &[])];
    let time_tracks: [&[f64]; 1] = [&[]];
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &time_tracks
        )),
        AnimationAuthoringSemanticError::EmptyChannel {
            clip: 0,
            channel: 0
        }
    ));
}

#[test]
fn writer_reports_nonfinite_and_unordered_time_coordinates() {
    let clips = [clip(11, 0, 1)];
    for time in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let times = [0.0, time];
        let channels = [binding(
            99,
            AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
            0,
        )];
        let curves = [linear_curve(0, AnimationCurveKind::Translation, &[0.0; 6])];
        let time_tracks: [&[f64]; 1] = [&times];
        assert!(matches!(
            semantic_error(AnimationAuthoringBatch::new(
                &clips,
                &channels,
                &curves,
                &time_tracks
            )),
            AnimationAuthoringSemanticError::NonFiniteTime {
                clip: 0,
                channel: 0,
                key: 1
            }
        ));
    }
    for times in [[1.0, 1.0], [2.0, 1.0], [-0.0, 0.0]] {
        let channels = [binding(
            99,
            AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
            0,
        )];
        let curves = [linear_curve(0, AnimationCurveKind::Translation, &[0.0; 6])];
        let time_tracks: [&[f64]; 1] = [&times];
        assert!(matches!(
            semantic_error(AnimationAuthoringBatch::new(
                &clips,
                &channels,
                &curves,
                &time_tracks
            )),
            AnimationAuthoringSemanticError::TimesNotStrictlyIncreasing {
                clip: 0,
                channel: 0,
                previous_key: 0,
                key: 1
            }
        ));
    }
}

#[test]
fn writer_preserves_tangent_presence_and_reports_local_shape_errors() {
    let clips = [clip(7, 0, 1)];
    for interpolation in [AnimationInterpolation::Step, AnimationInterpolation::Linear] {
        for (input, output, expected_part) in [
            (
                Presence::Present(&[][..]),
                Presence::Absent,
                AnimationSamplePart::InTangents,
            ),
            (
                Presence::Absent,
                Presence::Present(&[][..]),
                AnimationSamplePart::OutTangents,
            ),
        ] {
            let channels = [AnimationChannelAuthoring::new(
                9,
                AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
                0,
                AnimationExtrapolation::Repeat,
                AnimationExtrapolation::Linear,
            )];
            let curves = [AnimationCurveAuthoring::new(
                0,
                AnimationCurveKind::Translation,
                interpolation,
                &[0.0; 3],
                input,
                output,
            )];
            let time_tracks: [&[f64]; 1] = [&[0.0]];
            assert!(
                matches!(semantic_error(AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks)), AnimationAuthoringSemanticError::UnexpectedTangents { clip: 0, channel: 0, part } if part == expected_part)
            );
        }
    }
    for (input, output, expected_part, missing, actual) in [
        (
            Presence::Absent,
            Presence::Present(&[0.0; 3][..]),
            AnimationSamplePart::InTangents,
            true,
            0,
        ),
        (
            Presence::Present(&[0.0; 3][..]),
            Presence::Absent,
            AnimationSamplePart::OutTangents,
            true,
            0,
        ),
        (
            Presence::Present(&[][..]),
            Presence::Present(&[0.0; 3][..]),
            AnimationSamplePart::InTangents,
            false,
            0,
        ),
        (
            Presence::Present(&[0.0; 3][..]),
            Presence::Present(&[0.0; 2][..]),
            AnimationSamplePart::OutTangents,
            false,
            2,
        ),
    ] {
        let channels = [AnimationChannelAuthoring::new(
            9,
            AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
            0,
            AnimationExtrapolation::Repeat,
            AnimationExtrapolation::Linear,
        )];
        let curves = [AnimationCurveAuthoring::new(
            0,
            AnimationCurveKind::Translation,
            AnimationInterpolation::CubicSpline,
            &[0.0; 3],
            input,
            output,
        )];
        let time_tracks: [&[f64]; 1] = [&[0.0]];
        match semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &time_tracks,
        )) {
            AnimationAuthoringSemanticError::MissingTangents {
                clip: 0,
                channel: 0,
                part,
            } if missing => assert_eq!(part, expected_part),
            AnimationAuthoringSemanticError::TangentShape {
                clip: 0,
                channel: 0,
                part,
                expected: 3,
                actual: count,
            } if !missing => {
                assert_eq!(part, expected_part);
                assert_eq!(count, actual);
            }
            error => panic!("unexpected tangent failure: {error:?}"),
        }
    }
}

#[test]
fn writer_reports_out_of_range_nodes_in_original_coordinates() {
    let channels = [
        binding(
            4,
            AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
            0,
        ),
        binding(
            12,
            AnimationTargetAuthoring::NodeScale(NodeLocalId::new(0)),
            1,
        ),
        binding(
            97,
            AnimationTargetAuthoring::NodeRotation(NodeLocalId::new(77)),
            2,
        ),
    ];
    let curves = [
        linear_curve(0, AnimationCurveKind::Translation, &[0.0; 3]),
        linear_curve(1, AnimationCurveKind::Scale, &[1.0; 3]),
        linear_curve(2, AnimationCurveKind::Rotation, &[0.0, 0.0, 0.0, 1.0]),
    ];
    let time_tracks: [&[f64]; 3] = [&[0.0], &[0.0], &[0.0]];
    let clips = [clip(5, 0, 1), clip(11, 1, 2)];
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &time_tracks
        )),
        AnimationAuthoringSemanticError::NodeTargetOutOfRange {
            clip: 1,
            channel: 1,
            node: 77,
            node_count: 1
        }
    ));
    with_empty_targets(|_, geometry, deformation| {
        for (authored_node_count, node) in [(0, 0), (1, 1), (1, u32::MAX)] {
            let clips = [clip(5, 0, 1)];
            for (target, kind, values) in [
                (
                    AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(node)),
                    AnimationCurveKind::Translation,
                    &[0.0; 3][..],
                ),
                (
                    AnimationTargetAuthoring::NodeRotation(NodeLocalId::new(node)),
                    AnimationCurveKind::Rotation,
                    &[0.0, 0.0, 0.0, 1.0][..],
                ),
                (
                    AnimationTargetAuthoring::NodeScale(NodeLocalId::new(node)),
                    AnimationCurveKind::Scale,
                    &[1.0; 3][..],
                ),
            ] {
                let channels = [binding(4, target, 0)];
                let curves = [linear_curve(0, kind, values)];
                let time_tracks: [&[f64]; 1] = [&[0.0]];
                let result = measure(AnimationAuthoringBatch::new(
                    &clips,
                    &channels,
                    &curves,
                    &time_tracks,
                ))
                .build(
                    authored_node_count,
                    geometry,
                    deformation,
                    &mut Control::default(),
                );
                assert!(matches!(
                    result,
                    Err(AnimationStorageBuildError::Semantic(
                        AnimationAuthoringSemanticError::NodeTargetOutOfRange {
                            clip: 0,
                            channel: 0,
                            node: actual,
                            node_count,
                        }
                    )) if actual == node && node_count == authored_node_count
                ));
            }
        }
    });
}

#[test]
fn writer_reports_each_sample_part_with_dense_clip_and_local_channel_coordinates() {
    let clips = [clip(5, 0, 1), clip(11, 1, 2)];
    for expected_part in [
        AnimationSamplePart::Values,
        AnimationSamplePart::InTangents,
        AnimationSamplePart::OutTangents,
    ] {
        let mut values = [0.0; 6];
        let mut input = [f32::MAX; 6];
        let mut output = [0.0; 6];
        match expected_part {
            AnimationSamplePart::Values => values[4] = f32::NAN,
            AnimationSamplePart::InTangents => input[4] = f32::INFINITY,
            AnimationSamplePart::OutTangents => output[4] = f32::NEG_INFINITY,
        }
        let channels = [
            binding(
                4,
                AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
                0,
            ),
            binding(
                12,
                AnimationTargetAuthoring::NodeScale(NodeLocalId::new(0)),
                1,
            ),
            AnimationChannelAuthoring::new(
                97,
                AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
                2,
                AnimationExtrapolation::Repeat,
                AnimationExtrapolation::Linear,
            ),
        ];
        let curves = [
            linear_curve(0, AnimationCurveKind::Translation, &[0.0; 3]),
            linear_curve(1, AnimationCurveKind::Scale, &[1.0; 3]),
            AnimationCurveAuthoring::new(
                2,
                AnimationCurveKind::Translation,
                AnimationInterpolation::CubicSpline,
                &values,
                Presence::Present(&input),
                Presence::Present(&output),
            ),
        ];
        let time_tracks: [&[f64]; 3] = [&[0.0], &[0.0], &[0.0, 1.0]];
        let allocations = allocation_counter::measure(|| {
            assert!(
                matches!(semantic_error(AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks)), AnimationAuthoringSemanticError::NonFiniteSample { clip: 1, channel: 1, part, sample: 1, component: 1 } if part == expected_part)
            );
        });
        assert_eq!(allocations.count_current, 0);
        assert_eq!(allocations.bytes_current, 0);
    }
}

#[test]
fn rotation_values_require_admission_while_derivatives_only_require_finiteness() {
    let values = [
        0.0,
        -0.0,
        0.0,
        f32::from_bits(1),
        -0.0,
        0.0,
        -0.0,
        -f32::MAX,
    ];
    let clips = [clip(11, 0, 1)];
    let channels = [AnimationChannelAuthoring::new(
        21,
        AnimationTargetAuthoring::NodeRotation(NodeLocalId::new(0)),
        0,
        AnimationExtrapolation::SourceDefault,
        AnimationExtrapolation::Repeat,
    )];
    let curves = [AnimationCurveAuthoring::new(
        0,
        AnimationCurveKind::Rotation,
        AnimationInterpolation::CubicSpline,
        &values,
        Presence::Present(&[f32::MAX; 8]),
        Presence::Present(&[0.0; 8]),
    )];
    let time_tracks: [&[f64]; 1] = [&[0.0, 1.0]];
    let (storage, _) = build_input(
        AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks),
        &mut Control::default(),
    )
    .unwrap();
    assert_eq!(
        storage
            .values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>(),
        values.map(f32::to_bits)
    );
    assert_eq!(storage.in_tangents, [f32::MAX; 8]);
    assert_eq!(storage.out_tangents, [0.0; 8]);
    for bits in [
        1,
        0x007f_ffff,
        f32::MIN_POSITIVE.to_bits(),
        0x3f7e_0807,
        0x3f7e_0808,
        0x3f80_fbfc,
        0x3f80_fbfd,
        2.0_f32.to_bits(),
        f32::MAX.to_bits(),
    ] {
        for sign in [1.0, -1.0] {
            let w = f32::from_bits(bits) * sign;
            let values = [0.0, 0.0, 0.0, 1.0, -0.0, 0.0, -0.0, w];
            let channels = [binding(
                21,
                AnimationTargetAuthoring::NodeRotation(NodeLocalId::new(0)),
                0,
            )];
            let curves = [linear_curve(0, AnimationCurveKind::Rotation, &values)];
            let time_tracks: [&[f64]; 1] = [&[0.0, 1.0]];
            let (storage, _) = build_input(
                AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks),
                &mut Control::default(),
            )
            .unwrap();
            assert_eq!(
                storage
                    .values
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>(),
                values.map(f32::to_bits),
            );
        }
    }
    for bits in [
        0x3f35_02a2,
        0x3f35_02a3,
        0x3f35_0744,
        0x3f35_0745,
        0x3f35_07c8,
    ] {
        for sign in [1.0, -1.0] {
            let a = f32::from_bits(bits) * sign;
            let values = [-0.0, 0.0, a, a];
            let channels = [binding(
                21,
                AnimationTargetAuthoring::NodeRotation(NodeLocalId::new(0)),
                0,
            )];
            let curves = [linear_curve(0, AnimationCurveKind::Rotation, &values)];
            let time_tracks: [&[f64]; 1] = [&[0.0]];
            let (storage, _) = build_input(
                AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks),
                &mut Control::default(),
            )
            .unwrap();
            assert_eq!(
                storage
                    .values
                    .iter()
                    .map(|value| value.to_bits())
                    .collect::<Vec<_>>(),
                values.map(f32::to_bits),
            );
        }
    }
    for zero in [0.0, -0.0] {
        let values = [0.0, 0.0, 0.0, 1.0, -0.0, 0.0, -0.0, zero];
        let channels = [binding(
            21,
            AnimationTargetAuthoring::NodeRotation(NodeLocalId::new(0)),
            0,
        )];
        let curves = [linear_curve(0, AnimationCurveKind::Rotation, &values)];
        let time_tracks: [&[f64]; 1] = [&[0.0, 1.0]];
        assert!(matches!(
            semantic_error(AnimationAuthoringBatch::new(
                &clips,
                &channels,
                &curves,
                &time_tracks
            )),
            AnimationAuthoringSemanticError::ZeroLengthQuaternion {
                clip: 0,
                channel: 0,
                sample: 1,
            }
        ));
    }
    for component in 0..4 {
        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut values = [0.0, 0.0, 0.0, 1.0, -0.0, 0.0, -0.0, 0.0];
            values[4 + component] = invalid;
            let channels = [binding(
                21,
                AnimationTargetAuthoring::NodeRotation(NodeLocalId::new(0)),
                0,
            )];
            let curves = [linear_curve(0, AnimationCurveKind::Rotation, &values)];
            let time_tracks: [&[f64]; 1] = [&[0.0, 1.0]];
            assert!(matches!(
                semantic_error(AnimationAuthoringBatch::new(&clips, &channels, &curves, &time_tracks)),
                AnimationAuthoringSemanticError::NonFiniteSample {
                    clip: 0,
                    channel: 0,
                    part: AnimationSamplePart::Values,
                    sample: 1,
                    component: actual,
                } if actual == component
            ));
        }
    }
}

#[test]
fn nonfinite_morph_coordinates_use_actual_definitions_and_invalid_shape_stays_typed() {
    with_fixture(|_, authored_node_count, geometry, deformation| {
        let clips = [clip(11, 0, 1)];
        let values = [0.0, 0.0, 0.0, 0.0, f32::NAN, 0.0];
        let channels = [binding(
            29,
            AnimationTargetAuthoring::MeshInstanceMorphWeights(1),
            0,
        )];
        let curves = [linear_curve(0, AnimationCurveKind::MorphWeights, &values)];
        let time_tracks: [&[f64]; 1] = [&[0.0, 1.0]];
        let result = measure(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &time_tracks,
        ))
        .build(
            authored_node_count,
            geometry,
            deformation,
            &mut Control::default(),
        );
        assert!(matches!(
            result,
            Err(AnimationStorageBuildError::Semantic(
                AnimationAuthoringSemanticError::NonFiniteSample {
                    clip: 0,
                    channel: 0,
                    part: AnimationSamplePart::Values,
                    sample: 1,
                    component: 1
                }
            ))
        ));
        let values = [0.0, 0.0, 0.0, f32::NAN];
        let channels = [binding(
            29,
            AnimationTargetAuthoring::MeshInstanceMorphWeights(1),
            0,
        )];
        let curves = [linear_curve(0, AnimationCurveKind::MorphWeights, &values)];
        let time_tracks: [&[f64]; 1] = [&[0.0, 1.0]];
        let result = measure(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &time_tracks,
        ))
        .build(
            authored_node_count,
            geometry,
            deformation,
            &mut Control::default(),
        );
        assert!(matches!(
            result,
            Err(AnimationStorageBuildError::Semantic(
                AnimationAuthoringSemanticError::ValueShape {
                    clip: 0,
                    channel: 0,
                    expected: 6,
                    actual: 4
                }
            ))
        ));
    });
    let clips = [clip(11, 0, 1)];
    let channels = [binding(
        29,
        AnimationTargetAuthoring::MeshInstanceMorphWeights(0),
        0,
    )];
    let curves = [linear_curve(
        0,
        AnimationCurveKind::MorphWeights,
        &[f32::NAN],
    )];
    let time_tracks: [&[f64]; 1] = [&[0.0]];
    assert!(matches!(
        semantic_error(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &time_tracks
        )),
        AnimationAuthoringSemanticError::MeshInstanceTargetOutOfRange {
            clip: 0,
            channel: 0,
            mesh_instance: 0,
            mesh_instance_count: 0
        }
    ));
    let limits = SceneValidationLimits::default();
    let mut authoring = AuthoringControl;
    let authored_node_count = 1;
    let meshes = [GeometryLogicalMeshAuthoring::new(AuthoringRange::new(0, 1))];
    let primitives = [GeometryPrimitiveAuthoring::new(
        GeometryTopologyAuthoring::Points,
        Presence::Absent,
        crate::MaterialAssignment::Unspecified,
        AuthoringRange::new(0, 0),
    )];
    let instances = [GeometryMeshInstanceAuthoring::new(
        NodeLocalId::new(0),
        LogicalMeshLocalId::new(0),
    )];
    let geometry = retain_geometry(
        GeometryAuthoringBatch::new(&meshes, &primitives, &mut [], &instances),
        authored_node_count,
        limits,
    );
    for target_count in [0, 2] {
        let definitions = (0..target_count)
            .map(|identity| {
                MorphTargetDefinitionAuthoring::new(
                    MorphTargetIdentity::new(identity),
                    Presence::Absent,
                )
            })
            .collect::<Vec<_>>();
        let weights = vec![0.0; target_count as usize];
        let logical = [LogicalMorphAuthoring::new(
            AuthoringRange::new(0, target_count),
            &weights,
        )];
        let targets = vec![PrimitiveMorphTargetAuthoring::new(&[]); target_count as usize];
        let primitives = [PrimitiveDeformationAuthoring::new(
            Presence::Absent,
            &targets,
        )];
        let instances = [MeshInstanceDeformationAuthoring::new(
            Presence::Absent,
            Presence::Absent,
        )];
        let deformation = DeformationConstruction::measure(
            DeformationAuthoringBatch::new(&[], &definitions, &logical, &primitives, &instances),
            &geometry,
            authored_node_count,
            limits,
            &mut authoring,
        )
        .unwrap()
        .build(&mut Control::default())
        .unwrap()
        .0;
        let (curves, time_tracks): (_, [&[f64]; 1]) = if target_count == 0 {
            (curves, time_tracks)
        } else {
            (
                [AnimationCurveAuthoring::new(
                    0,
                    AnimationCurveKind::MorphWeights,
                    AnimationInterpolation::CubicSpline,
                    &[0.0; 4],
                    Presence::Present(&[0.0; 4]),
                    Presence::Present(&[0.0, 0.0, 0.0, f32::INFINITY]),
                )],
                [&[0.0, 1.0]],
            )
        };
        let result = measure(AnimationAuthoringBatch::new(
            &clips,
            &channels,
            &curves,
            &time_tracks,
        ))
        .build(
            authored_node_count,
            &geometry,
            &deformation,
            &mut Control::default(),
        );
        if target_count == 0 {
            assert!(matches!(
                result,
                Err(AnimationStorageBuildError::Semantic(
                    AnimationAuthoringSemanticError::MorphTargetWidthZero {
                        clip: 0,
                        channel: 0,
                        mesh_instance: 0
                    }
                ))
            ));
        } else {
            assert!(matches!(
                result,
                Err(AnimationStorageBuildError::Semantic(
                    AnimationAuthoringSemanticError::NonFiniteSample {
                        clip: 0,
                        channel: 0,
                        part: AnimationSamplePart::OutTangents,
                        sample: 1,
                        component: 1
                    }
                ))
            ));
        }
    }
}

#[test]
fn nonfinite_implicit_morph_samples_keep_target_errors_before_shape_and_scalar_errors() {
    with_fixture(|_, authored_node_count, geometry, _| {
        assert_eq!(geometry.mesh_instances().len(), 2);
        let clips = [clip(7, 0, 1), clip(11, 1, 2)];
        let finite = [-0.0, 1.0];
        for mesh_instance in [1, 2] {
            for part in [
                AnimationSamplePart::Values,
                AnimationSamplePart::InTangents,
                AnimationSamplePart::OutTangents,
            ] {
                for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                    let nonfinite = [-0.0, value];
                    let channels = [
                        binding(
                            3,
                            AnimationTargetAuthoring::NodeTranslation(NodeLocalId::new(0)),
                            0,
                        ),
                        binding(
                            17,
                            AnimationTargetAuthoring::NodeScale(NodeLocalId::new(2)),
                            1,
                        ),
                        AnimationChannelAuthoring::new(
                            29,
                            AnimationTargetAuthoring::MeshInstanceMorphWeights(mesh_instance),
                            2,
                            AnimationExtrapolation::Repeat,
                            AnimationExtrapolation::Linear,
                        ),
                    ];
                    let curves = [
                        linear_curve(0, AnimationCurveKind::Translation, &[0.0; 3]),
                        linear_curve(1, AnimationCurveKind::Scale, &[1.0; 3]),
                        AnimationCurveAuthoring::new(
                            2,
                            AnimationCurveKind::MorphWeights,
                            AnimationInterpolation::CubicSpline,
                            if part == AnimationSamplePart::Values {
                                &nonfinite
                            } else {
                                &finite
                            },
                            Presence::Present(if part == AnimationSamplePart::InTangents {
                                &nonfinite
                            } else {
                                &finite
                            }),
                            Presence::Present(if part == AnimationSamplePart::OutTangents {
                                &nonfinite
                            } else {
                                &finite
                            }),
                        ),
                    ];
                    let time_tracks: [&[f64]; 3] = [&[0.0], &[0.0], &[0.0, 1.0]];
                    let result = measure(AnimationAuthoringBatch::new(
                        &clips,
                        &channels,
                        &curves,
                        &time_tracks,
                    ))
                    .build(
                        authored_node_count,
                        geometry,
                        &EMPTY_DEFORMATION_READ,
                        &mut Control::default(),
                    );
                    if mesh_instance == 1 {
                        assert!(matches!(
                            result,
                            Err(AnimationStorageBuildError::Semantic(
                                AnimationAuthoringSemanticError::MorphTargetWidthZero {
                                    clip: 1,
                                    channel: 1,
                                    mesh_instance: 1,
                                }
                            ))
                        ));
                    } else {
                        assert!(matches!(
                            result,
                            Err(AnimationStorageBuildError::Semantic(
                                AnimationAuthoringSemanticError::MeshInstanceTargetOutOfRange {
                                    clip: 1,
                                    channel: 1,
                                    mesh_instance: 2,
                                    mesh_instance_count: 2,
                                }
                            ))
                        ));
                    }
                }
            }
        }
    });
}

#[test]
fn scalar_denial_precedes_observation_and_semantic_failure_completes_its_action() {
    let source = [1.0, f32::NAN, 3.0];
    let site = CurveWriteSite {
        clip: 7,
        channel: 2,
        target: StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1)),
        kind: AnimationCurveKind::Translation,
        key_count: 1,
        value_count: source.len(),
    };
    with_empty_targets(|_, geometry, deformation| {
        let plan = capacity::<f32>(3).unwrap();
        let mut output = allocate::<f32, Interrupted>(plan).unwrap();
        let mut control = Control {
            reject_before: Some(1),
            ..Control::default()
        };
        assert!(matches!(
            write_samples(
                &mut output,
                plan,
                site,
                AnimationSamplePart::Values,
                &source,
                geometry,
                deformation,
                &mut control
            ),
            Err(AnimationStorageBuildError::Storage(
                TypedStorageBuildError::Control(Interrupted(1))
            ))
        ));
        assert_eq!(output, [1.0]);
        assert_eq!(control.completed, 1);
        let mut output = allocate::<f32, Interrupted>(plan).unwrap();
        let mut control = Control::default();
        assert!(matches!(
            write_samples(
                &mut output,
                plan,
                site,
                AnimationSamplePart::Values,
                &source,
                geometry,
                deformation,
                &mut control
            ),
            Err(AnimationStorageBuildError::Semantic(
                AnimationAuthoringSemanticError::NonFiniteSample {
                    clip: 7,
                    channel: 2,
                    part: AnimationSamplePart::Values,
                    sample: 0,
                    component: 1
                }
            ))
        ));
        assert_eq!(output, [1.0]);
        assert_eq!(control.completed, 2);
    });
}
