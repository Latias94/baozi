use std::sync::Mutex;

use baozi_core::{FrontFaceWinding, Scene, TopologyKind};
use baozi_postprocess::{
    CancellationToken, OptimizeMeshes, PassContext, PassStage, Pipeline, PostProcessDiagnostic,
    PostProcessError, PostProcessErrorKind, PostProcessFlags as Flags, PostProcessPass,
    PostProcessProgress, Severity,
};

use super::{polygon, scene_with};

struct Mark(&'static str);

impl PostProcessPass for Mark {
    fn name(&self) -> &'static str {
        self.0
    }

    fn run(&self, scene: &mut Scene, _: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        scene.name = Some(self.0.into());
        Ok(())
    }
}

struct RejectPolygon;

impl PostProcessPass for RejectPolygon {
    fn name(&self) -> &'static str {
        "reject_polygon"
    }

    fn validate(&self, scene: &Scene) -> Result<(), PostProcessError> {
        if scene.meshes[0].primitives[0].topology == TopologyKind::Polygons {
            return Err(PostProcessError::invalid(
                "custom pass rejected the input polygon",
            ));
        }
        Ok(())
    }

    fn run(&self, _: &mut Scene, _: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        panic!("preflight should reject this input")
    }
}

fn quad_scene() -> Scene {
    scene_with(polygon(vec![
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
    ]))
}

#[test]
fn cancelled_pipeline_validation_has_a_distinct_error_kind() {
    let token = CancellationToken::new();
    token.cancel();
    let mut context = PassContext::new().with_cancellation(token);
    let error = Pipeline::new()
        .run_with(&mut Scene::new(), &mut context)
        .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    let error = PostProcessError::from(baozi_core::ValidationError::Cancelled);
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn an_expired_deadline_stops_the_pipeline_before_progress_or_edits() {
    let original = quad_scene();
    let mut scene = original.clone();
    let progress = |_: PostProcessProgress<'_>| panic!("expired deadline before progress");
    let mut context = PassContext::new()
        .with_deadline(std::time::Instant::now())
        .with_progress(&progress);

    let error = Pipeline::new()
        .with(Mark("would edit"))
        .run_with(&mut scene, &mut context)
        .unwrap_err();

    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
    assert_eq!(scene, original);
}

#[test]
fn preflight_rejects_custom_and_explicit_builtin_passes_before_any_edits_or_progress() {
    let original = quad_scene();
    let pipeline = || {
        Pipeline::from_flags(Flags::TRIANGULATE)
            .insert_before(Flags::TRIANGULATE, Mark("would_edit"))
    };
    for (pipeline, message) in [
        (
            pipeline().with(RejectPolygon),
            "custom pass rejected the input polygon",
        ),
        (
            pipeline().with(OptimizeMeshes::default().with_max_vertices(Some(0))),
            "mesh optimization vertex limit",
        ),
        (
            pipeline().insert_after(
                Flags::TRIANGULATE | Flags::GENERATE_BOUNDS,
                Mark("bad_anchor"),
            ),
            "pass anchor",
        ),
    ] {
        let mut scene = original.clone();
        let progress = |_: PostProcessProgress<'_>| panic!("preflight should fail before progress");
        let mut context = PassContext::default().with_progress(&progress);
        let error = pipeline.run_with(&mut scene, &mut context).unwrap_err();
        assert!(
            matches!(error.kind(), PostProcessErrorKind::Invalid(reason) if reason.contains(message))
        );
        assert_eq!(scene, original);
    }
}

#[test]
fn simplification_options_are_preflighted_before_triangulation() {
    let original = quad_scene();
    for ratio in [0.0, 1.5, f32::NAN] {
        let pipeline = Pipeline::from_flags(Flags::TRIANGULATE).with_simplify_ratio(ratio);
        let mut scene = original.clone();
        let error = pipeline.run(&mut scene).unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
        assert_eq!(scene, original);
    }
}

#[test]
fn geometry_optimization_slots_follow_cleanup_and_precede_bounds() {
    let mut scene = quad_scene();
    let pipeline = Pipeline::from_flags(
        Flags::TRIANGULATE
            | Flags::REMOVE_DEGENERATES
            | Flags::SANITIZE_INVALID_DATA
            | Flags::FIX_INFACING_NORMALS
            | Flags::GENERATE_NORMALS
            | Flags::OPTIMIZE_VERTEX_CACHE
            | Flags::OPTIMIZE_OVERDRAW
            | Flags::OPTIMIZE_VERTEX_FETCH
            | Flags::GENERATE_BOUNDS,
    )
    .with_simplify_ratio(1.0);
    let events = Mutex::new(Vec::new());
    let progress =
        |event: PostProcessProgress<'_>| events.lock().unwrap().push(event.pass.to_owned());
    let mut context = PassContext::default().with_progress(&progress);
    pipeline.run_with(&mut scene, &mut context).unwrap();
    assert_eq!(
        events.into_inner().unwrap(),
        [
            "triangulate",
            "remove_degenerates",
            "sanitize_invalid_data",
            "simplify_mesh",
            "fix_infacing_normals",
            "generate_normals",
            "optimize_vertex_cache",
            "optimize_overdraw",
            "optimize_vertex_fetch",
            "generate_bounds",
            "complete",
        ]
    );
    assert!(scene.meshes[0].primitives[0].bounds.is_some());
}

#[test]
fn stage_and_anchor_order_follows_adaptive_triangulation_and_derived_tangents() {
    let original = quad_scene();
    for (winding, mut expected) in [
        (
            FrontFaceWinding::Clockwise,
            vec![
                "before_tri",
                "triangulate",
                "after_tri",
                "convert_space",
                "space",
            ],
        ),
        (
            FrontFaceWinding::CounterClockwise,
            vec![
                "convert_space",
                "space",
                "before_tri",
                "triangulate",
                "after_tri",
            ],
        ),
    ] {
        let mut scene = original.clone();
        let mut target = scene.space;
        target.front_face_winding = Some(winding);
        let pipeline = Pipeline::from_flags(
            Flags::TRIANGULATE
                | Flags::GENERATE_NORMALS
                | Flags::BAKE_TEXTURE_TRANSFORMS
                | Flags::GENERATE_TANGENTS
                | Flags::GENERATE_BOUNDS,
        )
        .with_target_space(target)
        .with(Mark("end"))
        .with_stage(PassStage::Finalize, Mark("second_end"))
        .with_stage(PassStage::Topology, Mark("topology"))
        .insert_before(Flags::GENERATE_TANGENTS, Mark("before_tangents"))
        .insert_after(Flags::GENERATE_TANGENTS, Mark("after_tangents"))
        .insert_before(Flags::TRIANGULATE, Mark("before_tri"))
        .insert_after(Flags::TRIANGULATE, Mark("after_tri"))
        .insert_after(Flags::REMOVE_DEGENERATES, Mark("disabled_anchor"))
        .with_stage(PassStage::Cleanup, Mark("cleanup"))
        .with_stage(PassStage::SpaceAndTransform, Mark("space"));
        assert!(format!("{pipeline:?}").contains("before_tangents"));

        let events = Mutex::new(Vec::new());
        let progress = |event: PostProcessProgress<'_>| {
            events
                .lock()
                .unwrap()
                .push((event.pass.to_owned(), event.fraction));
        };
        let mut context = PassContext::default().with_progress(&progress);
        pipeline.run_with(&mut scene, &mut context).unwrap();

        expected.extend([
            "topology",
            "disabled_anchor",
            "cleanup",
            "generate_normals",
            "bake_texture_transforms",
            "before_tangents",
            "generate_tangents",
            "after_tangents",
            "generate_bounds",
            "end",
            "second_end",
            "complete",
        ]);
        let events = events.into_inner().unwrap();
        assert!(events.iter().map(|(name, _)| name.as_str()).eq(expected));
        assert_eq!(events.first().unwrap().1, 0.0);
        assert_eq!(events.last().unwrap().1, 1.0);
        assert!(events.windows(2).all(|pair| pair[0].1 < pair[1].1));
        assert_eq!(scene.name.as_deref(), Some("second_end"));
        assert_eq!(scene.space, target);
        assert!(scene.meshes[0].primitives[0].bounds.is_some());
    }
}

