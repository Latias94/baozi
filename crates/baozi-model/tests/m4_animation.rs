//! Core-side animation and delivery-grid checks, without exporter dependencies.
//!
//! glTF reports `gltf.animation_extrapolation` for Repeat and PingPong. USD
//! reports `usd.animation_extrapolation`, `usd.animation_clips` for extra clips,
//! and `usd.animation_interpolation` for multi-key Step curves.

use baozi_core::{
    AnimationChannel, AnimationExtrapolation, AnimationInterpolation, AnimationTarget,
    AnimationValues, EulerOrder, Mat4, NodeId, Quat, Vec3,
};
use baozi_model::csg::CsgControl;
use baozi_model::external::NoopAssetResolver;
use baozi_model::recipe::{
    AnimationTrackDef, EulerOrderDef, InstanceNode, MotionDef, OscillationChannel,
    TrackExtrapolation, TrackInterpolation, TrackValues, TransformDef,
};
use baozi_model::rig::{JointDef, SkeletonDef, SkinBindDef, WeightStrategy};
use baozi_model::{
    CompileOptions, CompiledModel, DiagnosticSeverity, ModelBudget, ModelError, ModelErrorKind,
    Recipe, RecipeBuilder, compile_recipe,
};
use serde_json::json;

const AXIS_X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
const AXIS_Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);
const AXIS_Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

fn part() -> Recipe {
    RecipeBuilder::new()
        .box_part("part", [2.0, 1.0, 3.0])
        .root(InstanceNode::new("part").named("subject"))
        .build()
        .unwrap()
}

fn compile(recipe: &Recipe) -> CompiledModel {
    build(recipe, &ModelBudget::default()).unwrap()
}

fn build(recipe: &Recipe, budget: &ModelBudget) -> Result<CompiledModel, ModelError> {
    compile_recipe(
        recipe,
        budget,
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
}

fn spin(angle_deg: f64) -> MotionDef {
    MotionDef::Spin {
        clip: None,
        target: "subject".into(),
        axis: [0.0, 0.0, 1.0],
        start_time: 0.0,
        duration: 1.0,
        start_angle_deg: 0.0,
        angle_deg,
        max_step_deg: 45.0,
        extrapolation: TrackExtrapolation::Clamp,
    }
}

fn orbit(orient_to_tangent: bool) -> MotionDef {
    MotionDef::Orbit {
        clip: None,
        target: "subject".into(),
        center: [1.0, 2.0, 3.0],
        axis: [0.0, 2.0, 0.0],
        start_time: 0.0,
        duration: 1.0,
        angle_deg: -360.0,
        orient_to_tangent,
        samples: 1,
        extrapolation: TrackExtrapolation::Clamp,
    }
}

fn oscillation(channel: OscillationChannel, amplitude: f64, phase_deg: f64) -> MotionDef {
    MotionDef::Oscillate {
        clip: None,
        target: "subject".into(),
        channel,
        amplitude,
        cycles: 1.0,
        phase_deg,
        start_time: 0.0,
        duration: 1.0,
        samples_per_cycle: 4,
        extrapolation: TrackExtrapolation::Clamp,
    }
}

fn track(values: TrackValues, interpolation: TrackInterpolation) -> AnimationTrackDef {
    AnimationTrackDef {
        clip: None,
        target: "subject".into(),
        timestamps: vec![0.0, 1.0],
        interpolation,
        values,
    }
}

fn rotation_keys(channel: &AnimationChannel) -> &[[f32; 4]] {
    let AnimationValues::Quat(values) = &channel.values else {
        panic!("expected quaternion samples");
    };
    values
}

fn sample_rotation(channel: &AnimationChannel, time: f64) -> Quat {
    let keys = rotation_keys(channel);
    match channel
        .timestamps
        .binary_search_by(|key| key.total_cmp(&time))
    {
        Ok(index) => Quat::from(keys[index]),
        Err(index) => {
            let first = Quat::from(keys[index - 1]);
            match channel.interpolation {
                AnimationInterpolation::Step => first,
                AnimationInterpolation::Slerp => {
                    let start = channel.timestamps[index - 1];
                    let end = channel.timestamps[index];
                    first.slerp(
                        Quat::from(keys[index]),
                        ((time - start) / (end - start)) as f32,
                    )
                }
                _ => panic!("unexpected rotation interpolation"),
            }
        }
    }
}

fn vector_key(channel: &AnimationChannel, time: f64) -> [f32; 3] {
    let AnimationValues::Vec3(values) = &channel.values else {
        panic!("expected vector samples");
    };
    let index = channel
        .timestamps
        .binary_search_by(|key| key.total_cmp(&time))
        .unwrap();
    values[index]
}

fn rotated(rotation: Quat, direction: Vec3) -> [f32; 3] {
    Mat4::from_trs(Vec3::ZERO, rotation, Vec3::ONE)
        .transform_vector3(direction)
        .to_array()
}

fn near(actual: [f32; 3], expected: [f32; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 2e-5, "{actual} != {expected}");
    }
}

