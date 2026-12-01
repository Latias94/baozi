use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
use std::fmt::Display;
use std::mem::size_of;

use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, Axis, EulerOrder,
    Handedness, NodeId, Scene, SceneSpace, Vec3,
};
use baozi_format_bvh::BvhImporter;
use baozi_import::{
    CancellationToken, FormatImporter, FormatInfo, FormatRegistry, ImportContext, ImportError,
    ImportErrorKind, ImportLimits, ImportMode, ImportReport, Importer, MatchConfidence, ProbeInput,
    Severity,
};

const ROOT: &str = "HIERARCHY\nROOT Hips{OFFSET 0 0 0 CHANNELS 3 Xrotation Yrotation Zrotation}\n";
const CHAIN: &str = "HIERARCHY\nROOT Hips{OFFSET 0 0 0 CHANNELS 3 Xrotation Yrotation Zrotation\n\
    JOINT Knee{OFFSET 0 -1 0 CHANNELS 3 Zrotation Xrotation Yrotation\n\
    End Site{OFFSET 0 -2 0}}}\n";

fn fixture(hierarchy: &str, frames: impl Display, time: &str, rows: &str) -> String {
    format!("{hierarchy}MOTION\nFrames: {frames}\nFrame Time: {time}\n{rows}")
}

fn importer(mode: ImportMode) -> Importer {
    let mut registry = FormatRegistry::new();
    registry.register(BvhImporter).unwrap();
    Importer::new(registry).with_mode(mode)
}

fn read(source: &str, mode: ImportMode) -> Result<ImportReport, ImportError> {
    importer(mode).read_bytes("capture.bvh", source.as_bytes())
}

fn samples(channel: &AnimationChannel) -> &[[f32; 3]] {
    let AnimationValues::Vec3(samples) = &channel.values else {
        panic!("expected Vec3 samples");
    };
    samples
}

fn assert_angles(actual: [f32; 3], expected: [f32; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
    }
}

fn assert_strict_error(source: &str, code: &str) -> ImportError {
    let error = read(source, ImportMode::Strict).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    assert!(
        error.diagnostics().iter().any(|diagnostic| {
            diagnostic.code == code
                && diagnostic.severity == Severity::Error
                && diagnostic.location.as_ref() == error.location()
        }),
        "{error:?}"
    );
    error
}

#[test]
fn detects_leading_header_tokens_with_or_without_an_extension() {
    let info = BvhImporter.info();
    assert_eq!(info.id, "bvh");
    assert_eq!(info.name, "Biovision Hierarchy (BVH)");
    assert_eq!(info.extensions, &["bvh"]);

    for header in [
        b"HIERARCHY\nROOT Hips".as_slice(),
        b"\xef\xbb\xbf \r\nHIERARCHY\tROOT ",
    ] {
        for ext in [None, Some("bvh"), Some("txt")] {
            assert_eq!(
                BvhImporter.can_read(&ProbeInput::new(header, ext, None)),
                MatchConfidence::High
            );
        }
    }
    for header in [
        b"HIERARCHY ROOTED ".as_slice(),
        b"HIERARCHY2 ROOT ",
        b"prefix HIERARCHY ROOT ",
    ] {
        assert_eq!(
            BvhImporter.can_read(&ProbeInput::new(header, None, None)),
            MatchConfidence::None
        );
        assert_eq!(
            BvhImporter.can_read(&ProbeInput::new(header, Some("BVH"), None)),
            MatchConfidence::ExtensionOnly
        );
    }
    let source = fixture(ROOT, 0, "1", "");
    let report = importer(ImportMode::Strict)
        .read_bytes("capture.txt", source.as_bytes())
        .unwrap();
    assert_eq!(report.format, info);
}

