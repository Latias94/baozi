use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::animation::{AnimationExtrapolation, AnimationTimeDomain};
use crate::canonical_scene::store::typed_storage::animation::{
    StoredAnimationChannel, StoredAnimationClip, StoredAnimationTarget, StoredMeshInstanceIndex,
};
use crate::canonical_scene::store::typed_storage::{StoredNodeIndex, TableRange, TextRange};
use crate::{Axis, FrontFaceWinding, Handedness, SceneSpace, TargetSpace};

#[derive(Default)]
struct Control {
    completed: u64,
    attempted: u64,
    string_completed: u64,
    reject_before: Option<u64>,
    panic_before: Option<u64>,
}

impl Control {
    fn execute<R>(&mut self, string: bool, action: impl FnOnce() -> R) -> Result<R, u64> {
        self.attempted += 1;
        if self.reject_before == Some(self.completed) {
            return Err(self.completed);
        }
        if self.panic_before == Some(self.completed) {
            // Bypass the global panic hook so allocation probes count the caught
            // payload and partial buffers, not test-output capture allocations.
            std::panic::resume_unwind(Box::new(self.completed));
        }
        let result = action();
        self.completed += 1;
        self.string_completed += u64::from(string);
        Ok(result)
    }
}

impl TypedStorageBuildControl for Control {
    type Error = u64;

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

fn target_conversion(
    handedness: Handedness,
    up: Axis,
    front: Axis,
    units: f64,
    winding: FrontFaceWinding,
) -> SpaceConversion {
    SpaceConversion::try_new(
        &SceneSpace::STANDARD_TARGET,
        TargetSpace::try_new(handedness, up, front, units, winding).unwrap(),
        None,
    )
    .unwrap()
}

fn mixed_conversion() -> SpaceConversion {
    // From standard source to this basis: Q(x,y,z)=(-z,x,y), det(Q)=-1, s=2.
    // Rotation xyzw uses (z,-x,-y,w); scale uses (z,x,y).
    target_conversion(
        Handedness::Left,
        Axis::PositiveZ,
        Axis::PositiveX,
        0.5,
        FrontFaceWinding::CounterClockwise,
    )
}

fn units_conversion(units: f64) -> SpaceConversion {
    target_conversion(
        Handedness::Right,
        Axis::PositiveY,
        Axis::NegativeZ,
        units,
        FrontFaceWinding::CounterClockwise,
    )
}

fn empty() -> AnimationStorage {
    AnimationStorage {
        clips: Vec::new(),
        channels: Vec::new(),
        curves: Vec::new(),
        time_tracks: Vec::new(),
        times: Vec::new(),
        values: Vec::new(),
        in_tangents: Vec::new(),
        out_tangents: Vec::new(),
        names: Vec::new(),
    }
}

fn one_channel(
    target: StoredAnimationTarget,
    interpolation: AnimationInterpolation,
    times: &[f64],
    values: &[f32],
    input: Option<&[f32]>,
    output: Option<&[f32]>,
) -> AnimationStorage {
    AnimationStorage {
        clips: vec![StoredAnimationClip {
            source_index: 17,
            name: None,
            duration: -0.0,
            time_domain: AnimationTimeDomain::Ticks { rate: None },
            channels: TableRange::new(0, 1),
        }],
        channels: vec![StoredAnimationChannel {
            source_index: 29,
            target,
            curve: 0,
            pre_extrapolation: AnimationExtrapolation::SourceDefault,
            post_extrapolation: AnimationExtrapolation::Repeat,
        }],
        curves: vec![StoredAnimationCurve {
            time_track: 0,
            first_channel: 0,
            kind: target.kind(),
            interpolation,
            values: TableRange::new(0, values.len()),
            in_tangents: input.map(|values| TableRange::new(0, values.len())),
            out_tangents: output.map(|values| TableRange::new(0, values.len())),
        }],
        time_tracks: vec![TableRange::new(0, times.len())],
        times: times.to_vec(),
        values: values.to_vec(),
        in_tangents: input.unwrap_or(&[]).to_vec(),
        out_tangents: output.unwrap_or(&[]).to_vec(),
        names: Vec::new(),
    }
}

fn mixed() -> AnimationStorage {
    let targets = [
        StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1)),
        StoredAnimationTarget::NodeRotation(StoredNodeIndex(2)),
        StoredAnimationTarget::NodeScale(StoredNodeIndex(1)),
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(1)),
        StoredAnimationTarget::NodeTranslation(StoredNodeIndex(3)),
        StoredAnimationTarget::NodeRotation(StoredNodeIndex(3)),
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(0)),
    ];
    let time_ranges = [(0, 2), (2, 2), (4, 2), (6, 2), (8, 1), (9, 2), (11, 1)];
    let value_ranges = [(0, 6), (6, 8), (14, 6), (20, 4), (24, 3), (27, 8), (35, 5)];
    let extrapolations = [
        AnimationExtrapolation::SourceDefault,
        AnimationExtrapolation::Constant,
        AnimationExtrapolation::Linear,
        AnimationExtrapolation::Repeat,
    ];
    let channels = (0..targets.len())
        .map(|index| StoredAnimationChannel {
            source_index: [4, 8, 15, 42, 90, 125, 150][index],
            target: targets[index],
            curve: index as u32,
            pre_extrapolation: extrapolations[index % 4],
            post_extrapolation: extrapolations[(index + 1) % 4],
        })
        .collect();
    let curves = (0..targets.len())
        .map(|index| {
            let (value_start, value_count) = value_ranges[index];
            let tangent = (index < 4).then_some(TableRange::new(value_start, value_count));
            StoredAnimationCurve {
                time_track: index as u32,
                first_channel: index as u32,
                kind: targets[index].kind(),
                interpolation: match index {
                    0..=3 => AnimationInterpolation::CubicSpline,
                    4 | 6 => AnimationInterpolation::Step,
                    _ => AnimationInterpolation::Linear,
                },
                values: TableRange::new(value_start, value_count),
                in_tangents: tangent,
                out_tangents: tangent,
            }
        })
        .collect();
    AnimationStorage {
        clips: vec![
            StoredAnimationClip {
                source_index: 3,
                name: Some(TextRange(TableRange::new(0, 3))),
                duration: f64::from_bits(1.0_f64.to_bits() + 1),
                time_domain: AnimationTimeDomain::Seconds,
                channels: TableRange::new(0, 2),
            },
            StoredAnimationClip {
                source_index: 9,
                name: Some(TextRange(TableRange::new(3, 0))),
                duration: -0.0,
                time_domain: AnimationTimeDomain::Frames {
                    rate: f64::from_bits(24.0_f64.to_bits() + 1),
                },
                channels: TableRange::new(2, 1),
            },
            StoredAnimationClip {
                source_index: 40,
                name: None,
                duration: 0.25,
                time_domain: AnimationTimeDomain::Ticks {
                    rate: Some(f64::from_bits(60.0_f64.to_bits() + 1)),
                },
                channels: TableRange::new(3, 1),
            },
            StoredAnimationClip {
                source_index: 100,
                name: Some(TextRange(TableRange::new(3, 3))),
                duration: 4.0,
                time_domain: AnimationTimeDomain::Ticks { rate: None },
                channels: TableRange::new(4, 3),
            },
            StoredAnimationClip {
                source_index: 150,
                name: None,
                duration: 0.0,
                time_domain: AnimationTimeDomain::Seconds,
                channels: TableRange::new(7, 0),
            },
        ],
        channels,
        curves,
        time_tracks: time_ranges
            .into_iter()
            .map(|(start, count)| TableRange::new(start, count))
            .collect(),
        times: vec![
            -2.5,
            f64::from_bits(2.0_f64.to_bits() + 1),
            -0.0,
            f64::from_bits(1),
            16_777_217.0,
            16_777_217.5,
            -100.25,
            f64::from_bits(1.0_f64.to_bits() + 1),
            1e100,
            -1e100,
            1e100,
            -f64::from_bits(1),
        ],
        values: vec![
            1.0,
            -2.0,
            3.0,
            -0.0,
            f32::from_bits(1),
            -4.0,
            0.5,
            -0.5,
            -0.5,
            0.5,
            -0.5,
            0.5,
            0.5,
            -0.5,
            -2.0,
            0.0,
            3.0,
            4.0,
            -5.0,
            -0.0,
            -0.0,
            0.25,
            -2.0,
            3.0,
            2.0,
            4.0,
            8.0,
            0.0,
            -0.0,
            0.0,
            1.0,
            -0.0,
            0.0,
            -0.0,
            -1.0,
            f32::MAX,
            f32::from_bits(1),
            -0.0,
            -3.0,
            4.0,
        ],
        in_tangents: vec![
            5.0,
            6.0,
            -7.0,
            0.0,
            -0.0,
            0.0,
            2.0,
            -3.0,
            4.0,
            5.0,
            -0.0,
            0.0,
            -0.0,
            0.0,
            2.0,
            -3.0,
            4.0,
            0.0,
            -0.0,
            0.0,
            f32::from_bits(1),
            -0.0,
            4.0,
            -5.0,
        ],
        out_tangents: vec![
            -8.0, 9.0, 10.0, -1.0, 2.0, -3.0, 0.0, -0.0, 0.0, -0.0, -7.0, 11.0, -13.0, 17.0, -6.0,
            7.0, 8.0, -9.0, 10.0, -11.0, 0.0, -0.0, 6.0, -7.0,
        ],
        names: "mix\u{732b}".as_bytes().to_vec(),
    }
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

