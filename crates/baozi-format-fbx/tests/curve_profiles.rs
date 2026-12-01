use baozi_core::{AnimationChannel, AnimationInterpolation, AnimationValues};
use baozi_format_fbx::FbxImporter;
use baozi_import::{FormatRegistry, ImportErrorKind, ImportLimits, ImportMode, Importer};

const TICKS: i64 = 46_186_158_000;
const WEIGHTED_RIGHT: u32 = 0x0100_0000;
const WEIGHTED_NEXT_LEFT: u32 = 0x0200_0000;
const CUBIC_USER: u32 = 0x408;

fn importer() -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(FbxImporter).unwrap();
    Importer::new(registry).with_mode(ImportMode::Strict)
}

fn array<T: ToString>(values: impl IntoIterator<Item = T>) -> String {
    let values: Vec<_> = values.into_iter().map(|value| value.to_string()).collect();
    format!("*{} {{ a: {} }}", values.len(), values.join(","))
}

fn curve(keys: &[(i64, f32)], attributes: &[(u32, [u32; 4], u32)], extrapolation: &str) -> String {
    format!(
        r#"AnimationCurve: 5, "AnimCurve::TX", "" {{
        KeyTime: {}
        KeyValueFloat: {}
        KeyAttrFlags: {}
        KeyAttrDataFloat: {}
        KeyAttrRefCount: {}
        {extrapolation}
    }}"#,
        array(keys.iter().map(|&(tick, _)| tick)),
        array(keys.iter().map(|&(_, value)| value)),
        array(attributes.iter().map(|&(flags, _, _)| flags)),
        array(
            attributes
                .iter()
                .flat_map(|&(_, data, _)| data.map(|bits| bits as i32))
        ),
        array(attributes.iter().map(|&(_, _, run)| run)),
    )
}

fn fixture(curve: &str, start: i64, end: i64) -> String {
    format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{ FBXVersion: 7400 }}
Objects: {{
    Model: 1, "Model::Rig", "Null" {{}}
    AnimationStack: 2, "AnimStack::Curves", "" {{}}
    AnimationLayer: 3, "AnimLayer::Base", "" {{}}
    AnimationCurveNode: 4, "AnimCurveNode::T", "" {{}}
    {curve}
}}
Connections: {{
    C: "OO", 1,0
    C: "OO", 3,2
    C: "OO", 4,3
    C: "OP", 4,1,"Lcl Translation"
    C: "OP", 5,4,"d|X"
}}
Takes: {{ Take: "Curves" {{ LocalTime: {start},{end} }} }}
"#
    )
}

fn track(curve: &str, start: i64, end: i64) -> AnimationChannel {
    let source = fixture(curve, start, end);
    let mut scene = importer()
        .read_bytes("curves.fbx", source.as_bytes())
        .unwrap()
        .scene;
    scene.validate().unwrap();
    assert_eq!(scene.animations.len(), 1);
    let clip = &mut scene.animations[0];
    assert_eq!(clip.duration, seconds(start, end));
    assert_eq!(clip.channels.len(), 1);
    clip.channels.pop().unwrap()
}

fn seconds(start: i64, end: i64) -> f64 {
    (i128::from(end) - i128::from(start)) as f64 / TICKS as f64
}

fn sample(channel: &AnimationChannel, time: f64) -> f64 {
    let AnimationValues::Vec3(rows) = &channel.values else {
        panic!("expected translation samples");
    };
    let next = channel.timestamps.partition_point(|&key| key <= time);
    let index = next.saturating_sub(1);
    let value = |row: usize| f64::from(rows[row][0]);
    let a = channel.timestamps[index];
    let Some(&b) = channel.timestamps.get(next) else {
        return value(
            if channel.interpolation == AnimationInterpolation::CubicSpline {
                3 * index + 1
            } else {
                index
            },
        );
    };
    let t = ((time - a) / (b - a)).max(0.0);
    match channel.interpolation {
        AnimationInterpolation::Step => value(index),
        AnimationInterpolation::Linear => (1.0 - t) * value(index) + t * value(next),
        AnimationInterpolation::CubicSpline => {
            let y0 = value(3 * index + 1);
            let y3 = value(3 * next + 1);
            bezier(
                [
                    y0,
                    y0 + value(3 * index + 2) * (b - a) / 3.0,
                    y3 - value(3 * next) * (b - a) / 3.0,
                    y3,
                ],
                t,
            )
        }
        mode => panic!("unexpected {mode:?}"),
    }
}