#[test]
fn projects_offsets_end_sites_and_translation_keys_in_authored_space() {
    let hierarchy = "HIERARCHY\nROOT Rig:Hips{OFFSET 1 2 3\n\
        CHANNELS 6 Yposition Zposition Xposition Zrotation Xrotation Yrotation\n\
        JOINT Knee{OFFSET 0 5 0\n\
        CHANNELS 6 Zrotation Zposition Yrotation Xposition Xrotation Yposition\n\
        End Site{OFFSET 0 0 -2}}\n\
        JOINT Arm{OFFSET 4 0 0 CHANNELS 3 Xrotation Yrotation Zrotation\n\
        End Site{OFFSET 1 0 0}}}\n";
    let source = fixture(
        hierarchy,
        2,
        ".25",
        "20 30 10 90 45 -90 90 7 0 6 45 8 0 0 0\n\n2 3 1 180 90 0 0 0 0 0 0 0 0 0 0",
    );
    let source = format!("\u{feff}{}", source.replace('\n', "\r\n"));
    let report = read(&source, ImportMode::Strict).unwrap();
    let scene = report.scene;
    let [hips, knee, knee_end, arm, arm_end] = [0, 1, 2, 3, 4].map(NodeId::new);
    assert!(report.diagnostics.is_empty());
    assert_eq!(
        scene.space,
        SceneSpace {
            handedness: Some(Handedness::RightHanded),
            up_axis: Some(Axis::PosY),
            ..SceneSpace::UNKNOWN
        }
    );
    assert_eq!(scene.roots, [hips]);
    assert_eq!(scene.nodes.len(), 5);
    assert_eq!(scene[hips].name.as_deref(), Some("Rig:Hips"));
    assert_eq!(scene[hips].children, [knee, arm]);
    assert_eq!(scene[knee].children, [knee_end]);
    assert_eq!(scene[arm].children, [arm_end]);
    assert_eq!(scene[knee_end].parent, Some(knee));
    assert_eq!(scene[arm_end].name.as_deref(), Some("End Site"));
    let world = scene.compute_world_transforms();
    assert_eq!(
        world[knee_end].transform_point3(Vec3::ZERO),
        Vec3::new(1.0, 7.0, 1.0)
    );
    assert_eq!(
        world[arm_end].transform_point3(Vec3::ZERO),
        Vec3::new(6.0, 2.0, 3.0)
    );

    let [clip] = scene.animations.as_slice() else {
        panic!("expected one clip");
    };
    assert_eq!(clip.duration, 0.25);
    assert_eq!(clip.channels.len(), 5);
    for track in &clip.channels {
        assert_eq!(track.timestamps, [0.0, 0.25]);
        assert_eq!(track.interpolation, AnimationInterpolation::Linear);
    }
    let [
        root_translation,
        root_rotation,
        knee_translation,
        knee_rotation,
        arm_rotation,
    ] = clip.channels.as_slice()
    else {
        panic!("expected two translation and three rotation channels");
    };
    assert_eq!(
        root_translation.target,
        AnimationTarget::NodeTranslation(hips)
    );
    assert_eq!(
        samples(root_translation),
        [[11.0, 22.0, 33.0], [2.0, 4.0, 6.0]]
    );
    assert_eq!(
        root_rotation.target,
        AnimationTarget::NodeEulerRotation {
            node: hips,
            order: EulerOrder::Zxy
        }
    );
    assert_angles(
        samples(root_rotation)[0],
        [FRAC_PI_4, -FRAC_PI_2, FRAC_PI_2],
    );
    assert_angles(samples(root_rotation)[1], [FRAC_PI_2, 0.0, PI]);
    assert_eq!(
        knee_translation.target,
        AnimationTarget::NodeTranslation(knee)
    );
    assert_eq!(
        samples(knee_translation),
        [[6.0, 13.0, 7.0], [0.0, 5.0, 0.0]]
    );
    assert_eq!(
        knee_rotation.target,
        AnimationTarget::NodeEulerRotation {
            node: knee,
            order: EulerOrder::Zyx
        }
    );
    assert_angles(samples(knee_rotation)[0], [FRAC_PI_4, 0.0, FRAC_PI_2]);
    assert_eq!(
        arm_rotation.target,
        AnimationTarget::NodeEulerRotation {
            node: arm,
            order: EulerOrder::Xyz
        }
    );
    scene.validate().unwrap();
}

