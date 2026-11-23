mod common;

use baozi_format_gltf::GltfFailureCode;
use baozi_import::{
    AnimationInterpolation, AnimationTarget, ImportCause, ImportDiagnostic, ImportDimension,
    ImportFailure, ImportLossDisposition, ImportLossKind, ImportLossSubject, ImportReport,
    ImportResult, LossPolicy, MetadataValueRef, SceneSnapshot, SceneSnapshotLimits,
    ScopeAbortCause, SourceIdentityRef, SourceObjectKind, SourceObjectLocatorRef,
    SourceScopeEntityKind,
};
use baozi_operation::{CancellationOrigin, ControlCause};
use common::{
    GltfTestOptions, TestResult, append_glb_chunk, assert_gltf_failure, assert_resource_limit,
    controlled_import, expected_error, glb_with_json, import_assets, import_assets_result,
    import_assets_result_with_control, sidecar_options,
};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

const ANIMATION_CELLS: u64 = 38;
const FILTERED_ANIMATION_CELLS: u64 = 40;
const CLIP_NAME_LIMIT: usize = 1_024;

fn controlled_animation_result(
    document: &[u8],
    options: GltfTestOptions,
    cancel_on: Option<usize>,
) -> TestResult<(ImportResult<ImportReport>, Vec<ImportDiagnostic>, usize)> {
    let (control, polls) = controlled_import(cancel_on);
    let (result, diagnostics) = import_assets_result_with_control(
        "animation.glb",
        [("animation.glb", document.to_vec())],
        options,
        control,
    )?;
    Ok((result, diagnostics, polls.load(Ordering::SeqCst)))
}

fn assert_signal_cancelled(failure: &ImportFailure) {
    assert!(
        matches!(
            failure.cause(),
            ImportCause::Scope(abort)
                if matches!(
                    abort.cause(),
                    ScopeAbortCause::Control(ControlCause::Cancelled {
                        origin: CancellationOrigin::Signal,
                    })
                )
        ),
        "expected signal cancellation, got {:?}",
        failure.cause()
    );
}

#[test]
fn imports_node_trs_animation_with_source_order_and_exact_payloads() -> TestResult<()> {
    let document = animation_glb(base_animation_json(), &base_animation_bin());
    let (report, diagnostics) = import_assets(
        "animation.glb",
        [("animation.glb", document)],
        GltfTestOptions::memory(),
    )?;

    assert!(diagnostics.is_empty());

    let snapshot = scene_snapshot(&report);
    let preview = snapshot.preview();
    assert!(preview.contains("animation(present)"));
    assert!(snapshot_line(&snapshot, "clip[0]").contains(concat!(
        "duration_bits=4607182418800017408 time_domain=0 ",
        "channel_offset=0 channel_count=3"
    )));
    let channel_0 = snapshot_line(&snapshot, "channel[0]");
    assert!(
        channel_0.contains(concat!(
            "target_kind=0 target=1 interpolation=1 key_count=2 value_width=3 ",
            "times(present,total=2)=[ first_bits=0] ",
            "values(present,total=6)=[0x00000000,0x00000000,0x00000000,",
            "0x3f800000,0x40000000,0x40400000] ",
            "in_tangents(absent,total=0)=[] out_tangents(absent,total=0)=[]"
        )),
        "unexpected channel[0] snapshot: {channel_0}"
    );
    assert!(snapshot_line(&snapshot, "channel[1]").contains(concat!(
        "target_kind=1 target=1 interpolation=0 key_count=2 value_width=4 ",
        "times(present,total=2)=[ first_bits=0] ",
        "values(present,total=8)=[0x00000000,0x00000000,0x00000000,",
        "0x3f800000,0x00000000,0x00000000,0x3f800000,0x00000000]"
    )));
    assert!(snapshot_line(&snapshot, "channel[2]").contains(concat!(
        "target_kind=2 target=1 interpolation=2 key_count=2 value_width=3 ",
        "times(present,total=2)=[ first_bits=0] ",
        "values(present,total=6)=[0x3f800000,0x3f800000,0x3f800000,",
        "0x40000000,0x40400000,0x40800000] ",
        "in_tangents(present,total=6)=[0x00000000,0x00000000,0x00000000,",
        "0x3e800000,0x3e800000,0x3e800000] ",
        "out_tangents(present,total=6)=[0x3f000000,0x3f000000,0x3f000000,",
        "0x00000000,0x00000000,0x00000000]"
    )));
    Ok(())
}