fn time_bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|value| value.to_bits()).collect()
}

#[test]
fn mixed_curves_have_hand_expected_values_derivatives_and_unchanged_time_and_row_bits() {
    let source = mixed();
    let mut preflight = Control::default();
    let plan = AnimationSpacePlan::try_new(&source, mixed_conversion(), &mut preflight).unwrap();
    assert_eq!(preflight.completed, 95); // 7 curves + 40 values + 24 input + 24 output.
    assert!(plan.changes_storage());
    assert_eq!(plan.name_bytes(), 6);
    assert_eq!(
        plan.capacities().unwrap().map(|p| p.desired_capacity()),
        [5, 7, 7, 7, 12, 40, 24, 24, 6]
    );
    let mut build = Control::default();
    let actual = plan.materialize(&mut build).unwrap().0;
    assert_eq!(build.completed, 132);
    assert_eq!(build.attempted, 132);
    assert_eq!(build.string_completed, 6);
    assert_eq!(
        bits(&actual.values),
        bits(&[
            -6.0,
            2.0,
            -4.0,
            8.0,
            -0.0,
            f32::from_bits(2),
            -0.5,
            -0.5,
            0.5,
            0.5,
            0.5,
            0.5,
            -0.5,
            -0.5,
            3.0,
            -2.0,
            0.0,
            -0.0,
            4.0,
            -5.0,
            -0.0,
            0.25,
            -2.0,
            3.0,
            -16.0,
            4.0,
            8.0,
            0.0,
            -0.0,
            0.0,
            1.0,
            -0.0,
            0.0,
            -0.0,
            -1.0,
            f32::MAX,
            f32::from_bits(1),
            -0.0,
            -3.0,
            4.0,
        ])
    );
    assert_eq!(
        bits(&actual.in_tangents),
        bits(&[
            14.0,
            10.0,
            12.0,
            -0.0,
            0.0,
            -0.0,
            4.0,
            -2.0,
            3.0,
            5.0,
            -0.0,
            0.0,
            -0.0,
            0.0,
            4.0,
            2.0,
            -3.0,
            0.0,
            0.0,
            -0.0,
            f32::from_bits(1),
            -0.0,
            4.0,
            -5.0,
        ])
    );
    assert_eq!(
        bits(&actual.out_tangents),
        bits(&[
            -20.0, -16.0, 18.0, 6.0, -2.0, 4.0, 0.0, -0.0, 0.0, -0.0, -13.0, 7.0, -11.0, 17.0, 8.0,
            -6.0, 7.0, -11.0, -9.0, 10.0, 0.0, -0.0, 6.0, -7.0,
        ])
    );
    assert_eq!(time_bits(&actual.times), time_bits(&source.times));
    assert_eq!(actual.times[1].to_bits(), 2.0_f64.to_bits() + 1);
    assert_eq!(actual.times[2].to_bits(), (-0.0_f64).to_bits());
    assert_eq!(actual.times[3].to_bits(), 1);
    assert_eq!(&actual.times[4..6], &[16_777_217.0, 16_777_217.5]);
    assert_eq!(actual.times[8], 1e100);
    assert_eq!(actual.times[9], -1e100);
    assert_eq!(actual.times[11].to_bits(), (-f64::from_bits(1)).to_bits());
    assert_eq!(actual.clips[0].duration.to_bits(), 1.0_f64.to_bits() + 1);
    assert_eq!(actual.clips[1].duration.to_bits(), (-0.0_f64).to_bits());
    let AnimationTimeDomain::Frames { rate } = actual.clips[1].time_domain else {
        panic!("frame domain was changed");
    };
    assert_eq!(rate.to_bits(), 24.0_f64.to_bits() + 1);
    let AnimationTimeDomain::Ticks { rate: Some(rate) } = actual.clips[2].time_domain else {
        panic!("declared tick rate was changed");
    };
    assert_eq!(rate.to_bits(), 60.0_f64.to_bits() + 1);
    assert_eq!(
        actual.clips[3].time_domain,
        AnimationTimeDomain::Ticks { rate: None }
    );
    assert_eq!(actual.names, "mix\u{732b}".as_bytes());
    assert_eq!(actual.clips[1].name.unwrap().get(&actual.names), Some(""));
    assert!(actual.clips[2].name.is_none());
    for (source, actual) in source.clips.iter().zip(&actual.clips) {
        assert_eq!(source.source_index, actual.source_index);
        assert_eq!(source.name, actual.name);
        assert_eq!(source.channels, actual.channels);
        assert_eq!(source.duration.to_bits(), actual.duration.to_bits());
        assert_eq!(source.time_domain, actual.time_domain);
    }
    for (source, actual) in source.channels.iter().zip(&actual.channels) {
        assert_eq!(source.source_index, actual.source_index);
        assert_eq!(source.target, actual.target);
        assert_eq!(source.curve, actual.curve);
        assert_eq!(source.pre_extrapolation, actual.pre_extrapolation);
        assert_eq!(source.post_extrapolation, actual.post_extrapolation);
    }
    assert_eq!(source.time_tracks, actual.time_tracks);
    for (source, actual) in source.curves.iter().zip(&actual.curves) {
        assert_eq!(source.time_track, actual.time_track);
        assert_eq!(source.first_channel, actual.first_channel);
        assert_eq!(source.kind, actual.kind);
        assert_eq!(source.interpolation, actual.interpolation);
        assert_eq!(source.values, actual.values);
        assert_eq!(source.in_tangents, actual.in_tangents);
        assert_eq!(source.out_tangents, actual.out_tangents);
    }
}

