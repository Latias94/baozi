use baozi_core::{AnimationInterpolation, AnimationTarget, AnimationValues, MeshInstanceId};
use baozi_format_fbx::FbxImporter;
use baozi_import::{ImportErrorKind, ImportLimits, ImportMode, Importer};

const CUBIC: &str = include_str!("../fixtures/deform_inbetween_cubic.fbx");

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(FbxImporter).with_mode(mode)
}

#[test]
fn cubic_in_between_keeps_all_three_crossings_per_segment() {
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = importer(mode)
            .read_bytes("cubic.fbx", CUBIC.as_bytes())
            .unwrap();
        assert!(report.diagnostics.is_empty());
        assert_eq!(
            report.scene.meshes[0].default_morph_weights,
            [0.5, 0.5, 0.0]
        );
        let clip = &report.scene.animations[0];
        assert_eq!(clip.channels.len(), 3);
        for (index, track) in clip.channels.iter().enumerate() {
            assert_eq!(
                track.target,
                AnimationTarget::SparseMorphWeight {
                    instance: MeshInstanceId(0),
                    target_index: index as u32,
                }
            );
            assert_eq!(track.interpolation, AnimationInterpolation::CubicSpline);
            assert_eq!(track.timestamps.len(), 5);
            for (&time, expected) in track.timestamps.iter().zip([0.0, 0.25, 0.5, 0.75, 1.0]) {
                assert!((time - expected).abs() < 1e-13, "{time} vs {expected}");
            }
        }
        let AnimationValues::Scalar(rows) = &clip.channels[0].values else {
            panic!("expected scalar hat weights");
        };
        assert_eq!(
            &rows[3..12],
            &[
                -32.0 / 30.0,
                0.0,
                0.0,
                0.0,
                0.0,
                16.0 / 30.0,
                -32.0 / 30.0,
                0.0,
                0.0
            ]
        );
    }
}

#[test]
fn linear_in_between_inserts_fractional_tick_crossings_and_extrapolates_the_final_ramp() {
    let source = CUBIC
        .replace("a: 0,46186158000", "a: 0,10")
        .replace("a: 36,84", "a: -10,120")
        .replace("a: 1032,4", "a: 4,4");
    let report = importer(ImportMode::Strict)
        .read_bytes("linear.fbx", source.as_bytes())
        .unwrap();
    let tracks = &report.scene.animations[0].channels;
    let duration = 10.0 / 46_186_158_000.0;
    for (index, (crossings, weights)) in [
        (&[40.0, 70.0][..], &[-1.0 / 3.0, 1.0, 0.0, 0.0][..]),
        (&[40.0, 70.0, 110.0][..], &[0.0, 0.0, 1.0, 0.0, -0.5][..]),
        (&[70.0, 110.0][..], &[0.0, 0.0, 1.0, 1.5][..]),
    ]
    .into_iter()
    .enumerate()
    {
        let track = &tracks[index];
        assert_eq!(track.interpolation, AnimationInterpolation::Linear);
        assert_eq!(track.values, AnimationValues::Scalar(weights.to_vec()));
        assert_eq!(track.timestamps.len(), crossings.len() + 2);
        for (&actual, &crossing) in track.timestamps[1..].iter().zip(crossings) {
            assert!((actual / duration - crossing / 130.0).abs() < 1e-13);
        }
    }
}