#[test]
fn external_animation_keeps_distinct_acquired_resource_identities() -> TestResult<()> {
    let (document, output, input) = split_buffer_animation_fixture();
    let (report, diagnostics) = import_assets(
        "animation/split.gltf",
        [
            ("animation/split.gltf", document),
            ("animation/output.bin", output),
            ("animation/input.bin", input),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    assert_eq!(report.resources().acquired().len(), 3);
    let snapshot = scene_snapshot(&report);
    assert_eq!(snapshot.profile_resource_count(), 3);
    Ok(())
}

#[test]
fn selected_animation_name_byte_limit_is_enforced_before_dependency_io() -> TestResult<()> {
    let source = "animation/clip-name.gltf";
    let mut document = serde_json::from_slice::<serde_json::Value>(base_animation_json())?;
    document["buffers"][0]["uri"] = serde_json::json!("data.bin");
    let mut name = "é".repeat(CLIP_NAME_LIMIT / 2);
    document["animations"][0]["name"] = serde_json::Value::String(name.clone());
    let mut options = sidecar_options();
    options.limits.max_string_bytes = CLIP_NAME_LIMIT;

    let (report, diagnostics) = import_assets(
        source,
        [
            (source, serde_json::to_vec(&document)?),
            ("animation/data.bin", base_animation_bin()),
        ],
        options.clone(),
    )?;
    assert!(diagnostics.is_empty());
    let scene = report.scene();
    let clip = scene.animation_clips().next().unwrap();
    assert_eq!(clip.name(), Some(name.as_str()));

    name.push('x');
    document["animations"][0]["name"] = serde_json::Value::String(name);
    options.limits.max_dependency_references = 0;
    let (result, diagnostics) =
        import_assets_result(source, [(source, serde_json::to_vec(&document)?)], options)?;
    assert!(diagnostics.is_empty());
    assert_resource_limit(&expected_error(result)?, "max_string_bytes");
    Ok(())
}

#[test]
fn duplicate_node_animation_target_fails_before_payload_admission() -> TestResult<()> {
    let json = replace_once(base_animation_json(), r#""output": 2"#, r#""output": 1"#);
    let json = replace_once(&json, r#""path": "rotation""#, r#""path": "translation""#);
    let document = animation_glb(json.as_bytes(), &base_animation_bin());
    let (result, diagnostics) = import_assets_result(
        "duplicate-target.glb",
        [("duplicate-target.glb", document)],
        GltfTestOptions::memory(),
    )?;
    let failure = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &failure,
        GltfFailureCode::InvalidDocument,
        Some("duplicate animation target"),
    )?;
    Ok(())
}

#[test]
fn matrix_authored_node_animation_is_rejected_before_payload_admission() -> TestResult<()> {
    let json = replace_once(
        base_animation_json(),
        r#"{ "name": "AnimatedNode" }"#,
        r#"{ "name": "AnimatedNode", "matrix": [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1] }"#,
    );
    let document = animation_glb(json.as_bytes(), &base_animation_bin());
    let (result, diagnostics) = import_assets_result(
        "matrix-target.glb",
        [("matrix-target.glb", document)],
        GltfTestOptions::memory(),
    )?;
    let failure = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &failure,
        GltfFailureCode::InvalidDocument,
        Some("matrix-authored node"),
    )?;
    Ok(())
}

#[test]
fn animation_output_count_is_rejected_before_payload_admission() -> TestResult<()> {
    let json = replace_once(
        base_animation_json(),
        r#"{ "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3" }"#,
        r#"{ "bufferView": 1, "componentType": 5126, "count": 1, "type": "VEC3" }"#,
    );
    let document = animation_glb(json.as_bytes(), &base_animation_bin());
    let (result, diagnostics) = import_assets_result(
        "count-mismatch.glb",
        [("count-mismatch.glb", document)],
        GltfTestOptions::memory(),
    )?;
    let failure = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &failure,
        GltfFailureCode::InvalidDocument,
        Some("output accessor count"),
    )?;
    Ok(())
}

#[test]
fn animation_accessor_byte_stride_fails_before_dependency_io() -> TestResult<()> {
    for (view, stride) in [(0, 4), (1, 12), (2, 16), (3, 12)] {
        let mut document = serde_json::from_slice::<serde_json::Value>(base_animation_json())?;
        document["buffers"][0]["uri"] = serde_json::json!("animation.bin");
        document["bufferViews"][view]["byteStride"] = serde_json::json!(stride);
        let (result, diagnostics) = import_assets_result(
            "strided-animation.gltf",
            [("strided-animation.gltf", serde_json::to_vec(&document)?)],
            GltfTestOptions::memory(),
        )?;
        let failure = expected_error(result)?;

        assert!(diagnostics.is_empty());
        assert_gltf_failure(
            &failure,
            GltfFailureCode::InvalidDocument,
            Some("byteStride"),
        )?;
    }
    Ok(())
}

#[test]
fn non_finite_animation_payload_is_rejected_without_committing_cells() -> TestResult<()> {
    let mut bin = base_animation_bin();
    bin[20..24].copy_from_slice(&f32::NAN.to_le_bytes());
    let document = animation_glb(base_animation_json(), &bin);
    let (result, diagnostics) = import_assets_result(
        "non-finite.glb",
        [("non-finite.glb", document)],
        GltfTestOptions::memory(),
    )?;
    let failure = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &failure,
        GltfFailureCode::InvalidDocument,
        Some("non-finite animation value"),
    )?;
    Ok(())
}

#[test]
fn rotation_boundary_keys_are_preserved_or_rejected_by_the_canonical_policy() -> TestResult<()> {
    let diagonal_keys = [
        0x3f35_02a2,
        0x3f35_02a3,
        0x3f35_0744,
        0x3f35_0745,
        0x3f35_07c8,
    ]
    .into_iter()
    .map(|bits| {
        let a = f32::from_bits(bits);
        ([-0.0_f32, 0.0, a, a], true)
    });
    let length_boundary = [
        (0x3f7e_0807, false),
        (0x3f7e_0808, true),
        (0x3f80_fbfc, true),
        (0x3f80_fbfd, false),
    ]
    .into_iter()
    .map(|(bits, admitted)| ([-0.0, 0.0, 0.0, f32::from_bits(bits)], admitted));
    for (source_key, admitted) in diagonal_keys.chain(length_boundary) {
        for sign in [1.0, -1.0] {
            let key = source_key.map(|value| value * sign);
            let mut bin = base_animation_bin();
            for (component, value) in key.into_iter().enumerate() {
                write_f32(&mut bin, 48 + component * 4, value);
            }
            let document = animation_glb(base_animation_json(), &bin);
            let (result, diagnostics) = import_assets_result(
                "rotation-boundary.glb",
                [("rotation-boundary.glb", document)],
                GltfTestOptions::memory(),
            )?;
            assert!(diagnostics.is_empty());
            if admitted {
                let report = result?;
                let clip = report.scene().animation_clips().next().unwrap();
                let channel = clip.channel(1).unwrap();
                assert_eq!(
                    channel.values()[4..8]
                        .iter()
                        .map(|v| v.to_bits())
                        .collect::<Vec<_>>(),
                    key.map(f32::to_bits),
                );
                let encoded = key
                    .map(|value| format!("0x{:08x}", value.to_bits()))
                    .join(",");
                assert!(scene_snapshot(&report).preview().contains(&encoded));
            } else {
                let failure = expected_error(result)?;
                assert_gltf_failure(
                    &failure,
                    GltfFailureCode::InvalidDocument,
                    Some("non-unit animation rotation"),
                )?;
            }
        }
    }
    Ok(())
}

#[test]
fn fractional_input_bounds_round_to_the_stored_f32_endpoints() -> TestResult<()> {
    let mut document: Value = serde_json::from_slice(shared_sampler_json())?;
    document["accessors"][0]["min"] = json!([0.1]);
    document["accessors"][0]["max"] = json!([0.3]);
    let mut binary = shared_sampler_bin();
    let endpoints = [0.1_f32, 0.3];
    write_f32(&mut binary, 0, endpoints[0]);
    write_f32(&mut binary, 4, endpoints[1]);
    let bytes = animation_glb(&serde_json::to_vec(&document)?, &binary);
    let (report, diagnostics) = import_assets(
        "fractional.glb",
        [("fractional.glb", bytes)],
        GltfTestOptions::memory(),
    )?;

    assert!(diagnostics.is_empty());
    let clip = report.scene().animation_clips().next().unwrap();
    let endpoints = endpoints.map(f64::from);
    assert_eq!(clip.duration(), endpoints[1]);
    assert_eq!(clip.channel_count(), 2);
    for channel in clip.channels() {
        assert_eq!(channel.key_times(), &endpoints);
        assert_eq!(channel.time_track_index(), 0);
    }
    Ok(())
}