#[test]
fn conversion_keeps_shared_curves_and_times_and_reports_the_first_binding() {
    let mut source = one_channel(
        StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1)),
        AnimationInterpolation::CubicSpline,
        &[0.5],
        &[1.0, 2.0, 3.0],
        Some(&[1.0, 0.0, 0.0]),
        Some(&[0.0, 2.0, 0.0]),
    );
    let first = source.channels[0];
    for (node, curve) in [(2, 0), (3, 1), (4, 1)] {
        source.channels.push(StoredAnimationChannel {
            source_index: 29 + node,
            target: StoredAnimationTarget::NodeTranslation(StoredNodeIndex(node)),
            curve,
            pre_extrapolation: AnimationExtrapolation::Constant,
            ..first
        });
    }
    source.clips[0].channels = TableRange::new(0, 4);
    source.curves.push(StoredAnimationCurve {
        time_track: 0,
        first_channel: 2,
        kind: AnimationCurveKind::Translation,
        interpolation: AnimationInterpolation::Linear,
        values: TableRange::new(3, 3),
        in_tangents: None,
        out_tangents: None,
    });
    source.values.extend_from_slice(&[4.0, 5.0, 6.0]);

    let conversion = units_conversion(0.5);
    let mut control = Control::default();
    let plan = AnimationSpacePlan::try_new(&source, conversion, &mut control).unwrap();
    assert_eq!(control.completed, 14);
    assert!(plan.changes_storage());
    let actual = plan.materialize(&mut Control::default()).unwrap().0;
    assert_eq!(
        actual
            .channels
            .iter()
            .map(|row| row.curve)
            .collect::<Vec<_>>(),
        [0, 0, 1, 1]
    );
    assert_eq!(
        actual.channels[1].pre_extrapolation,
        AnimationExtrapolation::Constant
    );
    assert_eq!(actual.curves.len(), 2);
    assert!(actual.curves.iter().all(|curve| curve.time_track == 0));
    assert_eq!(actual.time_tracks, [TableRange::new(0, 1)]);
    assert_eq!(actual.times, [0.5]);
    assert_eq!(actual.values, [2.0, 4.0, 6.0, 8.0, 10.0, 12.0]);
    assert_eq!(actual.in_tangents, [2.0, 0.0, 0.0]);
    assert_eq!(actual.out_tangents, [0.0, 4.0, 0.0]);

    source.values[5] = f32::MAX;
    assert!(matches!(
        AnimationSpacePlan::try_new(&source, conversion, &mut Control::default()),
        Err(AnimationSpacePlanError::Numeric {
            channel: 2,
            part: SceneAnimationSamplePart::Values,
            key: 0,
            source: NumericConversionError::NonFiniteOutput,
        }),
    ));
}

