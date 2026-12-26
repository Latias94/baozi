use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, EulerOrder, Quat,
    Scene,
};
use baozi_format_fbx::FbxImporter;
use baozi_import::{FormatRegistry, ImportErrorKind, ImportLimits, ImportMode, Importer};

const CONTROLS: &str = include_str!("../fixtures/layer-controls.fbx");
const ACCUMULATION: &str = include_str!("../fixtures/layer-weight-accumulation.fbx");

fn importer(mode: ImportMode) -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(FbxImporter).unwrap();
    Importer::new(registry).with_mode(mode)
}

fn read(source: &str) -> Scene {
    let report = importer(ImportMode::Strict)
        .read_bytes("layers.fbx", source.as_bytes())
        .unwrap();
    report.scene.validate().unwrap();
    report.scene
}

#[test]
fn filters_solo_and_muted_layers_before_projecting_channels() {
    let scene = read(CONTROLS);
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 1.0);
    assert_eq!(clip.channels.len(), 1);
    assert_eq!(sample_vec3(&clip.channels[0], 0.0), [15.0, 0.0, 0.0]);
    assert_eq!(sample_vec3(&clip.channels[0], 1.0), [17.0, 0.0, 0.0]);
}

#[test]
fn explicit_mutes_work_without_a_live_solo() {
    let enabled = r#"P: "Solo", "bool", "", "", 1"#;
    let disabled = r#"P: "Solo", "bool", "", "", 0"#;
    let source = CONTROLS
        .replace(enabled, disabled)
        .replacen(disabled, enabled, 1);
    let scene = read(&source);
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 1.0);
    assert_eq!(sample_vec3(&clip.channels[0], 0.0), [95.0, 0.0, 0.0]);
    assert_eq!(sample_vec3(&clip.channels[0], 1.0), [97.0, 0.0, 0.0]);
}

#[test]
fn animates_additive_layers_with_quaternion_and_multiplicative_accumulation() {
    check_accumulation(ACCUMULATION, false, false);
}

#[test]
fn animates_override_passthrough_with_spherical_and_geometric_interpolation() {
    let source = ACCUMULATION.replace(
        r#"P: "BlendMode", "enum", "", "", 0"#,
        r#"P: "BlendMode", "enum", "", "", 2"#,
    );
    check_accumulation(&source, true, false);
}

#[test]
fn keeps_by_channel_rotation_and_additive_scale_with_animated_weight() {
    let source = ACCUMULATION.replace(
        r#"P: "Weight", "Number", "", "A", 0"#,
        r#"P: "Weight", "Number", "", "A", 0
            P: "RotationAccumulationMode", "enum", "", "", 1
            P: "ScaleAccumulationMode", "enum", "", "", 1"#,
    );
    check_accumulation(&source, false, true);
}

#[test]
fn applies_static_weight_to_quaternion_deltas_and_signed_scale_factors() {
    let source = ACCUMULATION
        .replace(r#"    C: "OP", 16,4,"Weight""#, "")
        .replace(
            r#"P: "Weight", "Number", "", "A", 0"#,
            r#"P: "Weight", "Number", "", "A", 50"#,
        )
        .replace(
            r#"P: "d|Z", "Number", "", "A", 9"#,
            r#"P: "d|Z", "Number", "", "A", -9"#,
        );
    let scene = read(&source);
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 2.0);
    let expected = axis(0, 40.0) * Quat::IDENTITY.slerp(axis(2, 15.0) * axis(1, 65.0), 0.5);
    assert_rotation(sample_quat(&clip.channels[1], 1.0), expected);
    let [x, y, z] = sample_vec3(&clip.channels[2], 1.0);
    near(x, 5.0 * 10.0_f64.sqrt());
    near(y, 3.0);
    near(z, -12.0);
}

#[test]
fn charges_layer_refinement_to_the_decode_budget_in_both_modes() {
    let static_weight = ACCUMULATION.replace(r#"C: "OP", 16,4,"Weight""#, "");
    let limits = ImportLimits::default().with_max_total_bytes(48 * 1024);
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let reader = importer(mode).with_limits(limits);
        let report = reader
            .read_bytes("static.fbx", static_weight.as_bytes())
            .unwrap();
        assert!(!report.scene.animations.is_empty());
        let error = reader
            .read_bytes("weighted.fbx", ACCUMULATION.as_bytes())
            .unwrap_err();
        assert!(
            matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded {
                    resource: "FBX decoded bytes",
                    ..
                }
            ),
            "{error:?}"
        );
    }
}