#[test]
fn invalid_animation_input_bounds_fail_before_dependency_io() -> TestResult<()> {
    for (implicit, bound, value, reason) in [
        (false, "min", None, "requires min and max bounds"),
        (false, "max", None, "requires min and max bounds"),
        (true, "max", None, "requires min and max bounds"),
        (
            false,
            "min",
            Some(json!([0, 0])),
            "bounds lane count differs",
        ),
        (
            false,
            "max",
            Some(json!(["1"])),
            "bounds lane count differs",
        ),
        (false, "min", Some(json!([2])), "bounds must be ordered"),
        (
            false,
            "max",
            Some(json!([1e39])),
            "bounds exceed the F32 domain",
        ),
    ] {
        let mut document: Value = serde_json::from_slice(shared_sampler_json())?;
        document["buffers"][0]["uri"] = json!("unopened.bin");
        let input = document["accessors"][0].as_object_mut().unwrap();
        if implicit {
            input.remove("bufferView");
        }
        if let Some(value) = value {
            input.insert(bound.into(), value);
        } else {
            input.remove(bound);
        }
        let (result, diagnostics) = import_assets_result(
            "invalid-bounds.gltf",
            [("invalid-bounds.gltf", serde_json::to_vec(&document)?)],
            GltfTestOptions::memory(),
        )?;

        assert!(diagnostics.is_empty());
        assert_gltf_failure(
            &expected_error(result)?,
            GltfFailureCode::InvalidAccessor,
            Some(reason),
        )?;
    }
    Ok(())
}

#[test]
fn animation_input_bounds_must_match_both_decoded_endpoints() -> TestResult<()> {
    for (bound, value) in [("min", 0.25), ("max", 1.25)] {
        let mut document: Value = serde_json::from_slice(shared_sampler_json())?;
        document["accessors"][0][bound] = json!([value]);
        let bytes = animation_glb(&serde_json::to_vec(&document)?, &shared_sampler_bin());
        let (result, diagnostics) = import_assets_result(
            "mismatched-bounds.glb",
            [("mismatched-bounds.glb", bytes)],
            GltfTestOptions::memory(),
        )?;

        assert!(diagnostics.is_empty());
        assert_gltf_failure(
            &expected_error(result)?,
            GltfFailureCode::InvalidAccessor,
            Some("input bounds do not match timestamps"),
        )?;
    }
    Ok(())
}

#[test]
fn invalid_animation_times_fail_during_bounded_materialization() -> TestResult<()> {
    for (first, second, reason, implicit) in [
        (-1.0_f32, 1.0_f32, "negative animation time", false),
        (f32::NAN, 1.0_f32, "non-finite animation time", false),
        (0.0_f32, 0.0_f32, "strictly increasing", false),
        (0.0_f32, 1.0_f32, "strictly increasing", true),
    ] {
        let mut bin = base_animation_bin();
        write_f32(&mut bin, 0, first);
        write_f32(&mut bin, 4, second);
        let mut document: Value = serde_json::from_slice(base_animation_json())?;
        if implicit {
            document["accessors"][0]
                .as_object_mut()
                .unwrap()
                .remove("bufferView");
        }
        let document = animation_glb(&serde_json::to_vec(&document)?, &bin);
        let (result, diagnostics) = import_assets_result(
            "invalid-animation-time.glb",
            [("invalid-animation-time.glb", document)],
            GltfTestOptions::memory(),
        )?;
        let failure = expected_error(result)?;

        assert!(diagnostics.is_empty());
        assert_gltf_failure(&failure, GltfFailureCode::InvalidDocument, Some(reason))?;
    }
    Ok(())
}

#[test]
fn animation_cell_budget_is_admitted_before_accessor_reading() -> TestResult<()> {
    let document = animation_glb(base_animation_json(), &base_animation_bin());
    let mut options = GltfTestOptions::memory();
    options.limits.max_animation_cells = usize::try_from(ANIMATION_CELLS - 1)?;
    let (result, diagnostics) = import_assets_result(
        "animation-limit.glb",
        [("animation-limit.glb", document)],
        options,
    )?;
    let failure = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_resource_limit(&failure, "max_animation_cells");

    Ok(())
}

#[test]
fn animation_materialization_cancellation_is_between_real_payload_errors() -> TestResult<()> {
    let document = animation_glb(base_animation_json(), &base_animation_bin());
    let (calibration, diagnostics, total_polls) =
        controlled_animation_result(&document, GltfTestOptions::memory(), None)?;
    assert!(diagnostics.is_empty());
    let _report = calibration?;
    assert!(total_polls > 0);

    let mut boundaries = Vec::new();
    for (offset, reason) in [
        (0, "non-finite animation time"),
        (132, "non-finite animation out tangent"),
    ] {
        let mut binary = base_animation_bin();
        write_f32(&mut binary, offset, f32::NAN);
        let malformed = animation_glb(base_animation_json(), &binary);
        let (result, diagnostics, polls) =
            controlled_animation_result(&malformed, GltfTestOptions::memory(), None)?;
        assert!(diagnostics.is_empty());
        assert_gltf_failure(
            &expected_error(result)?,
            GltfFailureCode::InvalidDocument,
            Some(reason),
        )?;
        boundaries.push((polls, malformed));
    }
    let cancel_on = boundaries[0].0 + (boundaries[1].0 - boundaries[0].0) / 2;
    assert!(boundaries[0].0 < cancel_on && cancel_on < boundaries[1].0);
    assert!(cancel_on < total_polls);
    for bytes in [&document, &boundaries[1].1] {
        let (result, diagnostics, polls) =
            controlled_animation_result(bytes, GltfTestOptions::memory(), Some(cancel_on))?;
        assert!(diagnostics.is_empty());
        assert_eq!(polls, cancel_on);
        let failure = expected_error(result)?;
        assert_signal_cancelled(&failure);
        assert!(failure.source_scope_record().is_some());
    }
    Ok(())
}

#[test]
fn filtered_animation_cancellation_preserves_published_loss_and_source_evidence() -> TestResult<()>
{
    const LOSS_CODE: &str = "gltf.animation_channel_outside_scene_omitted";

    let document = filtered_animation_glb();
    let mut options = GltfTestOptions::memory();
    options.loss_policy = LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss);
    let (calibration, diagnostics, total_polls) =
        controlled_animation_result(&document, options.clone(), None)?;
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code().as_str(), LOSS_CODE);
    let _report = calibration?;
    assert!(total_polls > 0);

    let mut cancelled = None;
    for cancel_on in 1..=total_polls {
        let (result, diagnostics, polls) =
            controlled_animation_result(&document, options.clone(), Some(cancel_on))?;
        let failure = match result {
            Ok(_) => continue,
            Err(error) => error.into_operation_failure()?,
        };
        assert_eq!(polls, cancel_on);
        assert_signal_cancelled(&failure);
        if failure.source_scope_record().is_some() && !failure.loss_evidence().is_empty() {
            cancelled = Some((failure, diagnostics));
            break;
        }
    }

    let (failure, diagnostics) =
        cancelled.expect("a calibrated poll must cancel after loss and source-scope publication");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code().as_str(), LOSS_CODE);
    assert_source_channel_loss(
        failure.loss_evidence(),
        LOSS_CODE,
        ImportLossDisposition::Applied,
    );
    assert!(
        failure.source_scope_record().is_some(),
        "source-scope evidence must survive filtered animation cancellation"
    );

    Ok(())
}