#[test]
fn reflection_maps_quaternion_values_and_arbitrary_vec4_derivatives_without_hemisphere_fixes() {
    let source = one_channel(
        StoredAnimationTarget::NodeRotation(StoredNodeIndex(1)),
        AnimationInterpolation::CubicSpline,
        &[-10.0, 10.0],
        &[0.5, 0.5, -0.5, 0.5, -0.5, -0.5, 0.5, -0.5],
        Some(&[2.0, -3.0, 4.0, -5.0, 0.0, -0.0, 0.0, -0.0]),
        Some(&[-7.0, 11.0, 13.0, 17.0, -0.0, 0.0, -0.0, 0.0]),
    );
    // Q=(-x,y,z); det(Q)Q=(x,-y,-z). The unit factor is deliberately enormous.
    let conversion = target_conversion(
        Handedness::Left,
        Axis::PositiveY,
        Axis::NegativeZ,
        1e-100,
        FrontFaceWinding::CounterClockwise,
    );
    let plan = AnimationSpacePlan::try_new(&source, conversion, &mut Control::default()).unwrap();
    let actual = plan.materialize(&mut Control::default()).unwrap().0;
    assert_eq!(
        bits(&actual.values),
        bits(&[0.5, -0.5, 0.5, 0.5, -0.5, 0.5, -0.5, -0.5,])
    );
    assert_eq!(
        bits(&actual.in_tangents),
        bits(&[2.0, 3.0, -4.0, -5.0, 0.0, 0.0, -0.0, -0.0,])
    );
    assert_eq!(
        bits(&actual.out_tangents),
        bits(&[-7.0, -11.0, -13.0, 17.0, -0.0, -0.0, 0.0, 0.0,])
    );
    assert_eq!(actual.values[7], -0.5);
    assert_eq!(actual.in_tangents[3], -5.0);
    assert_eq!(actual.out_tangents[3], 17.0);
}