fn assert_time_grid(channel: &AnimationChannel) {
    for &time in &channel.timestamps {
        assert!(time.is_finite());
        assert_eq!(f64::from(time as f32), time);
    }
    assert!(channel.timestamps.windows(2).all(|pair| pair[0] < pair[1]));
}

fn assert_unit_aligned(channel: &AnimationChannel) {
    let keys = rotation_keys(channel);
    for &key in keys {
        assert!((Quat::from(key).length() - 1.0).abs() < 2e-7);
    }
    for pair in keys.windows(2) {
        assert!(Quat::from(pair[0]).dot(Quat::from(pair[1])) >= 0.0);
    }
}

#[test]
fn spin_has_a_signed_trajectory_on_top_of_real_rest_trs() {
    let mut recipe = part();
    recipe.roots[0].transform = TransformDef {
        translate: [2.0, 3.0, -4.0],
        rotate_deg: [90.0, 0.0, 0.0],
        scale: [1.25, 0.5, 2.0],
    };
    recipe.motions.push(spin(-360.0));
    let model = compile(&recipe);
    let clip = &model.scene.animations[0];
    let channel = &clip.channels[0];
    assert_eq!(clip.duration, 1.0);
    assert_eq!(
        channel.timestamps,
        (0..=8).map(|key| f64::from(key) / 8.0).collect::<Vec<_>>()
    );
    assert_eq!(channel.extrapolation, AnimationExtrapolation::Clamp);
    assert_eq!(channel.interpolation, AnimationInterpolation::Slerp);
    assert_unit_aligned(channel);
    let keys = rotation_keys(channel);
    assert!(Quat::from(keys[0]).dot(Quat::from(keys[8])) < -0.999_999);

    for (time, expected) in [
        (0.0, [3.25, 3.0, -4.0]),
        (0.25, [2.0, 3.0, -5.25]),
        (0.5, [0.75, 3.0, -4.0]),
        (0.75, [2.0, 3.0, -2.75]),
    ] {
        let world = Mat4::from_trs(
            Vec3::new(2.0, 3.0, -4.0),
            sample_rotation(channel, time),
            Vec3::new(1.25, 0.5, 2.0),
        );
        near(world.transform_point3(AXIS_X).to_array(), expected);
    }
}