#[test]
fn morph_weight_animation_without_mesh_is_rejected() -> TestResult<()> {
    let bin = [0.0_f32, 1.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let document = animation_glb(morph_animation_json(), &bin);
    let (result, diagnostics) = import_assets_result(
        "morph-animation.glb",
        [("morph-animation.glb", document)],
        GltfTestOptions::memory(),
    )?;
    let failure = expected_error(result)?;
    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &failure,
        GltfFailureCode::InvalidDocument,
        Some("meshless node"),
    )?;
    Ok(())
}

#[test]
fn animation_loss_diagnostics_are_scoped_to_their_source_clip() -> TestResult<()> {
    let document = multi_animation_scope_loss_glb();
    let mut options = GltfTestOptions::memory();
    options.loss_policy = LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss);
    let (report, diagnostics) = import_assets(
        "multi-animation-loss.glb",
        [("multi-animation-loss.glb", document)],
        options,
    )?;

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].code().as_str(),
        "gltf.animation_channel_outside_scene_omitted"
    );
    assert_eq!(
        diagnostics[0].object_path(),
        Some("/animations/1/channels/0")
    );
    assert_source_channel_loss(
        report.loss_evidence(),
        "gltf.animation_channel_outside_scene_omitted",
        ImportLossDisposition::Applied,
    );
    Ok(())
}

#[test]
fn multiple_scenes_without_default_are_rejected_instead_of_selecting_scene_zero() -> TestResult<()>
{
    let document = glb_with_json(
        br#"{
  "asset": { "version": "2.0" },
  "scenes": [{ "nodes": [0] }, { "nodes": [1] }],
  "nodes": [{ "name": "First" }, { "name": "Second" }]
}"#,
    );
    let (result, diagnostics) = import_assets_result(
        "ambiguous-scenes.glb",
        [("ambiguous-scenes.glb", document)],
        GltfTestOptions::memory(),
    )?;
    let failure = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &failure,
        GltfFailureCode::SceneSelectionRequired,
        Some("multiple scenes require an explicit scene selection"),
    )?;
    Ok(())
}

#[test]
fn mixed_target_animation_requires_source_semantic_loss_authority() -> TestResult<()> {
    let document = filtered_animation_glb();
    let (result, diagnostics) = import_assets_result(
        "filtered-animation-rejected.glb",
        [("filtered-animation-rejected.glb", document)],
        GltfTestOptions::memory(),
    )?;
    let failure = expected_error(result)?;

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].code().as_str(),
        "gltf.animation_channel_outside_scene_omitted"
    );
    assert_eq!(
        diagnostics[0].object_path(),
        Some("/animations/0/channels/0")
    );
    assert_source_channel_loss(
        failure.loss_evidence(),
        "gltf.animation_channel_outside_scene_omitted",
        ImportLossDisposition::RejectedByLossPolicy,
    );
    assert!(failure.source_scope_record().is_none());
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::SourceSemanticLossRejectedByLossPolicy { code }
                    if code.as_str() == "gltf.animation_channel_outside_scene_omitted"
            )
    ));
    Ok(())
}

#[test]
fn whole_animation_outside_selected_scene_is_scope_omission_without_loss() -> TestResult<()> {
    let document = outside_animation_glb(CLIP_NAME_LIMIT + 1);
    let mut options = GltfTestOptions::memory();
    options.limits.max_string_bytes = CLIP_NAME_LIMIT;
    let (report, diagnostics) = import_assets(
        "outside-animation.glb",
        [("outside-animation.glb", document)],
        options,
    )?;

    assert!(diagnostics.is_empty());
    assert!(report.loss_evidence().is_empty());
    let record = report
        .source_scope_record()
        .expect("glTF projection must publish source-scope evidence");
    assert_eq!(
        record.counts(SourceScopeEntityKind::Animation).selected(),
        0
    );
    assert_eq!(record.counts(SourceScopeEntityKind::Animation).omitted(), 1);
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationChannel)
            .selected(),
        0
    );
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationChannel)
            .omitted(),
        3
    );
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationSampler)
            .selected(),
        0
    );
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationSampler)
            .omitted(),
        3
    );

    let snapshot = scene_snapshot(&report);
    assert!(!snapshot.preview().contains("clip["));
    assert!(!snapshot.preview().contains("channel["));
    Ok(())
}

#[test]
fn source_scope_preserves_filtered_animation_and_source_order() -> TestResult<()> {
    let document = filtered_animation_glb();
    let mut options = GltfTestOptions::memory();
    options.loss_policy = LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss);
    let (report, diagnostics) = import_assets(
        "filtered-animation.glb",
        [("filtered-animation.glb", document)],
        options,
    )?;

    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].code().as_str(),
        "gltf.animation_channel_outside_scene_omitted"
    );
    assert_eq!(
        diagnostics[0].object_path(),
        Some("/animations/0/channels/0")
    );
    assert_source_channel_loss(
        report.loss_evidence(),
        "gltf.animation_channel_outside_scene_omitted",
        ImportLossDisposition::Applied,
    );
    let record = report
        .source_scope_record()
        .expect("glTF projection must publish source-scope evidence");
    assert_eq!(record.counts(SourceScopeEntityKind::Scene).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Scene).omitted(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Node).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Node).omitted(), 1);
    assert_eq!(
        record.counts(SourceScopeEntityKind::Animation).selected(),
        1
    );
    assert_eq!(record.counts(SourceScopeEntityKind::Animation).omitted(), 0);
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationChannel)
            .selected(),
        3
    );
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationChannel)
            .omitted(),
        1
    );
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationSampler)
            .selected(),
        4
    );
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationSampler)
            .omitted(),
        0
    );
    let snapshot = scene_snapshot(&report);
    assert!(snapshot_line(&snapshot, "clip[0]").contains(concat!(
        "duration_bits=4611686018427387904 time_domain=0 ",
        "channel_offset=0 channel_count=3"
    )));
    assert!(snapshot_line(&snapshot, "channel[1]").contains("target=1"));
    assert!(snapshot_line(&snapshot, "channel[2]").contains("target=1"));
    assert!(snapshot_line(&snapshot, "channel[3]").contains("target=1"));
    let clip = report.scene().animation_clips().next().unwrap();
    assert!(
        clip.channels()
            .all(|channel| channel.time_track_index() == 0)
    );
    Ok(())
}