#[test]
fn unchanged_storage_depends_on_actual_bits_and_identity_or_winding_only_preserves_every_stream() {
    let source = mixed();
    let winding_only = target_conversion(
        Handedness::Right,
        Axis::PositiveY,
        Axis::NegativeZ,
        1.0,
        FrontFaceWinding::Clockwise,
    );
    for conversion in [units_conversion(1.0), winding_only] {
        let plan =
            AnimationSpacePlan::try_new(&source, conversion, &mut Control::default()).unwrap();
        assert!(!plan.changes_storage());
        let actual = plan.materialize(&mut Control::default()).unwrap().0;
        assert_eq!(bits(&actual.values), bits(&source.values));
        assert_eq!(bits(&actual.in_tangents), bits(&source.in_tangents));
        assert_eq!(bits(&actual.out_tangents), bits(&source.out_tangents));
        assert_eq!(time_bits(&actual.times), time_bits(&source.times));
    }
    for target in [
        StoredAnimationTarget::NodeScale(StoredNodeIndex(1)),
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(0)),
    ] {
        let source = one_channel(
            target,
            AnimationInterpolation::CubicSpline,
            &[100.0],
            &[2.0, 2.0, 2.0],
            Some(&[-3.0, -3.0, -3.0]),
            Some(&[4.0, 4.0, 4.0]),
        );
        let plan =
            AnimationSpacePlan::try_new(&source, mixed_conversion(), &mut Control::default())
                .unwrap();
        assert!(!plan.changes_storage());
    }
    for (target, values) in [
        (
            StoredAnimationTarget::NodeRotation(StoredNodeIndex(1)),
            &[0.0, -0.0, 0.0, 1.0][..],
        ),
        (
            StoredAnimationTarget::NodeScale(StoredNodeIndex(1)),
            &[-2.0, 0.0, f32::MAX][..],
        ),
        (
            StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(0)),
            &[f32::MAX, f32::from_bits(1), -0.0][..],
        ),
    ] {
        let source = one_channel(
            target,
            AnimationInterpolation::Step,
            &[0.0],
            values,
            None,
            None,
        );
        let plan =
            AnimationSpacePlan::try_new(&source, units_conversion(1e-100), &mut Control::default())
                .unwrap();
        assert!(!plan.changes_storage());
        let actual = plan.materialize(&mut Control::default()).unwrap().0;
        assert_eq!(bits(&actual.values), bits(values));
    }
    let source = one_channel(
        StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1)),
        AnimationInterpolation::Step,
        &[0.0],
        &[0.0, -0.0, 0.0],
        None,
        None,
    );
    let units =
        AnimationSpacePlan::try_new(&source, units_conversion(0.5), &mut Control::default())
            .unwrap();
    assert!(!units.changes_storage());
    let reflected =
        AnimationSpacePlan::try_new(&source, mixed_conversion(), &mut Control::default()).unwrap();
    assert!(
        reflected.changes_storage(),
        "zero sign changes still require rewriting bits"
    );
}

