use baozi_core::{AnimationClipId, Scene};
use baozi_eval::{SceneEvaluator, ScenePose};
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportError, ImportErrorKind, ImportMode, ImportReport, Importer};

fn read(source: &str, mode: ImportMode) -> Result<ImportReport, ImportError> {
    Importer::default()
        .with_format(UsdImporter)
        .with_mode(mode)
        .read_bytes("xform.usda", source.as_bytes())
}

fn strict_scene(source: &str) -> Scene {
    let report = read(source, ImportMode::Strict).unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene
}

fn assert_point(case: &str, actual: [f64; 3], expected: [f64; 3]) {
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 2e-6),
        "{case}: expected {expected:?}, got {actual:?}"
    );
}

fn assert_op(type_name: &str, name: &str, value: &str, forward: [f64; 3], inverse: [f64; 3]) {
    for (prefix, expected) in [("", forward), ("!invert!", inverse)] {
        let source = format!(
            r#"#usda 1.0
def Xform "Probe" {{
    {type_name} xformOp:{name} = {value}
    uniform token[] xformOpOrder = ["{prefix}xformOp:{name}"]
}}
"#
        );
        let scene = strict_scene(&source);
        let world = scene.compute_world_transforms()[scene.roots[0]];
        assert_point(
            &format!("{prefix}xformOp:{name}"),
            world.transform_point3_f64([1.0, 2.0, 3.0]),
            expected,
        );
    }
}

#[test]
fn all_six_compound_euler_orders_match_openusd_forward_and_inverse() {
    // OpenUSD 25.11 local transforms of (1, 2, 3) with authored angles (30, 45, 60).
    for (op, forward, inverse) in [
        (
            "rotateXYZ",
            [1.42470354, 2.93176053, 1.83711731],
            [-0.54302208, 1.96583471, 3.13697640],
        ),
        (
            "rotateXZY",
            [2.75567596, 0.98205081, 2.33277222],
            [1.02494403, 3.34089914, 1.33711731],
        ),
        (
            "rotateYXZ",
            [0.52658600, 2.96196176, 2.22474487],
            [-0.21145187, 1.61602540, 3.36804840],
        ),
        (
            "rotateYZX",
            [-0.31783725, 2.28023897, 2.94948974],
            [1.20276169, 0.75000000, 3.46278274],
        ),
        (
            "rotateZXY",
            [1.62566543, 0.11602540, 3.36804840],
            [2.01763809, 2.79787706, 1.44948974],
        ),
        (
            "rotateZYX",
            [1.25012886, 0.11976949, 3.52460396],
            [2.58758623, 1.98227079, 1.83711731],
        ),
    ] {
        assert_op("double3", op, "(30, 45, 60)", forward, inverse);
    }
}

#[test]
fn quaternion_orientation_and_axis_rotation_support_inverse_ops() {
    assert_op(
        "quatd",
        "orient",
        "(0.5, 0.5, 0.5, -0.5)",
        [2.0, -3.0, -1.0],
        [-3.0, 1.0, -2.0],
    );
    assert_op(
        "double",
        "rotateX",
        "90",
        [1.0, -3.0, 2.0],
        [1.0, 3.0, -2.0],
    );
}

#[test]
fn axis_ops_leave_other_coordinates_untouched_and_inverse_scale_is_reciprocal() {
    for (op, forward, inverse) in [
        ("translateX", [6.0, 2.0, 3.0], [-4.0, 2.0, 3.0]),
        ("translateY", [1.0, 7.0, 3.0], [1.0, -3.0, 3.0]),
        ("translateZ", [1.0, 2.0, 8.0], [1.0, 2.0, -2.0]),
    ] {
        assert_op("double", op, "5", forward, inverse);
    }
    for (op, forward, inverse) in [
        ("scaleX", [-2.0, 2.0, 3.0], [-0.5, 2.0, 3.0]),
        ("scaleY", [1.0, -4.0, 3.0], [1.0, -1.0, 3.0]),
        ("scaleZ", [1.0, 2.0, -6.0], [1.0, 2.0, -1.5]),
    ] {
        assert_op("double", op, "-2", forward, inverse);
    }
    assert_op(
        "double3",
        "scale",
        "(2, 4, -8)",
        [2.0, 8.0, -24.0],
        [0.5, 0.5, -0.375],
    );
}

#[test]
fn matrix_and_inverse_preserve_shear_and_translation() {
    let matrix = "((2, 0, 0, 0), (1, 3, 0, 0), (0, 2, 4, 0), (5, -7, 1, 1))";
    assert_op(
        "matrix4d",
        "transform",
        matrix,
        [9.0, 5.0, 13.0],
        [-10.0 / 3.0, 8.0 / 3.0, 0.5],
    );
}

#[test]
fn animated_matrix_and_inverse_scale_keep_only_defaults_in_lenient() {
    let matrix = r#"#usda 1.0
def Xform "Probe" {
    matrix4d xformOp:transform = ((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (4, 5, 6, 1))
    matrix4d xformOp:transform.timeSamples = {
        10: ((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1)),
        30: ((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (9, 0, 0, 1))
    }
    uniform token[] xformOpOrder = ["xformOp:transform"]
}
"#;
    let inverse_scale = r#"#usda 1.0
def Xform "Probe" {
    double xformOp:scaleY = 2
    double xformOp:scaleY.timeSamples = {10: 1, 30: 5}
    uniform token[] xformOpOrder = ["!invert!xformOp:scaleY"]
}
"#;
    for (source, op, expected) in [
        (matrix, "xformOp:transform", [5.0, 7.0, 9.0]),
        (inverse_scale, "xformOp:scaleY", [1.0, 1.0, 3.0]),
    ] {
        let error = read(source, ImportMode::Strict).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::InvalidData { message, .. }
            if message.contains(op) && message.contains("interpolation")),
            "{error}"
        );

        let report = read(source, ImportMode::Lenient).unwrap();
        let [diagnostic] = report.diagnostics.as_slice() else {
            panic!(
                "{op}: expected one diagnostic, got {:?}",
                report.diagnostics
            );
        };
        assert_eq!(diagnostic.code, "usd.xform_animation");
        assert!(diagnostic.message.contains(op));
        let scene = report.scene;
        assert!(scene.animations.is_empty());
        let world = scene.compute_world_transforms()[scene.roots[0]];
        assert_eq!(
            world.transform_point3_f64([1.0, 2.0, 3.0]),
            expected,
            "{op}"
        );
    }
}