#[test]
fn source_scope_deduplicates_a_shared_animation_sampler() -> TestResult<()> {
    let document = animation_glb(shared_sampler_json(), &shared_sampler_bin());
    let mut options = GltfTestOptions::memory();
    options.limits.max_animation_cells = 16;
    let (report, diagnostics) = import_assets(
        "shared-sampler.glb",
        [("shared-sampler.glb", document)],
        options.clone(),
    )?;

    assert!(diagnostics.is_empty());
    let clip = report.scene().animation_clips().next().unwrap();
    let first = clip.channel(0).unwrap();
    let second = clip.channel(1).unwrap();
    assert_eq!([first.curve_index(), second.curve_index()], [0, 0]);
    assert_eq!(
        [first.time_track_index(), second.time_track_index()],
        [0, 0]
    );
    assert!(std::ptr::eq(first.key_times(), second.key_times()));
    assert!(std::ptr::eq(first.values(), second.values()));
    assert_ne!(first.target(), second.target());
    let record = report
        .source_scope_record()
        .expect("shared sampler import must publish source-scope evidence");
    assert_eq!(
        record.counts(SourceScopeEntityKind::Animation).selected(),
        1
    );
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationChannel)
            .selected(),
        2
    );
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationSampler)
            .selected(),
        1
    );

    // Both bindings count toward the logical limit before their shared keys are read.
    options.limits.max_animation_cells = 15;
    let mut invalid = shared_sampler_bin();
    write_f32(&mut invalid, 0, f32::NAN);
    let (result, diagnostics) = import_assets_result(
        "shared-sampler.glb",
        [(
            "shared-sampler.glb",
            animation_glb(shared_sampler_json(), &invalid),
        )],
        options,
    )?;
    assert!(diagnostics.is_empty());
    let failure = expected_error(result)?;
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort) if matches!(
            abort.cause(),
            ScopeAbortCause::ResourceLimit { resource: "max_animation_cells", limit: 15 }
        )
    ));
    Ok(())
}

