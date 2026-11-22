use baozi::{
    AttributeData, AttributeDomain, AttributeRef, Handedness, SceneLookupError, SceneSpaceField,
    SourceSpaceError, TopologyKind,
    postprocess::{
        GeometryFieldEffects, GeometryPreparationReport, NormalMode, PostProcessCause,
        PostProcessOperation, PostProcessOutcome, PostProcessReport, PostProcessRunDisposition,
        PostProcessRunError,
    },
};

use crate::edit_lifecycle::{LifecycleRun, assert_token_cancellation, read_digest, run};

fn changed(result: &Option<Result<PostProcessReport, PostProcessRunError>>) -> &PostProcessReport {
    let report = result
        .as_ref()
        .expect("the seed must reach the operation")
        .as_ref()
        .expect("the seed must publish a successful edit");
    assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
    assert_ne!(report.input_generation(), report.output_generation());
    report
}

fn geometry(report: &PostProcessReport) -> &GeometryPreparationReport {
    let PostProcessOutcome::Geometry(geometry) = report.outcome() else {
        panic!("the seed must report changed geometry");
    };
    geometry
}

fn assert_original(run: &LifecycleRun) {
    assert_eq!(run.scene.generation(), run.input_generation);
    assert_eq!(read_digest(&run.scene), run.input_digest);
}

fn dense_f32(attribute: AttributeRef<'_>) -> &[f32] {
    let AttributeData::DenseF32 { values, .. } = attribute.data() else {
        panic!("the authored seed must expose F32 storage");
    };
    values
}

#[test]
fn quad_seed_really_changes_triangulation() {
    let run = run(include_bytes!(
        "../corpus/edit_lifecycle/triangulate_quad.bin"
    ))
    .unwrap();
    let report = changed(&run.triangulation);
    assert!(run.normals.is_none());
    assert!(run.conversion.is_none());
    let effects = geometry(report);
    assert_eq!(effects.remaps().len(), 1);
    let remap = effects
        .remaps()
        .next()
        .expect("changed triangulation origins");
    let primitive = run
        .scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.id(), remap.output_target());
    assert_eq!(primitive.topology(), TopologyKind::TriangleList);
    assert_eq!(
        (
            primitive.vertex_count(),
            primitive.corner_count(),
            primitive.face_count()
        ),
        (4, 6, 2)
    );
    assert!(matches!(
        run.scene.primitive(remap.input_target()),
        Err(SceneLookupError::GenerationMismatch { .. })
    ));
}

#[test]
fn smooth_and_flat_seeds_really_generate_normals() {
    for (seed, mode, corners, domain, normal_rows) in [
        (
            include_bytes!("../corpus/edit_lifecycle/normals_smooth.bin").as_slice(),
            NormalMode::Smooth,
            6,
            AttributeDomain::Vertex,
            4,
        ),
        (
            include_bytes!("../corpus/edit_lifecycle/normals_flat.bin").as_slice(),
            NormalMode::Flat,
            3,
            AttributeDomain::Face,
            1,
        ),
    ] {
        let run = run(seed).unwrap();
        let report = changed(&run.normals);
        assert!(run.triangulation.is_none());
        assert!(run.conversion.is_none());
        let PostProcessOperation::GenerateNormals { target, options } = report.operation() else {
            panic!("the seed must directly generate normals");
        };
        assert_eq!(options.mode, mode);
        let effects = geometry(report);
        assert_eq!(effects.remaps().len(), 0);
        assert_eq!(
            effects.field_effects(),
            GeometryFieldEffects {
                normal_writes: 1,
                ..GeometryFieldEffects::default()
            }
        );
        let primitive = effects.resolve_primitive(&run.scene, target).unwrap();
        assert_eq!(primitive.corner_count(), corners);
        let generated = primitive.normals(domain).unwrap();
        let generated = run.scene.attribute(generated.id()).unwrap();
        assert_eq!(generated.domain(), domain);
        assert_eq!(generated.len(), normal_rows);
        for normal in dense_f32(generated).chunks_exact(3) {
            assert_eq!(normal, &[0.0, 0.0, 1.0]);
        }
    }
}

