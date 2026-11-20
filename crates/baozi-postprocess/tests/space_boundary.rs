mod common;

use baozi_core::{
    AttributeData, AttributeDomain, Axis, ConventionValue, FrontFaceWinding, Handedness,
    SceneSpaceField, SourceSpaceError, TargetSpace, ValidatedScene,
};
use baozi_postprocess::{
    CancellationOrigin, ControlCause, LengthRounding, NormalMode, NormalOptions,
    PostProcessCancellationToken, PostProcessCause, PostProcessControl, PostProcessOperation,
    PostProcessRunDisposition, PostProcessRunError, SpaceConversionOptions, convert_scene_space,
    generate_normals, triangulate_primitive,
};

const QUAD: &[u8] = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n\
    vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4\n";

fn reflected_centimeters() -> TargetSpace {
    TargetSpace::try_new(
        Handedness::Left,
        Axis::PositiveY,
        Axis::NegativeZ,
        0.01,
        FrontFaceWinding::CounterClockwise,
    )
    .unwrap()
}

fn options(target: TargetSpace) -> SpaceConversionOptions {
    SpaceConversionOptions {
        target,
        source_assumptions: Some(TargetSpace::STANDARD),
        length_rounding: LengthRounding::Allow,
    }
}

fn primitive(scene: &ValidatedScene) -> baozi_core::PrimitiveRef<'_> {
    scene.meshes().next().unwrap().primitives().next().unwrap()
}

fn dense_f32(attribute: baozi_core::AttributeRef<'_>, expected_lanes: u8) -> &[f32] {
    let AttributeData::DenseF32 { values, lanes } = attribute.data() else {
        panic!("fixture must retain dense F32 attributes");
    };
    assert_eq!(lanes, expected_lanes);
    values
}

#[test]
fn exact_axis_conversion_work_is_independent_of_shared_triangle_count() {
    let target = TargetSpace::try_new(
        Handedness::Right,
        Axis::PositiveZ,
        Axis::PositiveY,
        1.0,
        FrontFaceWinding::CounterClockwise,
    )
    .unwrap();
    let work = |faces| {
        let mut source = b"v 0 0 0\nv 1 0 0\nv 0 1 0\n".to_vec();
        for _ in 0..faces {
            source.extend_from_slice(b"f 1 2 3\n");
        }
        let mut scene = common::import_obj(&source).into_parts().0;
        let report =
            convert_scene_space(&mut scene, options(target), PostProcessControl::default())
                .expect("signed axis permutation must succeed");
        assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
        assert!(!common::space(&report).reverses_triangle_winding());
        let output = primitive(&scene);
        assert_eq!(output.face_count(), faces);
        assert_eq!(
            dense_f32(output.positions().unwrap(), 3),
            &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
        );
        assert!(
            output
                .indices()
                .unwrap()
                .chunks_exact(3)
                .all(|face| face == [0, 1, 2])
        );
        report.resources().consumed_work_actions()
    };
    assert_eq!(work(4096), work(32));
}

#[test]
fn rescaled_f32_planar_quad_keeps_its_rounded_positions_when_triangulated() {
    let b = 1.0_f32 + 2.0_f32.powi(-22);
    let source = format!(
        "v 0 0 0\nv 1 0 1\nv 1 1 {}\nv 0 1 {b}\nf 1 2 3 4\n",
        1.0 + b
    );
    let target = TargetSpace::try_new(
        Handedness::Right,
        Axis::PositiveY,
        Axis::NegativeZ,
        0.01,
        FrontFaceWinding::CounterClockwise,
    )
    .unwrap();
    let conversion = options(target);
    let control = PostProcessControl::default;
    let mut first = common::import_obj(source.as_bytes()).into_parts().0;
    let mut second = common::import_obj(source.as_bytes()).into_parts().0;
    let first_id = primitive(&first).id();
    triangulate_primitive(&mut first, first_id, control()).unwrap();
    convert_scene_space(&mut first, conversion, control()).unwrap();
    convert_scene_space(&mut second, conversion, control()).unwrap();
    let rounded = dense_f32(primitive(&second).positions().unwrap(), 3).to_vec();
    assert_ne!(
        f64::from(rounded[8]),
        f64::from(rounded[5]) + f64::from(rounded[11])
    );
    let second_id = primitive(&second).id();
    triangulate_primitive(&mut second, second_id, control()).unwrap();
    for scene in [&first, &second] {
        let output = primitive(scene);
        assert_eq!(output.face_count(), 2);
        assert_eq!(output.corner_count(), 6);
        assert_eq!(dense_f32(output.positions().unwrap(), 3), rounded);
    }

    let mut warped = common::import_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0.01\nv 0 1 0\nf 1 2 3 4\n")
        .into_parts()
        .0;
    let generation = warped.generation();
    let id = primitive(&warped).id();
    let rejection = triangulate_primitive(&mut warped, id, control()).unwrap_err();
    assert!(matches!(
        rejection,
        PostProcessRunError::Rejected {
            cause: PostProcessCause::Polygon {
                face: 0,
                issue: baozi_postprocess::TriangulationIssue::NonPlanar { .. },
            },
            ..
        }
    ));
    assert_eq!(warped.generation(), generation);
}

