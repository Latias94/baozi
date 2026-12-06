use baozi_web_demo::engine::pipeline::{ExportConfig, PipelineConfig};
use baozi_web_demo::engine::{LoadConfig, WorkbenchSession};

const FLANGE: &str = include_str!("../../app/src/presets/bolted-flange.bzi");
const WINDMILL: &str = include_str!("../../app/src/presets/windmill.bzi");
const ARCH: &str = include_str!("../../app/src/presets/trig-arch.bzi");
const BOX: &str = "bzi 1\nparam width: length = 10mm [1mm..100mm]\nbody = box(width, 10mm, 10mm)\nroot { source: body }\n";

#[test]
fn shared_bzi_presets_build_in_an_empty_workbench() {
    for source in [FLANGE, WINDMILL, ARCH] {
        let mut session = WorkbenchSession::new();
        let check = session.check_bzi(source);
        assert!(check.passed, "{:?}", check.diagnostics);
        let formatted = session.format_bzi(source).unwrap();
        assert_eq!(formatted, source);
        assert_eq!(session.format_bzi(&formatted).unwrap(), formatted);
        let model = session.apply_bzi(source, None).unwrap();
        let inspection = model.inspection.unwrap();
        assert_eq!(inspection.format_id, "bzi");
        assert_eq!(inspection.format_name, "Baozi .bzi 1");
        assert_eq!(inspection.primary_name, "model.bzi");
        assert!(inspection.counts.triangles > 0);
        assert_eq!(model.source, source);
        assert_eq!(model.recipe_digest, check.lowered_digest);
        assert!(model.preview_glb.starts_with(b"glTF"));
        if source == WINDMILL {
            assert!(inspection.animations.iter().any(|clip| clip.name == "spin"));
        }
    }
}