#[test]
fn spin_prefers_exact_dyadic_grids_and_narrows_other_times() {
    for (start, duration, expected) in [
        (0.25, 0.5, vec![0.25, 0.375, 0.5, 0.625, 0.75]),
        (
            0.1,
            0.7,
            (0..=3)
                .map(|key| f64::from((0.1 + 0.7 * f64::from(key) / 3.0) as f32))
                .collect(),
        ),
    ] {
        let mut recipe = part();
        recipe.motions.push(MotionDef::Spin {
            clip: None,
            target: "subject".into(),
            axis: [0.0, 0.0, 1.0],
            start_time: start,
            duration,
            start_angle_deg: 90.0,
            angle_deg: 90.0,
            max_step_deg: 30.0,
            extrapolation: TrackExtrapolation::Clamp,
        });
        let model = compile(&recipe);
        let clip = &model.scene.animations[0];
        let channel = &clip.channels[0];
        assert_eq!(channel.timestamps, expected);
        assert_eq!(clip.duration, *expected.last().unwrap());
        assert_time_grid(channel);
        near(
            rotated(Quat::from(rotation_keys(channel)[0]), AXIS_X),
            [0.0, 1.0, 0.0],
        );
    }
    let mut recipe = part();
    let mut motion = spin(360.0);
    let MotionDef::Spin { max_step_deg, .. } = &mut motion else {
        unreachable!()
    };
    *max_step_deg = 180.0;
    recipe.motions.push(motion);
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("max_step_deg"));

    let MotionDef::Spin { max_step_deg, .. } = &mut recipe.motions[0] else {
        unreachable!()
    };
    *max_step_deg = 90.0;
    let model = compile(&recipe);
    let channel = &model.scene.animations[0].channels[0];
    assert_eq!(channel.timestamps, [0.0, 0.25, 0.5, 0.75, 1.0]);
    assert_unit_aligned(channel);
}

#[test]
fn procedural_times_reject_f32_overflow_and_collisions() {
    for (start, duration) in [(0.0, 4e38), (16_777_216.0, 1.0), (16_777_216.0, 4.0)] {
        let mut recipe = part();
        let mut motion = spin(360.0);
        let MotionDef::Spin {
            start_time,
            duration: span,
            ..
        } = &mut motion
        else {
            unreachable!();
        };
        *start_time = start;
        *span = duration;
        recipe.motions.push(motion);
        let error = build(&recipe, &ModelBudget::default()).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.message.contains("f32"), "{error}");
    }

    let mut recipe = part();
    let mut angles = track(
        TrackValues::EulerDeg {
            order: EulerOrderDef::Xyz,
            values: vec![[0.0; 3], [1.0, 2.0, 3.0]],
        },
        TrackInterpolation::Step,
    );
    angles.timestamps = vec![16_777_216.0, 16_777_217.0];
    recipe.animations.push(angles);
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("f32"), "{error}");
}

#[test]
fn angle_tracks_expand_signed_turns_but_never_insert_step_keys() {
    for (interpolation, end, samples, quarter) in [
        (TrackInterpolation::Linear, 360.0, 9, [0.0, 1.0, 0.0]),
        (TrackInterpolation::Slerp, -360.0, 9, [0.0, -1.0, 0.0]),
        (TrackInterpolation::Step, 450.0, 2, [1.0, 0.0, 0.0]),
    ] {
        let mut recipe = part();
        recipe.animations.push(track(
            TrackValues::AxisAngleDeg {
                axis: [0.0, 0.0, 7.0],
                angles_deg: vec![0.0, end],
            },
            interpolation,
        ));
        let model = compile(&recipe);
        let channel = &model.scene.animations[0].channels[0];
        assert_eq!(channel.timestamps.len(), samples);
        assert_time_grid(channel);
        assert_unit_aligned(channel);
        near(rotated(sample_rotation(channel, 0.25), AXIS_X), quarter);
        if interpolation == TrackInterpolation::Step {
            near(
                rotated(sample_rotation(channel, 1.0), AXIS_X),
                [0.0, 1.0, 0.0],
            );
        }
    }
}

#[test]
fn multi_axis_euler_matches_the_authored_curve_between_keys() {
    let first = [10.0_f64, 20.0, -35.0];
    let last = [110.0_f64, -65.0, 88.0];
    let mut recipe = part();
    recipe.animations.push(track(
        TrackValues::EulerDeg {
            order: EulerOrderDef::Zyx,
            values: vec![first, last],
        },
        TrackInterpolation::Linear,
    ));
    let model = compile(&recipe);
    let channel = &model.scene.animations[0].channels[0];
    assert_time_grid(channel);
    assert_unit_aligned(channel);
    for tick in 0..=401 {
        let time = f64::from(tick) / 401.0;
        let radians = std::array::from_fn(|lane| {
            (first[lane] + (last[lane] - first[lane]) * time).to_radians() as f32
        });
        let expected = EulerOrder::Zyx.to_quat(radians).normalize().unwrap();
        let error = rotation_error(sample_rotation(channel, time), expected);
        assert!(error <= 0.001, "orientation error {error} rad at {time}s");
    }

    recipe.animations[0].interpolation = TrackInterpolation::Step;
    let model = compile(&recipe);
    let channel = &model.scene.animations[0].channels[0];
    assert_eq!(channel.timestamps, [0.0, 1.0]);
    assert_eq!(
        sample_rotation(channel, 0.75),
        sample_rotation(channel, 0.0)
    );
}