fn bezier([a, b, c, d]: [f64; 4], t: f64) -> f64 {
    let u = 1.0 - t;
    u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
}

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= 2e-5, "{actual} != {expected}");
}

#[test]
fn weighted_tangents_follow_bezier_time_on_each_flag_and_clipped_interval() {
    let first = i64::MAX - 2 * TICKS;
    let last = first + TICKS;
    for (flags, low, high, right, next_left) in [
        (WEIGHTED_RIGHT, 1250, 9750, 0.125, 1.0 / 3.0),
        (WEIGHTED_NEXT_LEFT, 9750, 7000, 1.0 / 3.0, 0.7),
        (WEIGHTED_RIGHT | WEIGHTED_NEXT_LEFT, 7600, 6200, 0.76, 0.62),
        (WEIGHTED_RIGHT | WEIGHTED_NEXT_LEFT, 0, 9200, 0.0, 0.92),
        (WEIGHTED_RIGHT | WEIGHTED_NEXT_LEFT, 0, 10_000, 0.0, 1.0),
    ] {
        let source = curve(
            &[(first, 1.0), (last, 6.0)],
            &[
                (
                    CUBIC_USER | flags,
                    [24f32.to_bits(), (-12f32).to_bits(), low | (high << 16), 0],
                    1,
                ),
                (4, [0; 4], 1),
            ],
            "",
        );
        for (start, end) in [(first, last), (first + TICKS / 8, last - TICKS / 4)] {
            let channel = track(&source, start, end);
            assert!(channel.timestamps.len() > 2);
            for index in 0..=4096 {
                let u = f64::from(index) / 4096.0;
                let time = bezier([0.0, right, 1.0 - next_left, 1.0], u) - seconds(first, start);
                if (0.0..=seconds(start, end)).contains(&time) {
                    let expected =
                        bezier([1.0, 1.0 + 24.0 * right, 6.0 + 12.0 * next_left, 6.0], u);
                    near(sample(&channel, time), expected);
                }
            }
        }
    }
}

#[test]
fn linear_extrapolation_uses_the_first_outgoing_and_last_incoming_slopes() {
    let source = curve(
        &[(0, 2.0), (TICKS, 10.0)],
        &[
            (CUBIC_USER, [3f32.to_bits(), (-5f32).to_bits(), 0, 0], 1),
            (4, [0; 4], 1),
        ],
        r#"Pre-Extrapolation: { Type: K }
           Post-Extrapolation: { Type: 75 }"#,
    );
    for (start, end, checkpoints) in [
        (
            -TICKS,
            2 * TICKS,
            [(-TICKS, -1.0), (0, 2.0), (TICKS, 10.0), (2 * TICKS, 5.0)],
        ),
        (
            2 * TICKS,
            3 * TICKS,
            [
                (2 * TICKS, 5.0),
                (5 * TICKS / 2, 2.5),
                (3 * TICKS, 0.0),
                (3 * TICKS, 0.0),
            ],
        ),
    ] {
        let channel = track(&source, start, end);
        for (tick, expected) in checkpoints {
            near(sample(&channel, seconds(start, tick)), expected);
        }
    }
}