#[test]
fn numeric_failures_locate_channel_stream_and_key_in_values_and_both_derivative_pools() {
    for part in [
        SceneAnimationSamplePart::Values,
        SceneAnimationSamplePart::InTangents,
        SceneAnimationSamplePart::OutTangents,
    ] {
        for (invalid, units, expected) in [
            (f32::MAX, 0.5, NumericConversionError::NonFiniteOutput),
            (
                f32::from_bits(1),
                2.0,
                NumericConversionError::UnderflowToZero,
            ),
        ] {
            let mut source = mixed();
            source.values[4] = 1.0; // Avoid an earlier subnormal translation underflow.
            match part {
                SceneAnimationSamplePart::Values => source.values[3] = invalid,
                SceneAnimationSamplePart::InTangents => source.in_tangents[3] = invalid,
                SceneAnimationSamplePart::OutTangents => source.out_tangents[3] = invalid,
            }
            assert!(matches!(
                AnimationSpacePlan::try_new(&source, units_conversion(units), &mut Control::default()),
                Err(AnimationSpacePlanError::Numeric { channel: 0, part: actual, key: 1, source })
                    if actual == part && source == expected
            ));
        }
    }
    let mut source = mixed();
    source.out_tangents[13] = f32::INFINITY; // Rotation derivative w at key 1.
    assert!(matches!(
        AnimationSpacePlan::try_new(&source, mixed_conversion(), &mut Control::default()),
        Err(AnimationSpacePlanError::Numeric {
            channel: 1,
            part: SceneAnimationSamplePart::OutTangents,
            key: 1,
            source: NumericConversionError::NonFiniteOutput,
        })
    ));
}