fn rotation_error(actual: Quat, expected: Quat) -> f64 {
    let actual = if actual.dot(expected) < 0.0 {
        -actual
    } else {
        actual
    };
    let chord = |sign: f64| {
        actual
            .to_array()
            .into_iter()
            .zip(expected.to_array())
            .map(|(lhs, rhs)| (f64::from(lhs) + sign * f64::from(rhs)).powi(2))
            .sum::<f64>()
            .sqrt()
    };
    4.0 * chord(-1.0).atan2(chord(1.0))
}

#[test]
fn euler_samples_the_authored_curve_on_the_delivered_time_grid() {
    let mut recipe = part();
    let last = [3.0_f64, 1.0, 0.0];
    let mut angles = track(
        TrackValues::EulerDeg {
            order: EulerOrderDef::Xyz,
            values: vec![[0.0; 3], last],
        },
        TrackInterpolation::Linear,
    );
    let start = 16_777_216.0;
    angles.timestamps = vec![start, start + 6.0];
    recipe.animations.push(angles);
    let model = compile(&recipe);
    let channel = &model.scene.animations[0].channels[0];
    assert_time_grid(channel);
    assert_eq!(channel.timestamps, [start, start + 4.0, start + 6.0]);
    for tick in 0_u32..=96 {
        let offset = f64::from(tick) / 16.0;
        let expected =
            EulerOrder::Xyz.to_quat(last.map(|angle| (angle * offset / 6.0).to_radians() as f32));
        let error = rotation_error(sample_rotation(channel, start + offset), expected);
        let limit = if matches!(tick, 0 | 64 | 96) {
            1e-6
        } else {
            0.001
        };
        assert!(
            error <= limit,
            "orientation error {error} rad at offset {offset}s"
        );
    }
}

#[test]
fn euler_rejects_a_grid_that_cannot_preserve_the_curve_and_its_endpoints() {
    let start = 16_777_216.0;
    for (times, last) in [
        ([start, start + 2.0], [100.0, 130.0, 30.0]),
        ([start + 1.0, start + 6.0], [3.0, 1.0, 0.0]),
    ] {
        let mut recipe = part();
        let mut angles = track(
            TrackValues::EulerDeg {
                order: EulerOrderDef::Xyz,
                values: vec![[0.0; 3], last],
            },
            TrackInterpolation::Linear,
        );
        angles.timestamps = times.to_vec();
        recipe.animations.push(angles);
        let error = build(&recipe, &ModelBudget::default()).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
        assert!(error.message.contains("f32"), "{error}");
    }
}