#[test]
fn imports_each_intrinsic_axis_order_with_xyz_radian_values() {
    for (order, channels, values) in [
        (
            EulerOrder::Xyz,
            "Xrotation Yrotation Zrotation",
            "90 -45 180",
        ),
        (
            EulerOrder::Xzy,
            "Xrotation Zrotation Yrotation",
            "90 180 -45",
        ),
        (
            EulerOrder::Yxz,
            "Yrotation Xrotation Zrotation",
            "-45 90 180",
        ),
        (
            EulerOrder::Yzx,
            "Yrotation Zrotation Xrotation",
            "-45 180 90",
        ),
        (
            EulerOrder::Zxy,
            "Zrotation Xrotation Yrotation",
            "180 90 -45",
        ),
        (
            EulerOrder::Zyx,
            "Zrotation Yrotation Xrotation",
            "180 -45 90",
        ),
    ] {
        let source = format!(
            "HIERARCHY\nROOT Hip {{OFFSET 0 0 0 CHANNELS 3 {channels}}}\nMOTION\nFrames :1\nFrame Time:0.25\n{values}"
        );
        let scene = read(&source, ImportMode::Strict).unwrap().scene;
        let clip = &scene.animations[0];
        let [track] = clip.channels.as_slice() else {
            panic!("expected one Euler track");
        };
        assert_eq!(
            track.target,
            AnimationTarget::NodeEulerRotation {
                node: NodeId::new(0),
                order
            }
        );
        assert_angles(samples(track)[0], [FRAC_PI_2, -FRAC_PI_4, PI]);
        assert_eq!(clip.duration, 0.0);
        assert_eq!(track.timestamps, [0.0]);
    }
}

#[test]
fn zero_frames_preserve_only_the_rest_hierarchy() {
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = read(&fixture(CHAIN, 0, "1e-2", "\r\n\t\n"), mode).unwrap();
        assert_eq!(report.scene.nodes.len(), 3);
        assert!(report.scene.animations.is_empty());
        assert!(report.diagnostics.is_empty());
    }
}

#[test]
fn multiple_roots_share_motion_rows_in_hierarchy_order() {
    let hierarchy =
        format!("{ROOT}ROOT Wrist {{ OFFSET 1 0 0 CHANNELS 3 Zrotation Xrotation Yrotation }}\n");
    let source = fixture(&hierarchy, 1, "0.25", "90 0 0 180 0 0\n");
    let scene = read(&source, ImportMode::Strict).unwrap().scene;
    assert_eq!(scene.roots, [NodeId::new(0), NodeId::new(1)]);
    let [first, second] = scene.animations[0].channels.as_slice() else {
        panic!("expected one track per root");
    };
    assert_angles(samples(first)[0], [FRAC_PI_2, 0.0, 0.0]);
    assert_angles(samples(second)[0], [0.0, 0.0, PI]);
}

#[test]
fn truncated_rows_preserve_only_the_complete_prefix_in_lenient_mode() {
    for rows in ["0 0 0 0 0 0\n20 30\n6 5 4 3 2 1\n", "0 0 0 0 0 0\r", ""] {
        let source = fixture(CHAIN, 3, "0.25", rows);
        assert_strict_error(&source, "bvh.truncated_frames");
        let report = read(&source, ImportMode::Lenient).unwrap();
        let [diagnostic] = report.diagnostics.as_slice() else {
            panic!("expected one warning");
        };
        assert_eq!(diagnostic.code, "bvh.truncated_frames");
        assert_eq!(diagnostic.severity, Severity::Warning);
        if rows.is_empty() {
            assert!(report.scene.animations.is_empty());
        } else {
            let clip = &report.scene.animations[0];
            assert_eq!(clip.duration, 0.0);
            assert_eq!(clip.channels.len(), 2);
            assert!(
                clip.channels
                    .iter()
                    .all(|channel| channel.timestamps == [0.0] && samples(channel) == [[0.0; 3]])
            );
        }
        if rows.contains("20 30") {
            let location = diagnostic.location.as_ref().unwrap();
            assert_eq!(location.line, Some(9));
            assert_eq!(&source[location.byte_span.clone().unwrap()], "20 30");
        }
    }
}