#[test]
fn equivalent_sampler_declarations_share_curves_in_and_across_clips() -> TestResult<()> {
    let mut document: serde_json::Value = serde_json::from_slice(base_animation_json())?;
    document["scenes"][0]["nodes"] = serde_json::json!([0, 1]);
    document["nodes"] = serde_json::json!([{"name": "A"}, {"name": "B"}]);
    let equal_input = document["accessors"][0].clone();
    let equal_output = document["accessors"][3].clone();
    let mut binary = base_animation_bin();
    document["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "buffer": 0, "byteOffset": binary.len(), "byteLength": 8
        }));
    extend_f32(&mut binary, &[0.0, 2.0]);
    document["buffers"][0]["byteLength"] = serde_json::json!(binary.len());
    document["accessors"].as_array_mut().unwrap().extend([
        equal_input,
        equal_output,
        serde_json::json!({
            "bufferView": 4, "componentType": 5126, "count": 2,
            "type": "SCALAR", "min": [0], "max": [2]
        }),
    ]);
    document["animations"] = serde_json::json!([
        {"name": "First", "samplers": [
            {"input": 0, "output": 3, "interpolation": "CUBICSPLINE", "extras": "first-sampler"},
            {"input": 0, "output": 3, "interpolation": "CUBICSPLINE", "extras": "second-sampler"}
        ], "channels": [
            {"sampler": 0, "target": {"node": 0, "path": "scale"}, "extras": "first-channel"},
            {"sampler": 0, "target": {"node": 0, "path": "translation"}},
            {"sampler": 1, "target": {"node": 1, "path": "scale"}, "extras": "second-channel"}
        ]},
        {"name": "Second", "samplers": [
            {"input": 4, "output": 3, "interpolation": "CUBICSPLINE"},
            {"input": 0, "output": 3, "interpolation": "CUBICSPLINE", "extras": "third-sampler"},
            {"input": 0, "output": 5, "interpolation": "CUBICSPLINE"},
            {"input": 6, "output": 2, "interpolation": "LINEAR"},
            {"input": 6, "output": 2, "interpolation": "STEP"}
        ], "channels": [
            {"sampler": 1, "target": {"node": 0, "path": "translation"}, "extras": "third-channel"},
            {"sampler": 0, "target": {"node": 0, "path": "scale"}},
            {"sampler": 2, "target": {"node": 1, "path": "scale"}},
            {"sampler": 3, "target": {"node": 0, "path": "rotation"}},
            {"sampler": 4, "target": {"node": 1, "path": "rotation"}}
        ]}
    ]);
    let json = serde_json::to_vec(&document)?;
    let bytes = animation_glb(&json, &binary);
    // Six cubic bindings of 20 cells and two rotation bindings of 10 cells.
    let logical_cells = 140;
    let mut options = GltfTestOptions::memory();
    options.limits.max_animation_cells = logical_cells;
    let (report, diagnostics) = import_assets(
        "shared-tracks.glb",
        [("shared-tracks.glb", bytes)],
        options.clone(),
    )?;
    assert!(diagnostics.is_empty());
    let scene = report.scene();
    let a = scene
        .nodes()
        .find(|node| node.name() == Some("A"))
        .unwrap()
        .id();
    let b = scene
        .nodes()
        .find(|node| node.name() == Some("B"))
        .unwrap()
        .id();
    let mut clips = scene.animation_clips();
    let first = clips.next().unwrap();
    let second = clips.next().unwrap();
    assert!(clips.next().is_none());
    assert_eq!(
        (first.name(), first.duration(), first.channel_count()),
        (Some("First"), 1.0, 3)
    );
    assert_eq!(
        (second.name(), second.duration(), second.channel_count()),
        (Some("Second"), 2.0, 5)
    );
    let scale = first.channel(0).unwrap();
    let translation = first.channel(1).unwrap();
    let shared_scale = first.channel(2).unwrap();
    let second_translation = second.channel(0).unwrap();
    let equal_input_scale = second.channel(1).unwrap();
    let equal_output_scale = second.channel(2).unwrap();
    let linear = second.channel(3).unwrap();
    let step = second.channel(4).unwrap();

    let channels = [
        scale,
        translation,
        shared_scale,
        second_translation,
        equal_input_scale,
        equal_output_scale,
    ];
    assert_eq!(
        channels.map(|channel| channel.target()),
        [
            AnimationTarget::NodeScale(a),
            AnimationTarget::NodeTranslation(a),
            AnimationTarget::NodeScale(b),
            AnimationTarget::NodeTranslation(a),
            AnimationTarget::NodeScale(a),
            AnimationTarget::NodeScale(b),
        ]
    );
    assert_eq!(
        channels.map(|channel| channel.curve_index()),
        [0, 1, 0, 1, 2, 3]
    );
    assert_eq!(
        channels.map(|channel| channel.time_track_index()),
        [0, 0, 0, 0, 1, 0]
    );
    for channel in channels {
        assert_eq!(channel.interpolation(), AnimationInterpolation::CubicSpline);
        assert_eq!(channel.value_width(), 3);
        assert_eq!(channel.key_times(), &[0.0, 1.0]);
        assert_eq!(channel.values(), &[1.0, 1.0, 1.0, 2.0, 3.0, 4.0]);
        assert_eq!(
            channel.in_tangents().unwrap(),
            &[0.0, 0.0, 0.0, 0.25, 0.25, 0.25]
        );
        assert_eq!(
            channel.out_tangents().unwrap(),
            &[0.5, 0.5, 0.5, 0.0, 0.0, 0.0]
        );
    }
    for (left, right) in [(scale, shared_scale), (translation, second_translation)] {
        assert!(std::ptr::eq(left.key_times(), right.key_times()));
        assert!(std::ptr::eq(left.values(), right.values()));
        assert!(std::ptr::eq(
            left.in_tangents().unwrap(),
            right.in_tangents().unwrap()
        ));
        assert!(std::ptr::eq(
            left.out_tangents().unwrap(),
            right.out_tangents().unwrap()
        ));
    }
    assert_eq!([linear.curve_index(), step.curve_index()], [4, 5]);
    for (channel, interpolation) in [
        (linear, AnimationInterpolation::Linear),
        (step, AnimationInterpolation::Step),
    ] {
        assert_eq!(channel.interpolation(), interpolation);
        assert_eq!(channel.time_track_index(), 2);
        assert_eq!(channel.key_times(), &[0.0, 2.0]);
        assert_eq!(channel.values(), &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0]);
    }

    let record = report.source_scope_record().unwrap();
    assert_eq!(
        record
            .counts(SourceScopeEntityKind::AnimationSampler)
            .selected(),
        7
    );
    let assert_extras = |source: SourceIdentityRef<'_>, payload: &[u8]| {
        let entry = source
            .metadata_entries()
            .find(|entry| entry.key() == "org.baozi.gltf:extras")
            .unwrap();
        assert_eq!(
            entry.value(),
            MetadataValueRef::Bytes {
                media_type: "application/json",
                payload,
            }
        );
    };
    for (parent, index, channel, extras) in [
        (0, 0, scale, br#""first-channel""#.as_slice()),
        (0, 2, shared_scale, br#""second-channel""#.as_slice()),
        (1, 0, second_translation, br#""third-channel""#.as_slice()),
    ] {
        let source = scene.source_origin(channel.metadata_owner())?.unwrap();
        assert!(matches!(
            source.locator(),
            SourceObjectLocatorRef::Structural(locator)
                if locator.kind() == SourceObjectKind::AnimationChannel
                    && locator.parent_index() == Some(parent) && locator.index() == index
        ));
        assert_extras(source, extras);
    }
    for (parent, index, extras) in [
        (0, 0, br#""first-sampler""#.as_slice()),
        (0, 1, br#""second-sampler""#.as_slice()),
        (1, 1, br#""third-sampler""#.as_slice()),
    ] {
        let source = scene
            .source_identities()
            .find(|source| {
                matches!(
                    source.locator(),
                    SourceObjectLocatorRef::Structural(locator)
                        if locator.kind() == SourceObjectKind::AnimationSampler
                            && locator.parent_index() == Some(parent) && locator.index() == index
                )
            })
            .unwrap();
        assert_extras(source, extras);
    }

    // The same malformed payload fails at its first binding only after logical admission.
    write_f32(&mut binary, 64 + 3 * 4, f32::NAN);
    for limit in [logical_cells - 1, logical_cells] {
        options.limits.max_animation_cells = limit;
        let (result, diagnostics) = import_assets_result(
            "shared-tracks.glb",
            [("shared-tracks.glb", animation_glb(&json, &binary))],
            options.clone(),
        )?;
        assert!(diagnostics.is_empty());
        let failure = expected_error(result)?;
        if limit < logical_cells {
            assert_resource_limit(&failure, "max_animation_cells");
        } else {
            assert_gltf_failure(
                &failure,
                GltfFailureCode::InvalidDocument,
                Some("glTF animation 0 channel 0 contains a non-finite animation value"),
            )?;
        }
    }
    Ok(())
}

#[test]
fn shared_animation_input_keeps_first_duration_and_retained_diagnostics() -> TestResult<()> {
    let mut document: serde_json::Value = serde_json::from_slice(shared_sampler_json())?;
    document["scenes"] = serde_json::json!([{"nodes": [0]}, {"nodes": [1]}]);
    document["animations"][0]["channels"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let json = serde_json::to_vec(&document)?;
    let mut options = GltfTestOptions::memory();
    options.limits.max_animation_cells = 10;
    options.loss_policy = LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss);

    for (first_time, code, reason) in [
        (
            f32::NAN,
            GltfFailureCode::InvalidDocument,
            "glTF animation 0 channel 0 contains a non-finite animation time",
        ),
        (
            0.25,
            GltfFailureCode::InvalidAccessor,
            "input bounds do not match timestamps (animation 0, channel 0)",
        ),
        (
            0.0,
            GltfFailureCode::InvalidDocument,
            "glTF animation 0 channel 1 contains a non-finite animation value",
        ),
    ] {
        let mut bin = shared_sampler_bin();
        write_f32(&mut bin, 0, first_time);
        write_f32(&mut bin, 8, f32::NAN);
        let (result, diagnostics) = import_assets_result(
            "shared-duration.glb",
            [("shared-duration.glb", animation_glb(&json, &bin))],
            options.clone(),
        )?;
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(
            diagnostics[0].object_path(),
            Some("/animations/0/channels/0")
        );
        assert_gltf_failure(&expected_error(result)?, code, Some(reason))?;
    }
    Ok(())
}

#[test]
fn duration_only_input_requires_bounds_before_dependency_io() -> TestResult<()> {
    let mut document: Value = serde_json::from_slice(shared_sampler_json())?;
    document["buffers"][0]["uri"] = json!("unopened.bin");
    document["scenes"] = json!([{"nodes": [1]}, {"nodes": [0]}]);
    document["accessors"][0]
        .as_object_mut()
        .unwrap()
        .remove("max");
    let mut options = GltfTestOptions::memory();
    options.loss_policy = LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss);
    let (result, _) = import_assets_result(
        "duration-bounds.gltf",
        [("duration-bounds.gltf", serde_json::to_vec(&document)?)],
        options,
    )?;

    assert_gltf_failure(
        &expected_error(result)?,
        GltfFailureCode::InvalidAccessor,
        Some("input requires min and max bounds (animation 0, channel 0)"),
    )?;
    Ok(())
}

#[test]
fn filtered_animation_cell_budget_fails_before_duration_or_payload_reading() -> TestResult<()> {
    let document = filtered_animation_glb();
    let mut options = GltfTestOptions::memory();
    options.loss_policy = LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss);
    options.limits.max_animation_cells = usize::try_from(FILTERED_ANIMATION_CELLS - 1)?;
    let (result, diagnostics) = import_assets_result(
        "filtered-animation-cell-limit.glb",
        [("filtered-animation-cell-limit.glb", document)],
        options,
    )?;
    let failure = expected_error(result)?;

    assert_eq!(diagnostics.len(), 1);
    assert_source_channel_loss(
        failure.loss_evidence(),
        "gltf.animation_channel_outside_scene_omitted",
        ImportLossDisposition::Applied,
    );
    assert!(failure.source_scope_record().is_some());
    assert_resource_limit(&failure, "max_animation_cells");

    Ok(())
}

#[test]
fn source_scope_budget_fails_before_scene_publication() -> TestResult<()> {
    for record_limit in [false, true] {
        let document = filtered_animation_glb();
        let mut options = GltfTestOptions::memory();
        options.loss_policy =
            LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss);
        if record_limit {
            options.limits.max_source_scope_records = 0;
        } else {
            options.limits.max_source_scope_items = 8;
        }
        let (result, diagnostics) = import_assets_result(
            "source-scope-limit.glb",
            [("source-scope-limit.glb", document)],
            options,
        )?;
        let failure = expected_error(result)?;

        assert_eq!(diagnostics.len(), 1);
        assert_eq!(
            diagnostics[0].code().as_str(),
            "gltf.animation_channel_outside_scene_omitted"
        );
        assert_source_channel_loss(
            failure.loss_evidence(),
            "gltf.animation_channel_outside_scene_omitted",
            ImportLossDisposition::Applied,
        );
        if record_limit {
            assert!(matches!(failure.cause(), ImportCause::Scope(abort)
            if matches!(abort.cause(), ScopeAbortCause::Ledger(
                baozi_import::LedgerCause::LimitExceeded {
                    dimension: ImportDimension::SourceScopeRecordCount, ..
                }
            ))));
        } else {
            assert_resource_limit(&failure, "source-scope-items");
        }
        assert!(failure.source_scope_record().is_none());
    }
    Ok(())
}

fn scene_snapshot(report: &ImportReport) -> SceneSnapshot {
    let limits = SceneSnapshotLimits::try_new(64 * 1024, 4_096, 4_000_000)
        .expect("animation snapshot limits are valid");
    let snapshot = report
        .scene()
        .capture_snapshot(limits)
        .expect("validated animation snapshot succeeds");
    assert!(!snapshot.preview_bytes_truncated());
    assert!(!snapshot.preview_items_truncated());
    snapshot
}

fn assert_source_channel_loss(
    evidence: &[baozi_import::ImportLossEvidence],
    code: &str,
    disposition: ImportLossDisposition,
) {
    assert_eq!(evidence.len(), 1);
    assert_eq!(evidence[0].kind(), ImportLossKind::SourceSemanticLoss);
    assert_eq!(
        evidence[0].subject(),
        ImportLossSubject::SourceEntity(SourceScopeEntityKind::AnimationChannel)
    );
    assert_eq!(evidence[0].code().as_str(), code);
    assert_eq!(evidence[0].raw_range(), None);
    assert_eq!(evidence[0].disposition(), disposition);
}

fn snapshot_line<'snapshot>(snapshot: &'snapshot SceneSnapshot, prefix: &str) -> &'snapshot str {
    snapshot
        .preview()
        .lines()
        .find(|line| line.trim_start().starts_with(prefix))
        .unwrap_or_else(|| panic!("missing canonical snapshot line: {prefix}"))
}