#[test]
fn triangulate_generate_and_convert_preserves_vertex_identity_and_corner_pairing() {
    for (mode, normal_domain, normal_rows) in [
        (NormalMode::Flat, AttributeDomain::Face, 2),
        (NormalMode::Smooth, AttributeDomain::Vertex, 4),
    ] {
        let (mut scene, import_evidence) = common::import_obj(QUAD).into_parts();
        let target = primitive(&scene).id();
        let triangles =
            triangulate_primitive(&mut scene, target, PostProcessControl::default()).unwrap();
        let target = common::geometry(&triangles)
            .resolve_primitive(&scene, target)
            .unwrap()
            .id();
        let normals = generate_normals(
            &mut scene,
            target,
            NormalOptions {
                mode,
                ..Default::default()
            },
            baozi_postprocess::TangentPolicy::Preserve,
            PostProcessControl::default(),
        )
        .unwrap();
        let input_generation = scene.generation();
        let source = primitive(&scene);
        let source_indices = source.indices().unwrap().to_vec();
        let source_uvs =
            dense_f32(source.texcoords(0, AttributeDomain::Corner).unwrap(), 2).to_vec();
        let source_space = scene.space();
        let uv_origin = source_space.uv_origin;
        assert!(
            source
                .attributes()
                .all(|attribute| attribute.tangent_conventions().is_none())
        );
        let conversion = options(reflected_centimeters());
        let report = convert_scene_space(&mut scene, conversion, PostProcessControl::default())
            .expect("the whole static Scene must convert atomically");
        assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
        assert_eq!(
            report.operation(),
            PostProcessOperation::ConvertSpace {
                input_generation,
                options: conversion
            }
        );
        assert_ne!(scene.generation(), input_generation);
        assert!(report.matches_scene(&scene));
        assert!(!import_evidence.matches_scene(&scene));
        let effects = common::space(&report);
        assert_eq!(effects.input_generation(), input_generation);
        assert_eq!(effects.output_generation(), scene.generation());
        assert_eq!(effects.source(), TargetSpace::STANDARD);
        assert_eq!(effects.target(), conversion.target);
        assert!(effects.reverses_triangle_winding());
        for field in [
            SceneSpaceField::Handedness,
            SceneSpaceField::UpAxis,
            SceneSpaceField::FrontAxis,
            SceneSpaceField::UnitScaleToMeters,
            SceneSpaceField::FrontFaceWinding,
        ] {
            assert!(effects.assumed_source_field(field));
        }
        assert!(!effects.assumed_source_field(SceneSpaceField::UvOrigin));
        let space = scene.space();
        assert_eq!(space.handedness, Handedness::Left);
        assert_eq!(space.up_axis, Axis::PositiveY);
        assert_eq!(space.front_axis, Axis::NegativeZ);
        assert_eq!(space.unit_scale_to_meters, Some(0.01));
        assert_eq!(space.front_face_winding, FrontFaceWinding::CounterClockwise);
        assert_eq!(space.uv_origin, uv_origin);
        let output = primitive(&scene);
        assert!(
            output
                .attributes()
                .all(|attribute| attribute.tangent_conventions().is_none())
        );
        assert_eq!(
            (
                output.vertex_count(),
                output.corner_count(),
                output.face_count()
            ),
            (4, 6, 2)
        );
        assert_eq!(
            dense_f32(output.positions().unwrap(), 3),
            &[
                0.0, 0.0, 0.0, -100.0, 0.0, 0.0, -100.0, 100.0, 0.0, 0.0, 100.0, 0.0
            ]
        );
        let indices = output.indices().unwrap();
        let uvs = dense_f32(output.texcoords(0, AttributeDomain::Corner).unwrap(), 2);
        for triangle in 0..2 {
            for (output_lane, source_lane) in [0, 2, 1].into_iter().enumerate() {
                let output_corner = triangle * 3 + output_lane;
                let source_corner = triangle * 3 + source_lane;
                assert_eq!(indices[output_corner], source_indices[source_corner]);
                assert_eq!(
                    &uvs[output_corner * 2..output_corner * 2 + 2],
                    &source_uvs[source_corner * 2..source_corner * 2 + 2]
                );
            }
        }
        assert!(output.normals(AttributeDomain::Corner).is_none());
        let generated_normals = output.normals(normal_domain).unwrap();
        assert_eq!(generated_normals.len(), normal_rows);
        assert_eq!(
            output.normals(AttributeDomain::Face).is_some(),
            mode == NormalMode::Flat
        );
        assert_eq!(
            output.normals(AttributeDomain::Vertex).is_some(),
            mode == NormalMode::Smooth
        );
        for normal in dense_f32(generated_normals, 3).as_chunks::<3>().0 {
            assert_eq!(normal, &[0.0, 0.0, 1.0]);
        }
        let output_generation = scene.generation();
        drop(scene);
        drop(import_evidence);
        drop(triangles);
        drop(normals);
        assert_eq!(effects.output_generation(), output_generation);
        assert_eq!(effects.target(), reflected_centimeters());
    }
}