#[test]
fn progress_callback_can_cancel_before_a_pass_or_at_completion() {
    let pipeline = Pipeline::new().with(Mark("first")).with(Mark("second"));
    for (cancel_at, expected_name, expected_events) in [
        ("second", "first", ["first", "second"].as_slice()),
        (
            "complete",
            "second",
            ["first", "second", "complete"].as_slice(),
        ),
    ] {
        let token = CancellationToken::new();
        let events = Mutex::new(Vec::new());
        let progress = |event: PostProcessProgress<'_>| {
            events.lock().unwrap().push(event.pass.to_owned());
            if event.pass == cancel_at {
                token.cancel();
            }
        };
        let mut context = PassContext::default()
            .with_cancellation(token.clone())
            .with_progress(&progress);
        let mut scene = Scene::default();
        let error = pipeline.run_with(&mut scene, &mut context).unwrap_err();
        assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
        assert_eq!(scene.name.as_deref(), Some(expected_name));
        assert!(
            events
                .into_inner()
                .unwrap()
                .iter()
                .map(String::as_str)
                .eq(expected_events.iter().copied())
        );
    }
}

#[test]
fn diagnostics_display_explicit_codes_and_keep_existing_defaults() {
    let mut context = PassContext::default().with_max_diagnostics(2);
    context.warn("simplify", "default code");
    context.warn_with_code("unwrap", "uv.empty_chart", "empty chart");
    assert!(!context.diagnostics_truncated());
    context.warn("discarded", "diagnostic cap reached");
    assert!(context.diagnostics_truncated());
    let warnings = context.into_diagnostics();
    assert_eq!(warnings.len(), 2);
    assert_eq!(warnings[0].code, "simplify");
    assert_eq!(warnings[1].pass, "unwrap");
    assert_eq!(
        warnings[1].to_string(),
        "warning[uv.empty_chart]: empty chart"
    );
}

#[test]
fn diagnostic_limits_report_the_count_and_highest_omitted_severity() {
    let mut context = PassContext::new().with_max_diagnostics(2);
    let report = |severity| {
        PostProcessDiagnostic::new("test", "test.condition", "condition").with_severity(severity)
    };
    context.record_diagnostic(report(Severity::Warning));
    context.record_diagnostic(report(Severity::Error));
    context.record_diagnostic(report(Severity::Info));
    assert_eq!(context.dropped_diagnostics(), 1);
    assert_eq!(context.max_dropped_severity(), Some(Severity::Info));
    context.warn("test", "warning occurred");
    assert_eq!(context.max_dropped_severity(), Some(Severity::Warning));

    let mut context = context.with_max_diagnostics(1);
    context.record_diagnostic(report(Severity::Info));
    assert_eq!(context.dropped_diagnostics(), 4);
    assert_eq!(context.max_dropped_severity(), Some(Severity::Error));
    let report = context.into_report();
    assert_eq!(report.diagnostics().len(), 1);
    assert_eq!(report.diagnostics()[0].severity, Severity::Warning);
    assert_eq!(report.dropped_diagnostics(), 4);
    assert_eq!(report.max_dropped_severity(), Some(Severity::Error));
}