#[test]
fn orbit_preserves_height_and_follows_the_negative_tangent() {
    let mut recipe = part();
    recipe.roots[0].transform.translate = [3.0, 7.0, 3.0];
    recipe.motions.push(orbit(true));
    let model = compile(&recipe);
    let [position, rotation] = model.scene.animations[0].channels.as_slice() else {
        panic!("expected both orbit channels");
    };
    assert_eq!(position.timestamps.len(), 25);
    assert_eq!(position.timestamps, rotation.timestamps);
    assert_eq!(model.stats.usage.procedural_keyframes, 50);
    assert_time_grid(position);
    assert_unit_aligned(rotation);
    for (time, origin, tangent) in [
        (0.0, [3.0, 7.0, 3.0], [0.0, 0.0, 1.0]),
        (0.25, [1.0, 7.0, 5.0], [-1.0, 0.0, 0.0]),
        (0.5, [-1.0, 7.0, 3.0], [0.0, 0.0, -1.0]),
        (0.75, [1.0, 7.0, 1.0], [1.0, 0.0, 0.0]),
    ] {
        near(vector_key(position, time), origin);
        let pose = sample_rotation(rotation, time);
        near(rotated(pose, AXIS_Z), tangent);
        near(rotated(pose, AXIS_Y), [0.0, 1.0, 0.0]);
        let right = Vec3::from_array(rotated(pose, AXIS_X));
        near(right.cross(AXIS_Y).to_array(), tangent);
    }
    let AnimationValues::Vec3(positions) = &position.values else {
        panic!("expected orbit positions");
    };
    let chord_midpoint = (Vec3::from_array(positions[0]) + Vec3::from_array(positions[1])) * 0.5;
    let (sin, cos) = 7.5_f32.to_radians().sin_cos();
    let true_midpoint = Vec3::new(1.0 + 2.0 * cos, 7.0, 3.0 + 2.0 * sin);
    assert!((chord_midpoint - true_midpoint).length() < 0.0172);
}

#[test]
fn oscillation_uses_parent_translation_rest_scale_and_bounded_rotation_steps() {
    let mut recipe = part();
    recipe.roots[0].transform = TransformDef {
        translate: [2.0, 4.0, 6.0],
        rotate_deg: [90.0, 0.0, 0.0],
        scale: [1.25, 0.5, 2.0],
    };
    recipe.motions.extend([
        oscillation(
            OscillationChannel::Translate {
                axis: [0.0, 0.0, 6.0],
            },
            2.0,
            90.0,
        ),
        oscillation(
            OscillationChannel::Scale {
                axis: [3.0, 4.0, 0.0],
            },
            0.5,
            90.0,
        ),
        oscillation(
            OscillationChannel::Rotate {
                axis: [0.0, 0.0, 1.0],
            },
            720.0,
            0.0,
        ),
    ]);
    let model = compile(&recipe);
    let [translation, scale, rotation] = model.scene.animations[0].channels.as_slice() else {
        panic!("expected three independent oscillation channels");
    };
    near(vector_key(translation, 0.0), [2.0, 4.0, 8.0]);
    near(vector_key(translation, 0.5), [2.0, 4.0, 4.0]);
    near(vector_key(scale, 0.0), [1.625, 0.7, 2.0]);
    near(vector_key(scale, 0.5), [0.875, 0.3, 2.0]);
    near(
        rotated(sample_rotation(rotation, 0.0), AXIS_Y),
        [0.0, 0.0, 1.0],
    );
    assert_time_grid(rotation);
    assert_unit_aligned(rotation);
    assert!(rotation.timestamps.len() > 5);
    for pair in rotation_keys(rotation).windows(2) {
        let dot = Quat::from(pair[0]).dot(Quat::from(pair[1]));
        assert!(dot >= 22.5_f32.to_radians().cos() - 1e-6);
    }
}

#[test]
fn continuous_scale_inversion_and_zero_orbit_radius_are_rejected() {
    let mut recipe = part();
    recipe.motions.push(oscillation(
        OscillationChannel::Scale {
            axis: [1.0, 0.0, 0.0],
        },
        1.1,
        45.0,
    ));
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("continuous extremes"), "{error}");

    recipe.roots[0].transform.translate = [1.0, 7.0, 3.0];
    recipe.motions = vec![orbit(false)];
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("perpendicular radius"), "{error}");
}

#[test]
fn oscillation_rejects_positive_scale_that_rounds_to_zero() {
    let mut recipe = part();
    recipe.roots[0].transform.scale = [2.0_f64.powi(-120), 1.0, 1.0];
    recipe.motions.push(oscillation(
        OscillationChannel::Scale {
            axis: [1.0, 0.0, 0.0],
        },
        1.0 - 2.0_f64.powi(-40),
        -90.0,
    ));
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(
        error.message.contains("scale") && error.message.contains("f32"),
        "{error}"
    );

    // The same amplitude is safe when the normalized direction spreads it over two axes.
    recipe.motions[0] = oscillation(
        OscillationChannel::Scale {
            axis: [1.0, 1.0, 0.0],
        },
        1.0 - 2.0_f64.powi(-40),
        -90.0,
    );
    let model = compile(&recipe);
    let first = vector_key(&model.scene.animations[0].channels[0], 0.0);
    assert!(first[0] > 0.0 && first[0] < 2.0_f32.powi(-120));
}