#[test]
fn rotation_samples_are_admitted_while_finite_extreme_derivatives_remain_unscaled() {
    let mut source = one_channel(
        StoredAnimationTarget::NodeRotation(StoredNodeIndex(1)),
        AnimationInterpolation::CubicSpline,
        &[-4.0, f64::from_bits(1)],
        &[
            0.0,
            -0.0,
            0.0,
            f32::from_bits(1),
            -0.0,
            0.0,
            -0.0,
            -f32::MAX,
        ],
        Some(&[f32::MAX, 0.0, -0.0, 2.0, 0.0, -0.0, 0.0, 0.0]),
        Some(&[-f32::MAX, -0.0, 0.0, -3.0, -0.0, 0.0, -0.0, 0.0]),
    );
    let conversion = target_conversion(
        Handedness::Left,
        Axis::PositiveY,
        Axis::NegativeZ,
        1e-100,
        FrontFaceWinding::CounterClockwise,
    );
    let plan = AnimationSpacePlan::try_new(&source, conversion, &mut Control::default()).unwrap();
    let actual = plan.materialize(&mut Control::default()).unwrap().0;
    for tuple in actual.values.as_chunks::<4>().0 {
        assert!(Quat::from_xyzw(tuple[0], tuple[1], tuple[2], tuple[3]).is_admissible_rotation());
    }
    assert_eq!(
        bits(&actual.values),
        bits(&[
            0.0,
            0.0,
            -0.0,
            f32::from_bits(1),
            -0.0,
            -0.0,
            0.0,
            -f32::MAX
        ]),
    );
    assert_eq!(
        bits(&actual.in_tangents),
        bits(&[f32::MAX, -0.0, 0.0, 2.0, 0.0, 0.0, -0.0, 0.0]),
    );
    assert_eq!(
        bits(&actual.out_tangents),
        bits(&[-f32::MAX, 0.0, -0.0, -3.0, -0.0, -0.0, 0.0, 0.0]),
    );

    for component_bits in [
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
            let w = f32::from_bits(component_bits) * sign;
            source.values[7] = w;
            let before = bits(&source.values);
            let plan =
                AnimationSpacePlan::try_new(&source, conversion, &mut Control::default()).unwrap();
            let actual = plan.materialize(&mut Control::default()).unwrap().0;
            assert_eq!(
                bits(&actual.values),
                bits(&[0.0, 0.0, -0.0, f32::from_bits(1), -0.0, -0.0, 0.0, w]),
            );
            assert_eq!(bits(&source.values), before);
        }
    }
    for component_bits in [
        0x3f35_02a2,
        0x3f35_02a3,
        0x3f35_0744,
        0x3f35_0745,
        0x3f35_07c8,
    ] {
        for sign in [1.0, -1.0] {
            let a = f32::from_bits(component_bits) * sign;
            source.values[4..8].copy_from_slice(&[-0.0, 0.0, a, a]);
            let before = bits(&source.values);
            let plan =
                AnimationSpacePlan::try_new(&source, conversion, &mut Control::default()).unwrap();
            let actual = plan.materialize(&mut Control::default()).unwrap().0;
            // This reflection has det(Q)Q=diag(1,-1,-1) for quaternion xyz.
            assert_eq!(
                bits(&actual.values[4..8]),
                [-0.0, -0.0, -a, a].map(f32::to_bits),
            );
            assert_eq!(bits(&source.values), before);
        }
    }
    for zero in [0.0, -0.0] {
        source.values[4..8].copy_from_slice(&[-0.0, 0.0, -0.0, zero]);
        let before = bits(&source.values);
        assert!(matches!(
            AnimationSpacePlan::try_new(&source, conversion, &mut Control::default()),
            Err(AnimationSpacePlanError::Numeric {
                channel: 0,
                part: SceneAnimationSamplePart::Values,
                key: 1,
                source: NumericConversionError::InvalidAuthoredTransform {
                    source: crate::entity::AuthoredTransformError::ZeroLengthRotation,
                },
            })
        ));
        assert_eq!(bits(&source.values), before);
    }
}