#[test]
fn modeling_replaces_both_scenes_and_invalid_source_keeps_them() {
    let mut session = WorkbenchSession::new();
    let imported = session
        .load_files(
            vec![(
                "triangle.obj".into(),
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec(),
            )],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    let model = session.apply_bzi(ARCH, None).unwrap();
    let expected = serde_json::to_string(&model.head).unwrap();
    let counts = model.inspection.unwrap().counts;
    assert_ne!(
        counts.triangles,
        imported.summary.inspection.counts.triangles
    );
    let before = session.compute_quality_and_hash().unwrap().geometry_hash;
    let invalid = "\u{feff}bzi 1\r\n# 模型 🌀\r\nparam broken: length = ;\r\n";
    let failure = session.apply_bzi(invalid, Some(&expected)).unwrap_err();
    assert_eq!(failure.head.as_deref(), Some(&model.head));
    assert!(
        failure.diagnostics.iter().any(|d| {
            d.line == Some(3)
                && d.column.is_some()
                && d.byte_span
                    .is_some_and(|[start, end]| start < end && invalid.get(start..end) == Some(";"))
        }),
        "{failure:?}"
    );
    assert_eq!(
        session.compute_quality_and_hash().unwrap().geometry_hash,
        before
    );
    let exported = session
        .export(&PipelineConfig::default(), &ExportConfig::default())
        .unwrap();
    let loaded = WorkbenchSession::new()
        .load_files(
            vec![("export.glb".into(), exported.bytes)],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    assert_eq!(loaded.summary.inspection.counts.triangles, counts.triangles);
    assert_eq!(loaded.summary.inspection.counts.vertices, counts.vertices);
}

#[test]
fn param_edit_undo_redo_and_png_share_the_session_head() {
    let mut session = WorkbenchSession::new();
    let first = session.apply_bzi(FLANGE, None).unwrap();
    let first_token = serde_json::to_string(&first.head).unwrap();
    let edited = session
        .set_bzi_param("bolt_count", "8", Some(&first_token))
        .unwrap();
    let counts = &edited.inspection.as_ref().unwrap().counts;
    let first_counts = &first.inspection.as_ref().unwrap().counts;
    assert_ne!(counts.vertices, first_counts.vertices);
    assert_ne!(counts.triangles, first_counts.triangles);
    assert!(
        edited.source.contains("override bolt_count = uint(8)"),
        "{}",
        edited.source
    );
    assert!(edited.can_undo);
    let undone = session
        .undo_bzi(Some(&serde_json::to_string(&edited.head).unwrap()))
        .unwrap();
    assert_eq!(undone.recipe_digest, first.recipe_digest);
    assert_eq!(undone.head.recipe_rev, first.head.recipe_rev);
    let stale = session
        .set_bzi_param("bolt_count", "8", Some(&first_token))
        .unwrap_err();
    assert_eq!(stale.error_kind, "head_conflict");
    assert_eq!(stale.head.as_deref(), Some(&undone.head));
    let genesis = session
        .undo_bzi(Some(&serde_json::to_string(&undone.head).unwrap()))
        .unwrap();
    assert!(genesis.genesis);
    assert!(!genesis.can_undo);
    assert!(genesis.preview_glb.is_empty());
    let redo = session
        .rollback_bzi(
            edited.head.head_commit.as_deref().unwrap(),
            Some(&serde_json::to_string(&genesis.head).unwrap()),
        )
        .unwrap();
    assert_eq!(redo.recipe_digest, edited.recipe_digest);
    assert_eq!(redo.source, edited.source);
    let png = session.render_bzi_preview_png("clay").unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(&png[16..24], &[0, 0, 2, 0, 0, 0, 2, 0]);
    session.reset_bzi_session();
    let fresh = session.apply_bzi(ARCH, None).unwrap();
    assert_eq!(fresh.head.commit_seq, 1);
    assert_ne!(fresh.head.store_instance_id, redo.head.store_instance_id);
}

#[test]
fn first_failed_build_can_retry_with_its_genesis_token() {
    let mut session = WorkbenchSession::new();
    let failure = session.apply_bzi("not BZI", None).unwrap_err();
    let genesis = *failure.head.unwrap();
    assert_eq!(genesis.commit_seq, 0);
    let model = session
        .apply_bzi(BOX, Some(&serde_json::to_string(&genesis).unwrap()))
        .unwrap();
    assert_eq!(model.head.store_instance_id, genesis.store_instance_id);
    assert_eq!(model.head.commit_seq, 1);
}

#[test]
fn preview_readback_failure_preserves_head_source_and_both_scenes() {
    let mut session = WorkbenchSession::new();
    let first = session.apply_bzi(BOX, None).unwrap();
    let edited = session.set_bzi_param("width", "0.008", None).unwrap();
    let token = serde_json::to_string(&edited.head).unwrap();
    let before = session.compute_quality_and_hash().unwrap().geometry_hash;
    assert_ne!(edited.inspection.as_ref().unwrap().counts.triangles, 0);
    let original = session
        .export(&PipelineConfig::default(), &ExportConfig::default())
        .unwrap()
        .bytes;
    session.set_model_preview_limits(baozi::ImportLimits::default().with_max_file_bytes(1));

    for failure in [
        session.undo_bzi(Some(&token)).unwrap_err(),
        session
            .rollback_bzi(first.head.head_commit.as_deref().unwrap(), Some(&token))
            .unwrap_err(),
        session.apply_bzi(ARCH, Some(&token)).unwrap_err(),
        session
            .set_bzi_param("width", "0.009", Some(&token))
            .unwrap_err(),
    ] {
        assert_eq!(failure.error_kind, "artifact_readback", "{failure:?}");
        assert_eq!(failure.head.as_deref(), Some(&edited.head));
        assert_eq!(session.modeling_source(), edited.source);
        assert!(before.is_some());
        assert_eq!(
            session.compute_quality_and_hash().unwrap().geometry_hash,
            before
        );
        assert_eq!(
            session
                .export(&PipelineConfig::default(), &ExportConfig::default())
                .unwrap()
                .bytes,
            original
        );
    }
    session.set_model_preview_limits(baozi::ImportLimits::default());
    let undo = session.undo_bzi(Some(&token)).unwrap();
    assert_eq!(undo.source, first.source);
    assert_eq!(undo.head.recipe_rev, first.head.recipe_rev);
}

#[test]
fn uint_metadata_preserves_full_width_bounds() {
    let source =
        "bzi 1\n\nparam count: uint = 9007199254740995 [9007199254740993..18446744073709551615]\n";
    let report = WorkbenchSession::new().check_bzi(source);
    let [param] = report.params.as_slice() else {
        panic!("{report:?}")
    };
    assert_eq!(param.kind, "uint");
    assert_eq!(param.min, "9007199254740993");
    assert_eq!(param.max, "18446744073709551615");
    assert_eq!(param.effective_json, "9007199254740995");
}

#[test]
fn long_editing_sessions_keep_a_bounded_history_window() {
    let mut session = WorkbenchSession::new();
    let mut current = session.apply_bzi(BOX, None).unwrap();
    let original_head = current.head.clone();
    let mut rotations = 0;
    for count in 11..59 {
        let token = serde_json::to_string(&current.head).unwrap();
        let previous = current.head;
        current = session
            .set_bzi_param("width", &format!("0.0{count}"), Some(&token))
            .unwrap();
        assert!(current.head.commit_seq <= 16);
        let check = session.check_bzi(&current.source);
        assert_eq!(check.params[0].effective_json, f64::from(count) / 1_000.0);
        assert_eq!(check.lowered_digest, current.recipe_digest);
        assert_eq!(session.modeling_source(), current.source);
        if current.head.store_instance_id != previous.store_instance_id {
            rotations += 1;
            assert!(current.history_truncated);
            assert_eq!(current.head.commit_seq, 1);
            assert!(!current.can_undo);
            assert!(session.undo_bzi(None).is_err());
        }
    }
    assert!(rotations >= 2);
    assert!(current.history_truncated);
    let imported = WorkbenchSession::new()
        .load_files(
            vec![("preview.glb".into(), current.preview_glb)],
            None,
            &LoadConfig::default(),
            |_, _| {},
        )
        .unwrap();
    let preview_counts = imported.summary.inspection.counts;
    assert_eq!(
        preview_counts.triangles,
        current.inspection.unwrap().counts.triangles
    );
    let active_hash = session.compute_quality_and_hash().unwrap().geometry_hash;
    let mut reference_session = WorkbenchSession::new();
    let reference = reference_session.apply_bzi(&current.source, None).unwrap();
    assert_eq!(current.recipe_digest, reference.recipe_digest);
    assert!(active_hash.is_some());
    assert_eq!(preview_counts.triangles, 12);
    assert_eq!(
        active_hash,
        reference_session
            .compute_quality_and_hash()
            .unwrap()
            .geometry_hash
    );
    let stale = session
        .undo_bzi(Some(&serde_json::to_string(&original_head).unwrap()))
        .unwrap_err();
    assert_eq!(stale.error_kind, "head_conflict");
}