#[test]
fn orbit_rejects_an_exactly_collinear_large_center() {
    let mut recipe = part();
    let mut motion = orbit(true);
    let MotionDef::Orbit { axis, center, .. } = &mut motion else {
        unreachable!()
    };
    *axis = [1.0, 2.0, 6.0];
    *center = axis.map(|component| -2.0_f64.powi(32) * component);
    recipe.motions.push(motion);
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(error.message.contains("perpendicular radius"), "{error}");
    let MotionDef::Orbit { center, .. } = &mut recipe.motions[0] else {
        unreachable!()
    };
    center[0] += 0.01;
    compile(&recipe);
}

#[test]
fn repeat_ping_pong_and_clip_boundaries_survive_core_lowering() {
    let mut recipe = part();
    for (name, mode) in [
        ("repeat", TrackExtrapolation::Repeat),
        ("ping_pong", TrackExtrapolation::PingPong),
    ] {
        let mut motion = spin(90.0);
        let MotionDef::Spin {
            clip,
            extrapolation,
            ..
        } = &mut motion
        else {
            unreachable!();
        };
        *clip = Some(name.into());
        *extrapolation = mode;
        recipe.motions.push(motion);
    }
    let model = compile(&recipe);
    model.scene.validate().unwrap();
    let [repeat, ping_pong] = model.scene.animations.as_slice() else {
        panic!("expected two independent clips");
    };
    assert_eq!(repeat.name.as_deref(), Some("repeat"));
    assert_eq!(ping_pong.name.as_deref(), Some("ping_pong"));
    assert_eq!(
        repeat.channels[0].extrapolation,
        AnimationExtrapolation::Repeat
    );
    assert_eq!(
        ping_pong.channels[0].extrapolation,
        AnimationExtrapolation::PingPong
    );
}

#[test]
fn oriented_orbit_conflicts_with_spin_but_translation_only_orbit_does_not() {
    let mut recipe = part();
    recipe.roots[0].transform.translate = [3.0, 7.0, 3.0];
    recipe.motions = vec![spin(90.0), orbit(false)];
    assert_eq!(compile(&recipe).scene.animations[0].channels.len(), 2);

    recipe.motions[1] = orbit(true);
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(
        error.message.contains("conflicting animation channels"),
        "{error}"
    );
    assert_eq!(error.node.as_deref(), Some("subject"));
}

#[test]
fn joint_aliases_cannot_write_the_same_resolved_channel() {
    let mut recipe = part();
    recipe.skeletons.insert(
        "rig".into(),
        SkeletonDef {
            joints: vec![JointDef {
                name: "joint".into(),
                parent: None,
                transform: TransformDef::default(),
            }],
        },
    );
    recipe.roots[0].skin = Some(SkinBindDef {
        skeleton: "rig".into(),
        weights: WeightStrategy::Rigid {
            joint: "joint".into(),
        },
    });
    let mut raw = track(
        TrackValues::Rotation(vec![[0.0, 0.0, 0.0, 1.0]; 2]),
        TrackInterpolation::Linear,
    );
    raw.target = "joint".into();
    recipe.animations.push(raw);
    let mut motion = spin(90.0);
    let MotionDef::Spin { clip, target, .. } = &mut motion else {
        unreachable!();
    };
    *clip = Some("separate".into());
    *target = "subject/joint".into();
    recipe.motions.push(motion);
    let model = compile(&recipe);
    let node = |index: usize| -> NodeId {
        let AnimationTarget::NodeRotation(node) = model.scene.animations[index].channels[0].target
        else {
            panic!("expected joint rotation");
        };
        node
    };
    assert_eq!(node(0), node(1));
    assert_ne!(model.scene[node(0)].name.as_deref(), Some("subject"));

    let MotionDef::Spin { clip, .. } = &mut recipe.motions[0] else {
        unreachable!();
    };
    *clip = None;
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::InvalidRecipe);
    assert!(
        error.message.contains("conflicting animation channels"),
        "{error}"
    );
}