#[test]
fn animated_stack_composes_static_steps_and_rebases_tracks_independently() {
    let source = r#"#usda 1.0
(startTimeCode = 10; endTimeCode = 60; timeCodesPerSecond = 20)
def Xform "World" {
    double3 xformOp:translate = (10, -2, 3)
    uniform token[] xformOpOrder = ["xformOp:translate"]
    def Xform "Stack" {
        double xformOp:translateX = 1
        double xformOp:translateX.timeSamples = {20: 2, 40: 6}
        double3 xformOp:rotateYZX = (0, 0, 90)
        double3 xformOp:rotateYZX.timeSamples = {10: (0, 0, 0), 50: (60, 40, 80)}
        double3 xformOp:translate:offset = (2, 1, -3)
        double xformOp:scaleY = 2
        double xformOp:scaleY.timeSamples = {10: 1, 30: 3, 50: 5}
        quatd xformOp:orient = (1, 0, 0, 0)
        quatd xformOp:orient.timeSamples = {10: (1, 0, 0, 0), 30: (0.7071067811865476, 0, 0.7071067811865476, 0)}
        double xformOp:translateZ = 5
        uniform token[] xformOpOrder = ["xformOp:translateX", "xformOp:rotateYZX", "xformOp:translate:offset", "xformOp:scaleY", "!invert!xformOp:orient", "xformOp:translateZ"]
        def Xform "Probe" {
            double3 xformOp:translate = (1, 2, 4)
            uniform token[] xformOpOrder = ["xformOp:translate"]
        }
    }
}
"#;
    let scene = strict_scene(source);
    let [clip] = scene.animations.as_slice() else {
        panic!("expected one stage clip");
    };
    assert_eq!(clip.channels.len(), 4);
    assert_eq!(clip.duration, 2.5);
    let (probe, node) = scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some("Probe"))
        .unwrap();
    assert_eq!(scene[node.parent.unwrap()].name.as_deref(), Some("Stack"));

    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    assert_point(
        "authored default",
        pose.worlds()[probe].transform_point3_f64([0.0; 3]),
        [6.0, 1.0, 9.0],
    );
    // OpenUSD 25.11 XformCache world positions at time codes 10, 25, 40, and 60.
    for (seconds, expected) in [
        (0.0, [15.0, 1.0, 9.0]),
        (0.75, [5.3442265, -0.7760269, 6.5991542]),
        (1.5, [4.6746825, -4.3928314, 3.1074263]),
        (2.5, [4.0127214, -6.8882449, 0.4681602]),
    ] {
        evaluator
            .evaluate_clip(&scene, AnimationClipId(0), seconds, &mut pose)
            .unwrap();
        assert_point(
            &format!("clip at {seconds}s"),
            pose.worlds()[probe].transform_point3_f64([0.0; 3]),
            expected,
        );
    }
}

#[test]
fn the_last_reset_discards_earlier_ops_and_animation() {
    let scene = strict_scene(
        r#"#usda 1.0
(timeCodesPerSecond = 20)
def Xform "World" {
    double xformOp:translateX = 100
    uniform token[] xformOpOrder = ["xformOp:translateX"]
    def Xform "Reset" {
        double xformOp:translateY.timeSamples = {-20: 100, 80: 200}
        double xformOp:translateX = 2
        double xformOp:translateX.timeSamples = {10: 3, 30: 5}
        uniform token[] xformOpOrder = ["xformOp:translateY", "!resetXformStack!", "xformOp:missing", "!resetXformStack!", "xformOp:translateX"]
    }
    def Xform "Identity" {
        uniform token[] xformOpOrder = ["xformOp:missing", "!resetXformStack!"]
    }
}
"#,
    );
    let [_, reset, identity] = scene.roots[..] else {
        panic!("both reset prims must be transform roots");
    };
    assert_eq!(scene[reset].name.as_deref(), Some("Reset"));
    assert_eq!(scene[identity].name.as_deref(), Some("Identity"));
    let [clip] = scene.animations.as_slice() else {
        panic!("expected the active translation clip");
    };
    assert_eq!(clip.duration, 1.0);
    assert_eq!(clip.channels.len(), 1);
    assert_eq!(clip.channels[0].timestamps, [0.0, 1.0]);
    let mut pose = ScenePose::from_rest(&scene).unwrap();
    assert_point(
        "authored pose",
        pose.worlds()[reset].transform_point3_f64([0.0; 3]),
        [2.0, 0.0, 0.0],
    );
    assert_point(
        "empty active order",
        pose.worlds()[identity].transform_point3_f64([0.0; 3]),
        [0.0; 3],
    );
    SceneEvaluator::new()
        .evaluate_clip(&scene, AnimationClipId(0), 0.5, &mut pose)
        .unwrap();
    assert_point(
        "sampled pose",
        pose.worlds()[reset].transform_point3_f64([0.0; 3]),
        [4.0, 0.0, 0.0],
    );
}