fn replace_once(source: impl AsRef<[u8]>, from: &str, to: &str) -> String {
    let source = std::str::from_utf8(source.as_ref()).expect("fixture JSON is valid UTF-8");
    assert_eq!(
        source.matches(from).count(),
        1,
        "fixture replacement is unique"
    );
    source.replacen(from, to, 1)
}

fn animation_glb(json: &[u8], bin: &[u8]) -> Vec<u8> {
    append_glb_chunk(glb_with_json(json), b"BIN\0", bin)
}

fn split_buffer_animation_fixture() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut output = Vec::new();
    extend_f32(&mut output, &[0.0, 0.0, 0.0, 1.0, 2.0, 3.0]);
    let mut input = Vec::new();
    extend_f32(&mut input, &[0.0, 1.0]);
    let document = br#"{
  "asset": { "version": "2.0", "generator": "baozi-animation-source-test" },
  "scene": 0,
  "scenes": [{ "nodes": [0] }],
  "nodes": [{ "name": "AnimatedNode" }],
  "buffers": [
    { "uri": "output.bin", "byteLength": 24 },
    { "uri": "input.bin", "byteLength": 8 }
  ],
  "bufferViews": [
    { "buffer": 1, "byteOffset": 0, "byteLength": 8 },
    { "buffer": 0, "byteOffset": 0, "byteLength": 24 }
  ],
  "accessors": [
    { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1] },
    { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3" }
  ],
  "animations": [{
    "name": "Translation",
    "samplers": [{ "input": 0, "output": 1, "interpolation": "LINEAR" }],
    "channels": [
      { "sampler": 0, "target": { "node": 0, "path": "translation" } }
    ]
  }]
}"#
    .to_vec();
    (document, output, input)
}

fn filtered_animation_glb() -> Vec<u8> {
    let json = replace_once(
        base_animation_json(),
        "\"scenes\": [{ \"nodes\": [0] }],\n  \"nodes\": [{ \"name\": \"AnimatedNode\" }]",
        "\"scenes\": [{ \"nodes\": [0] }, { \"nodes\": [1] }],\n  \"nodes\": [{ \"name\": \"AnimatedNode\" }, { \"name\": \"OmittedNode\" }]",
    );
    let json = replace_once(
        &json,
        "\"buffers\": [{ \"byteLength\": 136 }]",
        "\"buffers\": [{ \"byteLength\": 144 }]",
    );
    let json = replace_once(
        &json,
        "    { \"buffer\": 0, \"byteOffset\": 64, \"byteLength\": 72 }\n  ]",
        "    { \"buffer\": 0, \"byteOffset\": 64, \"byteLength\": 72 },\n    { \"buffer\": 0, \"byteOffset\": 136, \"byteLength\": 8 }\n  ]",
    );
    let json = replace_once(
        &json,
        "    { \"bufferView\": 3, \"componentType\": 5126, \"count\": 6, \"type\": \"VEC3\" }\n  ]",
        "    { \"bufferView\": 3, \"componentType\": 5126, \"count\": 6, \"type\": \"VEC3\" },\n    { \"bufferView\": 4, \"componentType\": 5126, \"count\": 2, \"type\": \"SCALAR\", \"min\": [0], \"max\": [2] }\n  ]",
    );
    let json = replace_once(
        &json,
        "      { \"input\": 0, \"output\": 3, \"interpolation\": \"CUBICSPLINE\" }\n    ]",
        "      { \"input\": 0, \"output\": 3, \"interpolation\": \"CUBICSPLINE\" },\n      { \"input\": 4, \"output\": 1, \"interpolation\": \"LINEAR\" }\n    ]",
    );
    let json = replace_once(
        &json,
        "    \"channels\": [\n      { \"sampler\": 0, \"target\": { \"node\": 0, \"path\": \"translation\" } },",
        "    \"channels\": [\n      { \"sampler\": 3, \"target\": { \"node\": 1, \"path\": \"translation\" } },\n      { \"sampler\": 0, \"target\": { \"node\": 0, \"path\": \"translation\" } },",
    );
    let mut bin = base_animation_bin();
    extend_f32(&mut bin, &[0.0, 2.0]);
    assert_eq!(bin.len(), 144);
    animation_glb(json.as_bytes(), &bin)
}