fn check_accumulation(source: &str, passthrough: bool, by_channel: bool) {
    let scene = read(source);
    let clip = &scene.animations[0];
    assert_eq!(clip.duration, 3.0, "weight keys affect the inferred range");
    let [translation, rotation, scale] = clip.channels.as_slice() else {
        panic!("expected translation, rotation and scale channels");
    };
    assert!(matches!(
        translation.target,
        AnimationTarget::NodeTranslation(_)
    ));
    assert!(matches!(scale.target, AnimationTarget::NodeScale(_)));
    for time in [0.0_f64, 0.19, 0.75, 1.0, 1.27, 1.73, 2.0, 2.79, 3.0] {
        let t = time.min(2.0);
        let weight = if time <= 1.0 {
            time * 0.25
        } else {
            0.25 + (time - 1.0) * 0.375
        };
        let base_weight = if passthrough { 1.0 - weight } else { 1.0 };
        near(
            sample_vec3(translation, time)[0],
            base_weight * (2.0 + 2.0 * t) + weight * (3.0 + 3.0 * t),
        );
        let base_x = 2.0 + 3.0 * t;
        let layer_x = 4.0 + 6.0 * t;
        let expected_scale = if by_channel {
            [base_x + weight * layer_x, 3.0, 4.0 + weight * 9.0]
        } else {
            [
                base_x.powf(base_weight) * layer_x.powf(weight),
                3.0_f64.powf(base_weight),
                4.0_f64.powf(base_weight) * 9.0_f64.powf(weight),
            ]
        };
        for (actual, expected) in sample_vec3(scale, time).into_iter().zip(expected_scale) {
            near(actual, expected);
        }
        let base = axis(0, 20.0 + 20.0 * t);
        let layer = axis(2, 15.0) * axis(1, 30.0 + 35.0 * t);
        let expected_rotation = if by_channel {
            axis(2, 15.0 * weight) * axis(1, (30.0 + 35.0 * t) * weight) * base
        } else if passthrough {
            base.slerp(layer, weight as f32)
        } else {
            base * Quat::IDENTITY.slerp(layer, weight as f32)
        };
        assert_rotation(sample_quat(rotation, time), expected_rotation);
    }
}

fn assert_rotation(actual: Quat, expected: Quat) {
    let sign = actual.dot(expected).signum();
    for (a, b) in actual.to_array().into_iter().zip(expected.to_array()) {
        near(f64::from(a * sign), f64::from(b));
    }
}

fn axis(axis: usize, degrees: f64) -> Quat {
    let (sin, cos) = (0.5 * degrees.to_radians()).sin_cos();
    let mut value = [0.0, 0.0, 0.0, cos as f32];
    value[axis] = sin as f32;
    Quat::from_array(value)
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 3e-5 * expected.abs().max(1.0),
        "{actual} != {expected}"
    );
}

fn sample_vec3(channel: &AnimationChannel, time: f64) -> [f64; 3] {
    let AnimationValues::Vec3(values) = &channel.values else {
        panic!("expected vector values");
    };
    let (a, b, u, dt) = interval(channel, time);
    std::array::from_fn(|axis| {
        let at = |i: usize| f64::from(values[i][axis]);
        match channel.interpolation {
            AnimationInterpolation::Step => at(a),
            AnimationInterpolation::Linear => (1.0 - u) * at(a) + u * at(b),
            AnimationInterpolation::CubicSpline => {
                let [a, da, b, db] = [3 * a + 1, 3 * a + 2, 3 * b + 1, 3 * b].map(at);
                let v = 1.0 - u;
                v * v * ((1.0 + 2.0 * u) * a + u * dt * da)
                    + u * u * ((1.0 + 2.0 * v) * b - v * dt * db)
            }
            mode => panic!("unexpected vector interpolation {mode:?}"),
        }
    })
}

fn sample_quat(channel: &AnimationChannel, time: f64) -> Quat {
    match &channel.values {
        AnimationValues::Quat(values) => {
            let (a, b, u, _) = interval(channel, time);
            Quat::from_array(values[a]).slerp(Quat::from_array(values[b]), u as f32)
        }
        AnimationValues::Vec3(_) => {
            EulerOrder::Zyx.to_quat(sample_vec3(channel, time).map(|v| v as f32))
        }
        _ => panic!("expected rotation values"),
    }
}

fn interval(channel: &AnimationChannel, time: f64) -> (usize, usize, f64, f64) {
    let times = &channel.timestamps;
    let b = times.partition_point(|t| *t <= time).min(times.len() - 1);
    if times[b] == time {
        return (b, b, 0.0, 0.0);
    }
    let a = b - 1;
    let dt = times[b] - times[a];
    (a, b, (time - times[a]) / dt, dt)
}

#[test]
fn layered_mixed_step_and_continuous_curves_are_rejected_in_strict_mode() {
    // BaseTx (20) and BaseRx (22) use Step (flag 2) while additive layer & weight stay Linear.
    for target in [
        "KeyValueFloat: *2 { a: 2,6 }",
        "KeyValueFloat: *2 { a: 20,60 }",
    ] {
        let mixed = ACCUMULATION.replace(
            target,
            &format!(
                "{target}\n        KeyAttrFlags: *1 {{ a: 2 }}\n        KeyAttrRefCount: *1 {{ a: 2 }}"
            ),
        );
        assert!(
            importer(ImportMode::Strict)
                .read_bytes("mixed_layers.fbx", mixed.as_bytes())
                .is_err(),
            "Strict mode must not silently bake mixed Step + Continuous layer blends for {target}"
        );
        let lenient = importer(ImportMode::Lenient)
            .read_bytes("mixed_layers.fbx", mixed.as_bytes())
            .unwrap();
        assert!(
            lenient
                .diagnostics
                .iter()
                .any(|d| d.code == "fbx.animation_channel"),
            "{:?}",
            lenient.diagnostics
        );
    }
}