#[test]
fn preflight_allocates_nothing_and_shape_queries_are_fixed_size() {
    let source = mixed();
    let conversion = mixed_conversion();
    let mut planned = None;
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        planned = Some(AnimationSpacePlan::try_new(&source, conversion, &mut control).unwrap());
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(allocations.bytes_total, 0);
    assert_eq!(control.completed, 95);
    let plan = planned.unwrap();
    let allocations = allocation_counter::measure(|| {
        assert_eq!(plan.name_bytes(), 6);
        assert_eq!(
            plan.capacities().unwrap().map(|p| p.desired_capacity()),
            [5, 7, 7, 7, 12, 40, 24, 24, 6]
        );
    });
    assert_eq!(allocations.count_total, 0);
    let weights = vec![-0.0; 4_096];
    let source = one_channel(
        StoredAnimationTarget::MeshInstanceMorphWeights(StoredMeshInstanceIndex(0)),
        AnimationInterpolation::Linear,
        &[-1e100],
        &weights,
        None,
        None,
    );
    let mut control = Control::default();
    let allocations = allocation_counter::measure(|| {
        let plan = AnimationSpacePlan::try_new(&source, conversion, &mut control).unwrap();
        assert!(!plan.changes_storage());
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(control.completed, 4_097);
    let mut control = Control {
        reject_before: Some(1),
        ..Control::default()
    };
    assert!(matches!(
        AnimationSpacePlan::try_new(&source, conversion, &mut control),
        Err(AnimationSpacePlanError::Control(1))
    ));
}

#[test]
fn late_preflight_interruptions_preserve_the_completed_prefix() {
    let source = mixed();
    let conversion = mixed_conversion();
    let mut control = Control {
        reject_before: Some(90),
        ..Control::default()
    };
    assert!(matches!(
        AnimationSpacePlan::try_new(&source, conversion, &mut control),
        Err(AnimationSpacePlanError::Control(90))
    ));
    assert_eq!(control.completed, 90);
    assert_eq!(control.attempted, 91);
}

#[test]
fn failed_materialization_releases_partial_output_and_preserves_the_source() {
    let source = mixed();
    let before_values = bits(&source.values);
    let before_input = bits(&source.in_tangents);
    let before_output = bits(&source.out_tangents);
    let before_times = time_bits(&source.times);
    let plan =
        AnimationSpacePlan::try_new(&source, mixed_conversion(), &mut Control::default()).unwrap();
    let mut control = Control {
        reject_before: Some(20),
        ..Control::default()
    };
    let allocations = allocation_counter::measure(|| {
        assert!(matches!(
            plan.materialize(&mut control),
            Err(TypedStorageBuildError::Control(20))
        ));
    });
    assert_eq!(control.completed, 20);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    let mut control = Control {
        panic_before: Some(110),
        ..Control::default()
    };
    let allocations = allocation_counter::measure(|| {
        let unwind = catch_unwind(AssertUnwindSafe(|| plan.materialize(&mut control)));
        assert!(unwind.is_err());
        drop(unwind);
    });
    assert_eq!(control.completed, 110);
    assert_eq!(allocations.count_current, 0);
    assert_eq!(allocations.bytes_current, 0);
    assert_eq!(bits(&source.values), before_values);
    assert_eq!(bits(&source.in_tangents), before_input);
    assert_eq!(bits(&source.out_tangents), before_output);
    assert_eq!(time_bits(&source.times), before_times);
}

#[test]
fn numeric_preflight_reports_late_derivative_failure_after_an_earlier_changed_value() {
    let source = one_channel(
        StoredAnimationTarget::NodeTranslation(StoredNodeIndex(1)),
        AnimationInterpolation::CubicSpline,
        &[0.0, 1.0],
        &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        Some(&[0.0; 6]),
        Some(&[0.0, 0.0, 0.0, 0.0, 0.0, f32::MAX]),
    );
    let conversion = units_conversion(0.5);
    assert!(matches!(
        AnimationSpacePlan::try_new(&source, conversion, &mut Control::default()),
        Err(AnimationSpacePlanError::Numeric {
            channel: 0,
            part: SceneAnimationSamplePart::OutTangents,
            key: 1,
            ..
        })
    ));
}

#[test]
fn empty_and_channel_free_owners_preserve_presence_without_inventing_payload_work() {
    let source = empty();
    let mut control = Control::default();
    let plan = AnimationSpacePlan::try_new(&source, mixed_conversion(), &mut control).unwrap();
    assert_eq!(control.completed, 0);
    assert_eq!(plan.name_bytes(), 0);
    assert!(!plan.changes_storage());
    assert_eq!(
        plan.capacities().unwrap().map(|p| p.desired_capacity()),
        [0; 9]
    );
    let allocations = allocation_counter::measure(|| {
        let actual = plan.materialize(&mut control).unwrap().0;
        assert!(actual.clips.is_empty());
        assert!(actual.channels.is_empty());
        assert!(actual.values.is_empty());
    });
    assert_eq!(allocations.count_total, 0);
    assert_eq!(control.completed, 0);

    let mut source = empty();
    source.names = b"empty".to_vec();
    source.clips.push(StoredAnimationClip {
        source_index: 9,
        name: Some(TextRange(TableRange::new(0, 5))),
        duration: -0.0,
        time_domain: AnimationTimeDomain::Ticks { rate: None },
        channels: TableRange::new(0, 0),
    });
    let plan =
        AnimationSpacePlan::try_new(&source, mixed_conversion(), &mut Control::default()).unwrap();
    assert!(!plan.changes_storage());
    let mut control = Control::default();
    let actual = plan.materialize(&mut control).unwrap().0;
    assert_eq!(control.completed, 6);
    assert_eq!(control.string_completed, 5);
    assert_eq!(actual.clips[0].duration.to_bits(), (-0.0_f64).to_bits());
    assert_eq!(actual.names, b"empty");
}