fn outside_animation_glb(name_bytes: usize) -> Vec<u8> {
    let json = replace_once(
        base_animation_json(),
        "\"scenes\": [{ \"nodes\": [0] }],\n  \"nodes\": [{ \"name\": \"AnimatedNode\" }]",
        "\"scenes\": [{ \"nodes\": [0] }, { \"nodes\": [1] }],\n  \"nodes\": [{ \"name\": \"SelectedNode\" }, { \"name\": \"AnimatedOutsideNode\" }]",
    );
    let selected_target = "\"target\": { \"node\": 0";
    assert_eq!(json.matches(selected_target).count(), 3);
    let json = json.replace(selected_target, "\"target\": { \"node\": 1");
    let json = replace_once(&json, r#", "min": [0], "max": [1]"#, "");
    let json = replace_once(
        json,
        r#""name": "TRS""#,
        &format!(r#""name": "{}""#, "x".repeat(name_bytes)),
    );
    animation_glb(json.as_bytes(), &base_animation_bin())
}

fn multi_animation_scope_loss_glb() -> Vec<u8> {
    let mut json: serde_json::Value = serde_json::from_slice(base_animation_json()).unwrap();
    json["scenes"] = serde_json::json!([{ "nodes": [0] }, { "nodes": [1] }]);
    json["nodes"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"name": "Outside"}));
    json["animations"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "name": "PartlySelected",
            "samplers": [{"input": 0, "output": 1}],
            "channels": [
                {"sampler": 0, "target": {"node": 1, "path": "translation"}},
                {"sampler": 0, "target": {"node": 0, "path": "translation"}}
            ]
        }));
    animation_glb(&serde_json::to_vec(&json).unwrap(), &base_animation_bin())
}

fn base_animation_bin() -> Vec<u8> {
    let mut bytes = Vec::new();
    extend_f32(&mut bytes, &[0.0, 1.0]);
    extend_f32(&mut bytes, &[0.0, 0.0, 0.0, 1.0, 2.0, 3.0]);
    extend_f32(&mut bytes, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0]);
    extend_f32(
        &mut bytes,
        &[
            0.0, 0.0, 0.0, // key 0 in tangent
            1.0, 1.0, 1.0, // key 0 value
            0.5, 0.5, 0.5, // key 0 out tangent
            0.25, 0.25, 0.25, // key 1 in tangent
            2.0, 3.0, 4.0, // key 1 value
            0.0, 0.0, 0.0, // key 1 out tangent
        ],
    );
    assert_eq!(bytes.len(), 136);
    bytes
}

fn extend_f32(bytes: &mut Vec<u8>, values: &[f32]) {
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
}

fn write_f32(bytes: &mut [u8], offset: usize, value: f32) {
    let end = offset.checked_add(4).expect("test offset must fit");
    bytes[offset..end].copy_from_slice(&value.to_le_bytes());
}

fn base_animation_json() -> &'static [u8] {
    br#"{
  "asset": { "version": "2.0", "generator": "baozi-animation-test" },
  "scene": 0,
  "scenes": [{ "nodes": [0] }],
  "nodes": [{ "name": "AnimatedNode" }],
  "buffers": [{ "byteLength": 136 }],
  "bufferViews": [
    { "buffer": 0, "byteOffset": 0, "byteLength": 8 },
    { "buffer": 0, "byteOffset": 8, "byteLength": 24 },
    { "buffer": 0, "byteOffset": 32, "byteLength": 32 },
    { "buffer": 0, "byteOffset": 64, "byteLength": 72 }
  ],
  "accessors": [
    { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1] },
    { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3" },
    { "bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC4" },
    { "bufferView": 3, "componentType": 5126, "count": 6, "type": "VEC3" }
  ],
  "animations": [{
    "name": "TRS",
    "samplers": [
      { "input": 0, "output": 1, "interpolation": "LINEAR" },
      { "input": 0, "output": 2, "interpolation": "STEP" },
      { "input": 0, "output": 3, "interpolation": "CUBICSPLINE" }
    ],
    "channels": [
      { "sampler": 0, "target": { "node": 0, "path": "translation" } },
      { "sampler": 1, "target": { "node": 0, "path": "rotation" } },
      { "sampler": 2, "target": { "node": 0, "path": "scale" } }
    ]
  }]
}"#
}

fn shared_sampler_json() -> &'static [u8] {
    br#"{
  "asset": { "version": "2.0", "generator": "baozi-shared-sampler-test" },
  "scene": 0,
  "scenes": [{ "nodes": [0, 1] }],
  "nodes": [{ "name": "AnimatedA" }, { "name": "AnimatedB" }],
  "buffers": [{ "byteLength": 32 }],
  "bufferViews": [
    { "buffer": 0, "byteOffset": 0, "byteLength": 8 },
    { "buffer": 0, "byteOffset": 8, "byteLength": 24 }
  ],
  "accessors": [
    { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1] },
    { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3" }
  ],
  "animations": [{
    "samplers": [{ "input": 0, "output": 1, "interpolation": "LINEAR" }],
    "channels": [
      { "sampler": 0, "target": { "node": 0, "path": "translation" } },
      { "sampler": 0, "target": { "node": 1, "path": "translation" } }
    ]
  }]
}"#
}

fn shared_sampler_bin() -> Vec<u8> {
    let mut bytes = Vec::new();
    extend_f32(&mut bytes, &[0.0, 1.0]);
    extend_f32(&mut bytes, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    assert_eq!(bytes.len(), 32);
    bytes
}

fn morph_animation_json() -> &'static [u8] {
    br#"{
  "asset": { "version": "2.0", "generator": "baozi-morph-animation-test" },
  "scene": 0,
  "scenes": [{ "nodes": [0] }],
  "nodes": [{ "name": "AnimatedNode" }],
  "buffers": [{ "byteLength": 8 }],
  "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 8 }],
  "accessors": [
    { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1] }
  ],
  "animations": [{
    "samplers": [{ "input": 0, "output": 0, "interpolation": "LINEAR" }],
    "channels": [
      { "sampler": 0, "target": { "node": 0, "path": "weights" } }
    ]
  }]
}"#
}