#[test]
fn duplicate_names_keep_distinct_node_targets_in_lenient_mode() {
    let hierarchy = CHAIN.replace("Knee", "Hips");
    let source = fixture(&hierarchy, 1, "1", "0 0 0 90 0 0\n");
    let error = assert_strict_error(&source, "bvh.duplicate_joint_name");
    assert_eq!(error.location().unwrap().line, Some(3));
    let report = read(&source, ImportMode::Lenient).unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "bvh.duplicate_joint_name");
    assert_eq!(report.scene.nodes[0].name.as_deref(), Some("Hips"));
    assert_eq!(report.scene.nodes[1].name.as_deref(), Some("Hips"));
    let channels = &report.scene.animations[0].channels;
    assert_eq!(
        channels[0].target,
        AnimationTarget::NodeEulerRotation {
            node: NodeId::new(0),
            order: EulerOrder::Xyz
        }
    );
    assert_eq!(
        channels[1].target,
        AnimationTarget::NodeEulerRotation {
            node: NodeId::new(1),
            order: EulerOrder::Zxy
        }
    );
    assert_angles(samples(&channels[1])[0], [0.0, 0.0, FRAC_PI_2]);
}

#[test]
fn invalid_frame_time_is_diagnosed_and_can_fall_back_to_thirty_fps() {
    for time in ["0", "-0.1", "NaN", "inf", "invalid", "1e308"] {
        let source = fixture(ROOT, 3, time, "0 0 0\n0 0 0\n0 0 0\n");
        let error = assert_strict_error(&source, "bvh.invalid_frame_time");
        let location = error.location().unwrap();
        assert_eq!(location.line, Some(5));
        assert_eq!(&source[location.byte_span.clone().unwrap()], time);
        let report = read(&source, ImportMode::Lenient).unwrap();
        assert_eq!(report.diagnostics[0].code, "bvh.invalid_frame_time");
        assert_eq!(
            report.scene.animations[0].channels[0].timestamps,
            [0.0, 1.0 / 30.0, 2.0 / 30.0]
        );
    }
}

#[test]
fn malformed_hierarchy_and_invalid_motion_values_fail_in_both_modes() {
    let bad_hierarchies = [
        ROOT.replace("Xrotation", "Yrotation"),
        ROOT.replace("Xrotation", "Xposition"),
        ROOT.replace("Zrotation", "Zscale"),
        ROOT.replace("CHANNELS 3", "CHANNELS 99"),
        ROOT.replace("OFFSET 0", "OFFSET inf"),
        ROOT.replace('}', ""),
        CHAIN.replace("End Site", "End Invalid"),
    ];
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        for hierarchy in &bad_hierarchies {
            assert!(matches!(
                read(&fixture(hierarchy, 0, "1", ""), mode)
                    .unwrap_err()
                    .kind(),
                ImportErrorKind::InvalidData { .. }
            ));
        }
        for rows in [
            "0 0 NaN",
            "0 0 nope",
            "0 0 1e100",
            "0 0 0 0",
            "0 0 0\n0 0 0\n",
        ] {
            assert!(matches!(
                read(&fixture(ROOT, 1, "1", rows), mode).unwrap_err().kind(),
                ImportErrorKind::InvalidData { .. }
            ));
        }
        let overflowing_translation = "HIERARCHY ROOT Hip { OFFSET 3e38 0 0 CHANNELS 6 Xposition Yposition Zposition Xrotation Yrotation Zrotation }\n";
        assert!(matches!(
            read(
                &fixture(overflowing_translation, 1, "1", "3e38 0 0 0 0 0"),
                mode
            )
            .unwrap_err()
            .kind(),
            ImportErrorKind::InvalidData { .. }
        ));
    }
}

