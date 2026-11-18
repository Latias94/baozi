mod common;

use baozi_core::{AttributeData, AttributeDomain, AttributeSemanticRef};
use baozi_postprocess::{
    CancellationOrigin, ControlCause, ExistingNormals, GeometryFieldEffects, NormalIssue,
    NormalMode, NormalOptions, PostProcessCancellationToken, PostProcessCause, PostProcessControl,
    PostProcessOperation, PostProcessRunDisposition, PostProcessRunError, generate_normals,
};
use common::import_obj;

const TWO_FACES: &[u8] = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\n\
    vt 0 0\nvt 1 0\nvt 0 1\nvt 1 1\ns 1\nf 1/1 2/2 3/3\nf 1/4 4/3 2/2\n";

fn assert_vector(actual: &[f32], expected: [f32; 3]) {
    assert_eq!(actual.len(), 3);
    for (actual, expected) in actual.iter().zip(expected) {
        assert!((actual - expected).abs() < 2.0e-6, "{actual} != {expected}");
    }
}

#[test]
fn smooth_normals_cross_uv_seams_and_keep_authored_data() {
    let (mut scene, import_evidence) = import_obj(TWO_FACES).into_parts();
    let source = scene.meshes().next().unwrap().primitives().next().unwrap();
    let target = source.id();
    let indices = source.indices().unwrap().to_vec();
    let AttributeData::DenseF32 {
        values: texcoords, ..
    } = source.texcoords(0, AttributeDomain::Corner).unwrap().data()
    else {
        panic!("UV fixture");
    };
    let texcoords = texcoords.to_vec();
    let result = generate_normals(
        &mut scene,
        target,
        NormalOptions::default(),
        baozi_postprocess::TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .expect("smooth normals should publish");
    let report = result;
    assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
    assert_eq!(
        report.operation(),
        PostProcessOperation::GenerateNormals {
            target,
            options: NormalOptions {
                mode: NormalMode::Smooth,
                ..NormalOptions::default()
            }
        }
    );
    assert!(!import_evidence.matches_scene(&scene));
    let geometry = common::geometry(&report);
    let output = geometry.resolve_primitive(&scene, target).unwrap();
    assert_eq!(output.indices().unwrap(), indices);
    assert_eq!(
        output.normals(AttributeDomain::Vertex).unwrap().domain(),
        AttributeDomain::Vertex
    );
    assert!(output.normals(AttributeDomain::Corner).is_none());
    let AttributeData::DenseF32 { values, lanes: 3 } =
        output.normals(AttributeDomain::Vertex).unwrap().data()
    else {
        panic!("normal values");
    };
    let shared = [
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    let normals = values.as_chunks::<3>().0;
    assert_eq!(normals.len(), 4);
    for (corner, &vertex) in indices.iter().enumerate() {
        assert_vector(
            &normals[vertex as usize],
            if matches!(corner, 0 | 1 | 3 | 5) {
                shared
            } else if corner == 2 {
                [0.0, 0.0, 1.0]
            } else {
                [0.0, 1.0, 0.0]
            },
        );
    }
    let AttributeData::DenseF32 { values, .. } =
        output.texcoords(0, AttributeDomain::Corner).unwrap().data()
    else {
        panic!("UV values");
    };
    assert_eq!(values, texcoords);
    assert!(
        output
            .attributes()
            .map(|attribute| attribute.semantic())
            .eq([
                AttributeSemanticRef::Position,
                AttributeSemanticRef::Normal,
                AttributeSemanticRef::Texcoord(0),
                AttributeSemanticRef::SmoothingGroup,
            ])
    );
    drop(scene);
    drop(import_evidence);
    assert_eq!(geometry.selected_target_count(), 1);
    assert_eq!(geometry.remaps().len(), 0);
    assert_eq!(
        geometry.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            ..Default::default()
        }
    );
}

#[test]
fn flat_normals_and_zero_smoothing_groups_keep_hard_edges() {
    for (source, mode) in [
        (TWO_FACES.to_vec(), NormalMode::Flat),
        (
            String::from_utf8(TWO_FACES.to_vec())
                .unwrap()
                .replace("s 1", "s off")
                .into_bytes(),
            NormalMode::Smooth,
        ),
    ] {
        let mut scene = import_obj(&source).into_parts().0;
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let options = NormalOptions {
            mode,
            ..NormalOptions::default()
        };
        let report = generate_normals(
            &mut scene,
            target,
            options,
            baozi_postprocess::TangentPolicy::Preserve,
            PostProcessControl::default(),
        )
        .unwrap();
        let primitive = common::geometry(&report)
            .resolve_primitive(&scene, target)
            .unwrap();
        let (domain, expected_rows) = if mode == NormalMode::Flat {
            (AttributeDomain::Face, 2)
        } else {
            (AttributeDomain::Corner, 6)
        };
        let normal = primitive.normals(domain).unwrap();
        assert_eq!(normal.len(), expected_rows);
        assert!(primitive.normals(AttributeDomain::Vertex).is_none());
        assert!(
            primitive
                .normals(if domain == AttributeDomain::Face {
                    AttributeDomain::Corner
                } else {
                    AttributeDomain::Face
                })
                .is_none()
        );
        let AttributeData::DenseF32 { values, .. } = normal.data() else {
            panic!("flat normal values");
        };
        for (row, normal) in values.as_chunks::<3>().0.iter().enumerate() {
            assert_vector(
                normal,
                if row < expected_rows / 2 {
                    [0.0, 0.0, 1.0]
                } else {
                    [0.0, 1.0, 0.0]
                },
            );
        }
    }
}

#[test]
fn authored_normals_require_explicit_replacement() {
    let fixture = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 1 0 0\nf 1//1 2//1 3//1\n";
    let mut scene = import_obj(fixture).into_parts().0;
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let generation = scene.generation();
    let report = generate_normals(
        &mut scene,
        target,
        NormalOptions::default(),
        baozi_postprocess::TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .unwrap();
    assert_eq!(scene.generation(), generation);
    assert_eq!(report.disposition(), PostProcessRunDisposition::Unchanged);
    assert!(matches!(
        report.outcome(),
        baozi_postprocess::PostProcessOutcome::Unchanged
    ));
    let options = NormalOptions {
        existing: ExistingNormals::Replace,
        ..NormalOptions::default()
    };
    let report = generate_normals(
        &mut scene,
        target,
        options,
        baozi_postprocess::TangentPolicy::Preserve,
        PostProcessControl::default(),
    )
    .unwrap();
    let geometry = common::geometry(&report);
    assert_eq!(
        geometry.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            normal_replacements: 1,
            ..Default::default()
        }
    );
    let primitive = geometry.resolve_primitive(&scene, target).unwrap();
    let AttributeData::DenseF32 { values, .. } =
        primitive.normals(AttributeDomain::Face).unwrap().data()
    else {
        panic!("replacement normals");
    };
    assert_eq!(values.len(), 3);
    assert!(primitive.normals(AttributeDomain::Corner).is_none());
    for normal in values.as_chunks::<3>().0 {
        assert_vector(normal, [0.0, 0.0, 1.0]);
    }
}

#[test]
fn normal_generation_and_detached_evidence_cross_threads_on_a_one_mib_stack() {
    let mut scene = import_obj(TWO_FACES).into_parts().0;
    let target = scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap()
        .id();
    let success = std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(move || {
            let report = generate_normals(
                &mut scene,
                target,
                NormalOptions::default(),
                baozi_postprocess::TangentPolicy::Preserve,
                PostProcessControl::default(),
            )
            .expect("normal generation must fit an ordinary caller stack");
            (scene, report)
        })
        .unwrap()
        .join()
        .expect("normal generation thread");
    let (scene, report) = success;
    let output_generation = scene.generation();
    drop(scene);
    std::thread::spawn(move || {
        assert_eq!(
            report.operation(),
            PostProcessOperation::GenerateNormals {
                target,
                options: NormalOptions::default()
            }
        );
        assert_eq!(report.input_generation(), target.generation());
        assert_eq!(report.output_generation(), output_generation);
        assert_eq!(
            common::geometry(&report).field_effects(),
            GeometryFieldEffects {
                normal_writes: 1,
                ..Default::default()
            }
        );
    })
    .join()
    .expect("detached normal evidence thread");
}

#[test]
fn degenerate_and_cancelled_generation_return_the_original_scene() {
    for cancelled in [false, true] {
        let (mut scene, evidence) =
            import_obj(b"v 0 0 0\nv 1 0 0\nv 2 0 0\nf 1 2 3\n").into_parts();
        let generation = scene.generation();
        let target = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .id();
        let cancellation = PostProcessCancellationToken::new();
        if cancelled {
            cancellation.cancel();
        }
        let options = NormalOptions::default();
        let failure = generate_normals(
            &mut scene,
            target,
            options,
            baozi_postprocess::TangentPolicy::Preserve,
            PostProcessControl::default().with_cancellation(cancellation),
        )
        .unwrap_err();
        assert_eq!(scene.generation(), generation);
        assert!(evidence.matches_scene(&scene));
        assert!(
            scene
                .primitive(target)
                .unwrap()
                .normals(AttributeDomain::Face)
                .is_none()
        );
        assert!(
            scene
                .primitive(target)
                .unwrap()
                .normals(AttributeDomain::Corner)
                .is_none()
        );
        let PostProcessRunError::Rejected {
            operation, cause, ..
        } = &failure
        else {
            panic!("expected a normal rejection: {failure:?}");
        };
        assert_eq!(
            *operation,
            PostProcessOperation::GenerateNormals { target, options }
        );
        assert!(matches!(
            (cancelled, cause),
            (
                false,
                PostProcessCause::Normal(NormalIssue::DegenerateFace { face: 0 })
            ) | (
                true,
                PostProcessCause::Control(ControlCause::Cancelled {
                    origin: CancellationOrigin::Signal
                })
            )
        ));
    }
}