#[test]
fn replacement_seed_changes_authored_normals() {
    let run = run(include_bytes!(
        "../corpus/edit_lifecycle/normals_replace.bin"
    ))
    .unwrap();
    let report = changed(&run.normals);
    let PostProcessOperation::GenerateNormals { target, options } = report.operation() else {
        panic!("the seed must directly replace normals");
    };
    assert_eq!(options.mode, NormalMode::Smooth);
    let effects = geometry(report);
    assert_eq!(effects.remaps().len(), 0);
    assert_eq!(
        effects.field_effects(),
        GeometryFieldEffects {
            normal_writes: 1,
            normal_replacements: 1,
            ..GeometryFieldEffects::default()
        }
    );
    let primitive = effects.resolve_primitive(&run.scene, target).unwrap();
    assert_eq!(primitive.corner_count(), 3);
    assert_eq!(primitive.indices(), Some(&[0, 1, 2][..]));
    let generated = primitive.normals(AttributeDomain::Face).unwrap();
    let generated = run.scene.attribute(generated.id()).unwrap();
    assert_eq!(generated.domain(), AttributeDomain::Face);
    assert_eq!(generated.len(), 1);
    for normal in dense_f32(generated).chunks_exact(3) {
        assert_eq!(normal, &[0.0, 0.0, 1.0]);
    }
}

#[test]
fn coordinate_seed_really_changes_numeric_positions() {
    let run = run(include_bytes!(
        "../corpus/edit_lifecycle/space_centimeters.bin"
    ))
    .unwrap();
    let report = changed(&run.conversion);
    assert!(matches!(
        report.outcome(),
        PostProcessOutcome::SpaceConversion(_)
    ));
    assert_eq!(run.scene.space().handedness, Handedness::Left);
    assert_eq!(run.scene.space().unit_scale_to_meters, Some(0.01));
    let primitive = run
        .scene
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(
        dense_f32(primitive.positions().unwrap()),
        &[
            -100.0, 200.0, 300.0, -200.0, 200.0, 300.0, -100.0, 400.0, 300.0
        ]
    );
}

#[test]
fn selected_preparation_publishes_both_meshes_once() {
    let run = run(include_bytes!(
        "../corpus/edit_lifecycle/prepare_two_meshes.bin"
    ))
    .unwrap();
    let report = changed(&run.preparation);
    assert_eq!(report.input_generation(), run.input_generation);
    assert_eq!(report.output_generation(), run.scene.generation());
    assert!(run.triangulation.is_none());
    assert!(run.normals.is_none());
    let effects = geometry(report);
    assert_eq!(effects.reconstructed_primitive_count(), 2);
    assert_eq!(effects.selected_target_count(), 2);
    assert_eq!(
        effects.field_effects(),
        GeometryFieldEffects {
            normal_writes: 2,
            ..GeometryFieldEffects::default()
        }
    );
    let remaps = effects.remaps();
    assert_eq!(remaps.len(), 2);
    assert_eq!(run.scene.primitive_count(), remaps.len());
    for (published, remap) in run
        .scene
        .meshes()
        .flat_map(|mesh| mesh.primitives())
        .zip(remaps)
    {
        let primitive = effects
            .resolve_primitive(&run.scene, remap.input_target())
            .unwrap();
        assert_eq!(primitive.id(), published.id());
        assert_eq!(primitive.id(), remap.output_target());
        assert_eq!(primitive.topology(), TopologyKind::TriangleList);
        assert_eq!(primitive.corner_count(), 6);
        assert_eq!(primitive.face_count(), 2);
        assert!(primitive.normals(AttributeDomain::Corner).is_none());
        let generated = primitive.normals(AttributeDomain::Vertex).unwrap();
        assert_eq!(generated.len(), 4);
        let normals = dense_f32(run.scene.attribute(generated.id()).unwrap());
        for normal in normals.chunks_exact(3) {
            assert_eq!(normal, [0.0, 0.0, 1.0]);
        }
    }
}

#[test]
fn selected_preparation_cancellation_returns_all_original_geometry() {
    let mut seed = include_bytes!("../corpus/edit_lifecycle/prepare_two_meshes.bin").to_vec();
    seed[3] = 1;
    let run = run(&seed).unwrap();
    assert_original(&run);
    assert_token_cancellation(run.preparation.as_ref().unwrap().as_ref().unwrap_err());
}