#[test]
fn node_and_depth_limits_include_the_root_and_each_end_site() {
    let source = fixture(CHAIN, 0, "0.25", "");
    let limits = ImportLimits::new().with_max_nodes(3).with_max_depth(3);
    importer(ImportMode::Strict)
        .with_limits(limits)
        .read_bytes("limits.bvh", source.as_bytes())
        .unwrap();

    for (limits, resource, actual, maximum) in [
        (limits.with_max_nodes(2), "nodes", 3, 2),
        (limits.with_max_depth(2), "node depth", 3, 2),
        (limits.with_max_nodes(0), "nodes", 1, 0),
        (limits.with_max_depth(0), "node depth", 1, 0),
    ] {
        let error = importer(ImportMode::Lenient)
            .with_limits(limits)
            .read_bytes("limits.bvh", source.as_bytes())
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: name, actual: count, maximum: limit } if (*name, *count, *limit) == (resource, actual, maximum)),
            "{error:?}"
        );
    }
}

#[test]
fn declared_frame_count_does_not_drive_allocation_and_key_bytes_are_charged() {
    fn limited(source: &str, bytes: u64) -> Result<ImportReport, ImportError> {
        importer(ImportMode::Lenient)
            .with_limits(ImportLimits::new().with_max_total_bytes(bytes))
            .read_bytes("limits.bvh", source.as_bytes())
    }

    let one = fixture(ROOT, 1, ".25", "0 0 0\n");
    let first_key_limit = (one.len() as u64..4096)
        .find(|&bytes| limited(&one, bytes).is_ok())
        .unwrap();
    let huge = fixture(ROOT, u64::MAX, ".25", "0 0 0\n");
    let report = limited(&huge, first_key_limit + (huge.len() - one.len()) as u64).unwrap();
    assert_eq!(report.diagnostics[0].code, "bvh.truncated_frames");
    assert_eq!(report.scene.animations[0].channels[0].timestamps, [0.0]);

    let two = fixture(ROOT, 2, ".25", "0 0 0\n0 0 0\n");
    let second_key_limit =
        first_key_limit + (two.len() - one.len() + size_of::<f64>() + size_of::<[f32; 3]>()) as u64;
    let report = limited(&two, second_key_limit).unwrap();
    assert_eq!(
        report.scene.animations[0].channels[0].timestamps,
        [0.0, 0.25]
    );
    let error = limited(&two, second_key_limit - 1).unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: "BVH decoded bytes", actual, maximum } if (*actual, *maximum) == (second_key_limit, second_key_limit - 1)),
        "{error:?}"
    );
}

#[test]
fn a_failed_decode_releases_its_scene_and_key_reservations() {
    struct CheckBudget;

    impl FormatImporter for CheckBudget {
        fn info(&self) -> FormatInfo {
            BvhImporter.info()
        }

        fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
            let before = ctx.budget().used();
            let error = BvhImporter.import(ctx).unwrap_err();
            assert_eq!(ctx.budget().used(), before);
            Err(error)
        }
    }

    let mut registry = FormatRegistry::new();
    registry.register(CheckBudget).unwrap();
    let source = fixture(ROOT, 2, "1", "0 0 0\n0 NaN 0\n");
    let error = Importer::new(registry)
        .read_bytes("capture.bvh", source.as_bytes())
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
}

#[test]
fn cancellation_during_import_is_preserved_as_cancellation() {
    let cancellation = CancellationToken::new();
    let source = fixture(CHAIN, 1, "1", "0 0 0 0 0 0\n");
    let error = importer(ImportMode::Strict)
        .with_cancellation(cancellation.clone())
        .with_progress(move |event| {
            if event.stage == "bvh-motion" {
                cancellation.cancel();
            }
        })
        .read_bytes("cancelled.bvh", source.as_bytes())
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
}

#[test]
fn joint_names_containing_spaces_are_accepted() {
    let bvh = "\
HIERARCHY
ROOT Left Hip
{
    OFFSET 0 0 0
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT Left Forearm {
        OFFSET 0 1 0
        CHANNELS 3 Zrotation Xrotation Yrotation
        End Site
        {
            OFFSET 0 1 0
        }
    }
}
MOTION
Frames: 1
Frame Time: 0.0333333333
0 0 0 10 20 30
";
    let report = importer(ImportMode::Strict)
        .read_bytes("spaced.bvh", bvh.as_bytes())
        .unwrap();
    assert_eq!(report.scene.nodes[0].name.as_deref(), Some("Left Hip"));
    assert_eq!(report.scene.nodes[1].name.as_deref(), Some("Left Forearm"));
}