#[test]
fn declaring_unknown_source_facts_is_a_change_and_a_second_conversion_is_unchanged() {
    let (mut scene, evidence) = common::canonical_triangle_import().into_parts();
    let original = scene.generation();
    let first = convert_scene_space(
        &mut scene,
        options(TargetSpace::STANDARD),
        PostProcessControl::default(),
    )
    .unwrap();
    assert_ne!(scene.generation(), original);
    assert!(!evidence.matches_scene(&scene));
    assert!(!common::space(&first).reverses_triangle_winding());
    let declared = scene.generation();
    drop(first);
    let unchanged = convert_scene_space(
        &mut scene,
        SpaceConversionOptions::default(),
        PostProcessControl::default(),
    )
    .unwrap();
    assert_eq!(scene.generation(), declared);
    assert_eq!(
        unchanged.disposition(),
        PostProcessRunDisposition::Unchanged
    );
    assert!(matches!(
        unchanged.outcome(),
        baozi_postprocess::PostProcessOutcome::Unchanged
    ));
    assert_eq!(
        dense_f32(primitive(&scene).positions().unwrap(), 3),
        &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
    );
}

#[test]
fn missing_source_facts_return_the_original_scene_and_typed_reason() {
    let (mut scene, evidence) = common::canonical_triangle_import().into_parts();
    let generation = scene.generation();
    let failure = convert_scene_space(
        &mut scene,
        SpaceConversionOptions::default(),
        PostProcessControl::default(),
    )
    .unwrap_err();
    assert_eq!(scene.generation(), generation);
    assert!(evidence.matches_scene(&scene));
    assert!(
        matches!(
            &failure,
            PostProcessRunError::Rejected {
                operation: PostProcessOperation::ConvertSpace { .. },
                cause: PostProcessCause::SourceSpace(SourceSpaceError::MissingSourceConvention {
                    field: SceneSpaceField::Handedness
                }),
                ..
            }
        ),
        "the rejection must retain the missing source convention: {failure:?}"
    );
}

#[test]
fn source_assumptions_cannot_override_known_scene_facts() {
    let mut scene = common::canonical_triangle_scene();
    let report = convert_scene_space(
        &mut scene,
        options(TargetSpace::STANDARD),
        PostProcessControl::default(),
    )
    .unwrap();
    let generation = scene.generation();
    let failure = convert_scene_space(
        &mut scene,
        SpaceConversionOptions {
            target: TargetSpace::STANDARD,
            source_assumptions: Some(reflected_centimeters()),
            length_rounding: LengthRounding::Allow,
        },
        PostProcessControl::default(),
    )
    .unwrap_err();
    assert_eq!(scene.generation(), generation);
    assert!(report.matches_scene(&scene));
    let PostProcessRunError::Rejected {
        operation: PostProcessOperation::ConvertSpace { .. },
        cause:
            PostProcessCause::SourceSpace(SourceSpaceError::SourceAssumptionConflict {
                field: SceneSpaceField::Handedness,
                declared: ConventionValue::Handedness(Handedness::Right),
                assumed: ConventionValue::Handedness(Handedness::Left),
            }),
        ..
    } = &failure
    else {
        panic!("the rejection must retain the declared and assumed handedness: {failure:?}");
    };
}

#[test]
fn cancelled_and_expired_conversion_preserve_the_original_scene() {
    for cancelled in [true, false] {
        let (mut scene, evidence) = common::canonical_triangle_import().into_parts();
        let generation = scene.generation();
        let cancellation = PostProcessCancellationToken::new();
        let (control, expected) = if cancelled {
            cancellation.cancel();
            (
                PostProcessControl::default().with_cancellation(cancellation),
                ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal,
                },
            )
        } else {
            (
                PostProcessControl::default()
                    .with_deadline(std::time::Instant::now() - std::time::Duration::from_secs(1)),
                ControlCause::DeadlineExceeded,
            )
        };
        let failure =
            convert_scene_space(&mut scene, options(reflected_centimeters()), control).unwrap_err();
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        let PostProcessRunError::Rejected {
            operation: PostProcessOperation::ConvertSpace { .. },
            cause: PostProcessCause::Control(cause),
            ..
        } = &failure
        else {
            panic!("the conversion must retain its control rejection: {failure:?}");
        };
        assert_eq!(*cause, expected);
    }
}

#[test]
fn whole_scene_conversion_and_detached_evidence_fit_a_one_mib_stack() {
    let mut scene = common::canonical_triangle_scene();
    let success = std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(move || {
            let report = convert_scene_space(
                &mut scene,
                options(reflected_centimeters()),
                PostProcessControl::default(),
            )
            .expect("conversion must fit an ordinary caller stack");
            (scene, report)
        })
        .unwrap()
        .join()
        .expect("conversion thread");
    let (scene, report) = success;
    let output = scene.generation();
    drop(scene);
    std::thread::spawn(move || {
        let effects = common::space(&report);
        assert_eq!(effects.output_generation(), output);
        assert_eq!(effects.source(), TargetSpace::STANDARD);
        assert_eq!(effects.target(), reflected_centimeters());
    })
    .join()
    .unwrap();
}