#[test]
fn complete_workflows_reacquire_ids_across_all_three_publications() {
    for (seed, selected) in [
        (
            include_bytes!("../corpus/edit_lifecycle/workflow_two_meshes.bin").as_slice(),
            1,
        ),
        (
            include_bytes!("../corpus/edit_lifecycle/workflow_quad_ply.bin").as_slice(),
            0,
        ),
    ] {
        let run = run(seed).unwrap();
        let triangulation = changed(&run.triangulation);
        let normals = changed(&run.normals);
        let conversion = changed(&run.conversion);
        assert_eq!(
            triangulation.output_generation(),
            normals.input_generation()
        );
        assert_eq!(normals.output_generation(), conversion.input_generation());
        assert_eq!(conversion.output_generation(), run.scene.generation());
        let PostProcessOperation::GenerateNormals { target, .. } = normals.operation() else {
            panic!("the workflow must directly generate normals");
        };
        assert_eq!(
            geometry(triangulation)
                .remaps()
                .next()
                .unwrap()
                .output_target(),
            target
        );
        assert!(matches!(
            geometry(normals).resolve_primitive(&run.scene, target),
            Err(SceneLookupError::GenerationMismatch { .. })
        ));
        let primitive = run
            .scene
            .meshes()
            .flat_map(|mesh| mesh.primitives())
            .nth(selected)
            .unwrap();
        assert_eq!(primitive.id().generation(), run.scene.generation());
        assert_eq!(
            (
                primitive.vertex_count(),
                primitive.corner_count(),
                primitive.face_count()
            ),
            (4, 6, 2)
        );
        assert!(primitive.normals(AttributeDomain::Corner).is_none());
        assert_eq!(primitive.normals(AttributeDomain::Vertex).unwrap().len(), 4);
        read_digest(&run.scene);
    }
}

#[test]
fn rejected_polygon_preserves_generation_digest_and_borrowed_readability() {
    // Repeat the exact seed to establish a deterministic geometric rejection, without a deadline.
    for _ in 0..2 {
        let run = run(include_bytes!(
            "../corpus/edit_lifecycle/rejected_polygon.bin"
        ))
        .unwrap();
        let error = run.triangulation.as_ref().unwrap().as_ref().unwrap_err();
        let PostProcessRunError::Rejected {
            operation: PostProcessOperation::Triangulate { target },
            cause: PostProcessCause::Polygon { .. },
            ..
        } = error
        else {
            panic!("the seed must reach triangulation rejection: {error:?}");
        };
        assert_original(&run);
        let primitive = run
            .scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap();
        assert_eq!(*target, primitive.id());
        assert_eq!(primitive.topology(), TopologyKind::Polygons);
        assert_eq!(primitive.indices(), Some([0, 1, 2, 3].as_slice()));
    }
}

#[test]
fn missing_source_conventions_reject_without_changing_the_input() {
    let run = run(include_bytes!(
        "../corpus/edit_lifecycle/rejected_space.bin"
    ))
    .unwrap();
    let error = run.conversion.as_ref().unwrap().as_ref().unwrap_err();
    assert!(
        matches!(
            error,
            PostProcessRunError::Rejected {
                operation: PostProcessOperation::ConvertSpace { input_generation, .. },
                cause: PostProcessCause::SourceSpace(SourceSpaceError::MissingSourceConvention {
                    field: SceneSpaceField::Handedness
                }),
                ..
            } if *input_generation == run.input_generation
        ),
        "the seed must reach source convention rejection: {error:?}"
    );
    assert_original(&run);
}

#[test]
fn pre_execution_token_cancellation_preserves_each_original_scene() {
    for seed in [
        include_bytes!("../corpus/edit_lifecycle/cancel_triangulate.bin").as_slice(),
        include_bytes!("../corpus/edit_lifecycle/cancel_normals.bin").as_slice(),
        include_bytes!("../corpus/edit_lifecycle/cancel_space.bin").as_slice(),
    ] {
        let run = run(seed).unwrap();
        let result = run
            .triangulation
            .as_ref()
            .or(run.normals.as_ref())
            .or(run.conversion.as_ref())
            .unwrap();
        assert_token_cancellation(result.as_ref().unwrap_err());
        assert_original(&run);
    }
}

#[test]
fn cancellation_after_publication_returns_the_latest_generation_and_work_can_continue() {
    let run = run(include_bytes!(
        "../corpus/edit_lifecycle/workflow_cancel_normals.bin"
    ))
    .unwrap();
    let triangulation = changed(&run.triangulation);
    assert_token_cancellation(run.normals.as_ref().unwrap().as_ref().unwrap_err());
    let conversion = changed(&run.conversion);
    // The shared workflow compares the intermediate digest and reads before continuing the edit.
    assert_eq!(
        triangulation.output_generation(),
        conversion.input_generation()
    );
    assert_eq!(conversion.output_generation(), run.scene.generation());
}

#[test]
fn malformed_and_oversize_inputs_stop_before_edits() {
    assert!(run(&[]).is_none());
    assert!(run(&[0, 7, 0]).is_none());
    assert!(run(&[0, 7, 0, 0, 0xff]).is_none());
    assert!(run(&vec![0; 4 + 8 * 1024 + 1]).is_none());
}