#[test]
fn raw_identical_and_antipodal_quaternions_report_info_without_rewriting() {
    for last in [[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, -1.0]] {
        let mut recipe = part();
        let keys = vec![[0.0, 0.0, 0.0, 1.0], last];
        recipe.animations.push(track(
            TrackValues::Rotation(keys.clone()),
            TrackInterpolation::Linear,
        ));
        let model = compile(&recipe);
        let diagnostic = model
            .diagnostics
            .iter()
            .find(|entry| entry.code == "animation.possible_quat_collapse")
            .unwrap();
        assert_eq!(diagnostic.severity, DiagnosticSeverity::Info);
        assert_eq!(diagnostic.node.as_deref(), Some("subject"));
        assert_eq!(rotation_keys(&model.scene.animations[0].channels[0]), keys);
    }
}

#[test]
fn procedural_budget_covers_expansion_but_not_legacy_raw_tracks() {
    let mut recipe = part();
    recipe.motions.push(spin(360.0));
    let mut budget = ModelBudget {
        max_procedural_keyframes: 8,
        ..ModelBudget::default()
    };
    let error = build(&recipe, &budget).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);
    budget.max_procedural_keyframes = 9;
    assert_eq!(
        build(&recipe, &budget)
            .unwrap()
            .stats
            .usage
            .procedural_keyframes,
        9
    );
    recipe.motions[0] = spin(f64::MAX);
    let error = build(&recipe, &ModelBudget::default()).unwrap_err();
    assert_eq!(error.kind, ModelErrorKind::BudgetExceeded);

    recipe.motions.clear();
    let timestamps = (0..=65_536)
        .map(|index| 0.1 + f64::from(index) / 65_536.0)
        .collect();
    recipe.animations.push(AnimationTrackDef {
        timestamps,
        ..track(
            TrackValues::Translation(vec![[0.0; 3]; 65_537]),
            TrackInterpolation::Linear,
        )
    });
    budget.max_procedural_keyframes = 0;
    let model = build(&recipe, &budget).unwrap();
    assert_eq!(model.stats.usage.procedural_keyframes, 0);
    let output = &model.scene.animations[0].channels[0].timestamps;
    assert_eq!(output.len(), 65_537);
    assert_eq!(output, &recipe.animations[0].timestamps);
}

#[test]
fn motion_serde_defaults_and_tags_keep_the_legacy_track_wire_format() {
    let spin: MotionDef = serde_json::from_value(json!({
        "kind": "spin", "target": "subject", "axis": [0, 0, 1],
        "start_time": 0, "duration": 1, "start_angle_deg": 0, "angle_deg": 360
    }))
    .unwrap();
    let encoded = serde_json::to_value(&spin).unwrap();
    assert!(matches!(
        spin,
        MotionDef::Spin {
            max_step_deg: 45.0,
            extrapolation: TrackExtrapolation::Clamp,
            ..
        }
    ));
    assert!(encoded.get("max_step_deg").is_none());
    assert!(encoded.get("extrapolation").is_none());
    assert!(encoded.get("clip").is_none());
    let mut invalid = encoded;
    invalid["unexpected"] = json!(0);
    assert!(serde_json::from_value::<MotionDef>(invalid).is_err());
    assert!(
        serde_json::from_value::<OscillationChannel>(json!({
            "kind": "rotate", "axis": [0, 0, 1], "unexpected": 0
        }))
        .is_err()
    );

    let raw: AnimationTrackDef = serde_json::from_value(json!({
        "target": "subject", "timestamps": [0], "values": {"translation": [[0, 0, 0]]}
    }))
    .unwrap();
    let encoded = serde_json::to_value(raw).unwrap();
    assert_eq!(encoded["clip"], serde_json::Value::Null);
    assert_eq!(encoded["interpolation"], "linear");
}