#[test]
fn cycling_preserves_authored_and_repeated_values_at_boundary_ticks() {
    let source = curve(
        &[(0, 2.0), (TICKS, 10.0)],
        &[(4, [0; 4], 2)],
        r#"Pre-Extrapolation: { Type: "R" }
           Post-Extrapolation: { Type: R Repetition: -1 }"#,
    );
    let start = -5 * TICKS / 2;
    let channel = track(&source, start, 3 * TICKS);
    for (tick, expected) in [
        (start, 6.0),
        (-2 * TICKS, 10.0),
        (-2 * TICKS + 1, 2.0),
        (-3 * TICKS / 2, 6.0),
        (-TICKS, 10.0),
        (-1, 10.0),
        (0, 2.0),
        (TICKS, 10.0),
        (TICKS + 1, 2.0),
        (3 * TICKS / 2, 6.0),
        (2 * TICKS - 1, 10.0),
        (2 * TICKS, 2.0),
        (3 * TICKS, 2.0),
    ] {
        near(sample(&channel, seconds(start, tick)), expected);
    }
}

#[test]
fn finite_mirroring_reverses_each_leg_and_holds_the_exhausted_endpoint() {
    let source = curve(
        &[(0, 2.0), (TICKS / 4, 9.0), (TICKS, 10.0)],
        &[(4, [0; 4], 3)],
        r#"Pre-Extrapolation: { Type: M Repetition: 2 }
           Post-Extrapolation: { Type: M Repetition: 3 }"#,
    );
    let start = -3 * TICKS;
    let channel = track(&source, start, 5 * TICKS);
    for (tick, expected) in [
        (start, 2.0),
        (-2 * TICKS, 2.0),
        (-7 * TICKS / 4, 9.0),
        (-TICKS, 10.0),
        (-TICKS / 4, 9.0),
        (0, 2.0),
        (7 * TICKS / 4, 9.0),
        (2 * TICKS, 2.0),
        (9 * TICKS / 4, 9.0),
        (3 * TICKS, 10.0),
        (15 * TICKS / 4, 9.0),
        (4 * TICKS, 2.0),
        (5 * TICKS, 2.0),
    ] {
        near(sample(&channel, seconds(start, tick)), expected);
    }
}

#[test]
fn a_single_key_and_zero_repetitions_hold_on_both_sides() {
    for (pre, post) in [("K", "R"), ("M", "K"), ("R", "M")] {
        let source = curve(
            &[(TICKS, 5.0)],
            &[(
                CUBIC_USER | WEIGHTED_RIGHT,
                [31f32.to_bits(), 0, 2000, 0],
                1,
            )],
            &format!("Pre-Extrapolation: {{ Type: {pre} }} Post-Extrapolation: {{ Type: {post} }}"),
        );
        let channel = track(&source, -2 * TICKS, 3 * TICKS);
        assert_eq!(channel.interpolation, AnimationInterpolation::Step);
        assert_eq!(channel.timestamps, [0.0, 5.0]);
        near(sample(&channel, 0.0), 5.0);
        near(sample(&channel, 5.0), 5.0);
    }
    let source = curve(
        &[(0, 2.0), (TICKS, 10.0)],
        &[(4, [0; 4], 2)],
        "Pre-Extrapolation: { Type: R Repetition: 0 } Post-Extrapolation: { Type: M Repetition: 0 }",
    );
    let channel = track(&source, -TICKS, 2 * TICKS);
    assert_eq!(channel.timestamps, [0.0, 1.0, 2.0, 3.0]);
    near(sample(&channel, 0.5), 2.0);
    near(sample(&channel, 2.5), 10.0);
}

#[test]
fn mirrored_holds_keep_exact_keys_and_reverse_each_discontinuity() {
    let source = curve(
        &[(0, 2.0), (TICKS / 2, 10.0), (TICKS, 30.0)],
        &[(0x102, [0; 4], 1), (2, [0; 4], 2)],
        "Pre-Extrapolation: { Type: M } Post-Extrapolation: { Type: M }",
    );
    let start = -TICKS;
    let channel = track(&source, start, 2 * TICKS);
    for (tick, expected) in [
        (-TICKS, 30.0),
        (-TICKS + 1, 10.0),
        (-1, 10.0),
        (0, 2.0),
        (1, 10.0),
        (TICKS - 1, 10.0),
        (TICKS, 30.0),
        (TICKS + 1, 10.0),
        (2 * TICKS - 1, 10.0),
        (2 * TICKS, 2.0),
    ] {
        near(sample(&channel, seconds(start, tick)), expected);
    }
}