#[test]
fn standard_morph_tracks_follow_the_projection_of_the_animated_in_between_tracks() {
    let source = CUBIC
        .replace(
            "Objects: {",
            r#"Objects: {
    Deformer: 12, "SubDeformer::Standard", "BlendShapeChannel" {}
    Geometry: 13, "Geometry::Standard", "Shape" {
        Indexes: *1 { a: 0 }
        Vertices: *3 { a: 1,1,0 }
    }
    AnimationCurveNode: 14, "AnimCurveNode::Standard", "" {}
    AnimationCurve: 15, "AnimCurve::Standard", "" {
        KeyTime: *2 { a: 0,46186158000 }
        KeyValueFloat: *2 { a: 0,100 }
        KeyAttrFlags: *1 { a: 4 }
        KeyAttrRefCount: *1 { a: 2 }
    }"#,
        )
        .replace(
            "Connections: {",
            r#"Connections: {
    C: "OO",12,3
    C: "OO",13,12
    C: "OO",14,9
    C: "OP",14,12,"DeformPercent"
    C: "OP",15,14,"d|DeformPercent""#,
        );
    let report = importer(ImportMode::Strict)
        .read_bytes("mixed.fbx", source.as_bytes())
        .unwrap();
    let scene = report.scene;
    scene.validate().unwrap();
    let targets = &scene.meshes[0].morph_targets;
    let standard = targets
        .iter()
        .position(|target| target.name.as_deref() == Some("Standard"))
        .unwrap();
    let tracks = &scene.animations[0].channels;
    assert_eq!(tracks.len(), 4);
    assert!(
        tracks
            .iter()
            .all(|track| matches!(track.target, AnimationTarget::SparseMorphWeight { .. }))
    );
    let track = tracks
        .iter()
        .find(|track| {
            track.target
                == AnimationTarget::SparseMorphWeight {
                    instance: MeshInstanceId(0),
                    target_index: standard as u32,
                }
        })
        .unwrap();
    assert_eq!(track.values, AnimationValues::Scalar(vec![0.0, 1.0]));

    let source = source
        .replace("a: 36,84", "a: 45,45")
        .replace("a: 1032,4", "a: 4,4");
    let report = importer(ImportMode::Strict)
        .read_bytes("idle.fbx", source.as_bytes())
        .unwrap();
    let tracks = &report.scene.animations[0].channels;
    assert_eq!(tracks.len(), 1);
    assert_eq!(
        tracks[0].target,
        AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId(0))
    );
    assert_eq!(
        tracks[0].values,
        AnimationValues::MorphWeights {
            target_count: 4,
            values: vec![0.0, 0.5, 0.5, 0.0, 1.0, 0.5, 0.5, 0.0],
        }
    );
}

#[test]
fn in_between_budget_admission_covers_animation_expansion() {
    let source = CUBIC.replace("a: 1032,4", "a: 4,4");
    let fits = |source: &str, max_bytes| match importer(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_total_bytes(max_bytes))
        .read_bytes("budget.fbx", source.as_bytes())
    {
        Ok(_) => true,
        Err(error) => {
            assert!(
                matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }),
                "{error}"
            );
            false
        }
    };
    let (mut low, mut high) = (0, 32 * 1024);
    assert!(fits(&source, high));
    while high - low > 1 {
        let budget = low + (high - low) / 2;
        if fits(&source, budget) {
            high = budget;
        } else {
            low = budget;
        }
    }
    assert!(!fits(CUBIC, high + (CUBIC.len() - source.len()) as u64));
    assert!(fits(CUBIC, 32 * 1024));
}

#[test]
fn steep_in_between_endpoint_crossing_does_not_drop_morph_channel() {
    let source = CUBIC
        .replace("a: 36,84", "a: -1e10,30.000000000000004")
        .replace("a: 1032,4", "a: 4,4");
    let report = importer(ImportMode::Strict)
        .read_bytes("steep.fbx", source.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert!(
        !report.scene.animations[0].channels.is_empty(),
        "endpoint-collapsed crossing must not drop morph channels"
    );
}

#[test]
fn non_monotonic_ascii_full_weights_fall_back_in_lenient_mode() {
    let source = CUBIC.replace("a: 30,60,100", "a: 60,30,100");
    assert!(
        importer(ImportMode::Strict)
            .read_bytes("bad_weights.fbx", source.as_bytes())
            .is_err()
    );
    let report = importer(ImportMode::Lenient)
        .read_bytes("bad_weights.fbx", source.as_bytes())
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "fbx.blend_inbetween"),
        "{:?}",
        report.diagnostics
    );
}