#[test]
fn extrapolation_skips_unseen_repetitions_across_the_signed_tick_range() {
    for (first, start) in [(i64::MIN, i64::MAX - 8), (i64::MAX - 3, i64::MIN)] {
        let source = curve(
            &[(first, 2.0), (first + 3, 11.0)],
            &[(4, [0; 4], 2)],
            "Pre-Extrapolation: { Type: R } Post-Extrapolation: { Type: M }",
        );
        let end = start + 8;
        let channel = track(&source, start, end);
        for tick in start..=end {
            let period = i128::from((tick > first) as u8) * 3;
            let distance = (i128::from(tick) - i128::from(first) - period).abs();
            let phase = distance % 3;
            let offset = if tick < first || distance / 3 % 2 == 0 {
                3 - phase
            } else {
                phase
            };
            near(
                sample(&channel, seconds(start, tick)),
                2.0 + 3.0 * offset as f64,
            );
        }
    }
}

#[test]
fn cyclic_discontinuities_use_distinct_times_even_in_a_very_long_clip() {
    let first = i64::MAX - 2 * TICKS;
    let last = first + TICKS;
    let start = i64::MIN + 2 * TICKS;
    let source = curve(
        &[(first, 2.0), (last, 10.0)],
        &[(4, [0; 4], 2)],
        "Post-Extrapolation: { Type: R }",
    );
    let channel = track(&source, start, i64::MAX);
    near(sample(&channel, seconds(start, last)), 10.0);
    near(sample(&channel, seconds(start, last).next_up()), 2.0);
    near(sample(&channel, seconds(start, i64::MAX)), 2.0);
}

#[test]
fn repeated_curves_charge_the_decode_budget() {
    let source = curve(
        &[(0, 2.0), (1, 10.0)],
        &[(4, [0; 4], 2)],
        "Post-Extrapolation: { Type: R }",
    );
    let source = fixture(&source, 0, i64::MAX);
    let error = importer()
        .with_limits(ImportLimits::default().with_max_total_bytes(32 * 1024))
        .read_bytes("budget.fbx", source.as_bytes())
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }),
        "{error}"
    );
}

#[test]
fn large_coordinate_weighted_bezier_uses_relative_residual_tolerance() {
    // 100,000 cm translation with asymmetric weighted handles must bake cleanly without exploding.
    let source = curve(
        &[(0, 0.0), (TICKS, 100_000.0)],
        &[
            (
                CUBIC_USER | WEIGHTED_RIGHT | WEIGHTED_NEXT_LEFT,
                [0, 0, 1600 | (6400 << 16), 0],
                1,
            ),
            (4, [0; 4], 1),
        ],
        "",
    );
    let channel = track(&source, 0, TICKS);
    assert_eq!(channel.interpolation, AnimationInterpolation::CubicSpline);
    assert!(
        channel.timestamps.len() < 64,
        "unexpectedly dense subdivision: {}",
        channel.timestamps.len()
    );
    near(sample(&channel, 0.0), 0.0);
    near(sample(&channel, 1.0), 100_000.0);
}

#[test]
fn vertical_cusp_weighted_bezier_recovers_in_lenient_mode() {
    // (a, b) = (1.0, 1.0) is monotone with X'(0.5) = 0 vertical tangent cusp.
    let source = curve(
        &[(0, 0.0), (TICKS, 1000.0)],
        &[
            (
                CUBIC_USER | WEIGHTED_RIGHT | WEIGHTED_NEXT_LEFT,
                [0, 0, 10_000 | (10_000 << 16), 0],
                1,
            ),
            (4, [0; 4], 1),
        ],
        "",
    );
    let text = fixture(&source, 0, TICKS);
    let lenient = Importer::default()
        .with_format(FbxImporter)
        .with_mode(ImportMode::Lenient)
        .read_bytes("cusp.fbx", text.as_bytes())
        .unwrap();
    assert!(!lenient.scene.animations.is_empty());
}
