mod common;

use baozi_core::Mat4;
use baozi_format_gltf::GltfFailureCode;
use baozi_import::{
    ImportCause, ImportOperationControl, ImportPhase, ImportProgressPhase, ImportProgressUnit,
    ImportTerminalCause, ImportTerminalFailureClass, SceneValidationError, ScopeAbortCause,
    SourceObjectKind,
};
use baozi_operation::{
    CancellationOrigin, ControlCause, ProgressDecision, ProgressEvent, StoreRuntimeError,
};
use common::{
    TestResult, assert_gltf_failure, expected_error, import_assets, import_assets_result,
    import_assets_result_with_control, sidecar_options, skinned_triangle_bin,
    skinned_triangle_bin_with_joint_index, skinned_triangle_gltf,
    skinned_triangle_without_inverse_bind_matrices_gltf, source_coordinates, structural_locator,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static FAIL_RELATION_ALLOCATION: Cell<usize> = const { Cell::new(0) };
}

struct TestAllocator;

// SAFETY: Successful allocations and their deallocation use System with the original layouts.
unsafe impl GlobalAlloc for TestAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if FAIL_RELATION_ALLOCATION
            .try_with(|bytes| layout.size() == bytes.get() && bytes.replace(0) != 0)
            .unwrap_or(false)
        {
            return std::ptr::null_mut();
        }
        // SAFETY: The caller supplies a valid allocation layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: The pointer was allocated by System with the same layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: TestAllocator = TestAllocator;

fn replace_fixture_fragment(source: String, from: &str, to: &str) -> String {
    assert!(source.contains(from), "fixture fragment not found: {from}");
    source.replacen(from, to, 1)
}

fn skinned_triangle_with_unselected_joint() -> String {
    replace_fixture_fragment(
        String::from_utf8(skinned_triangle_gltf()).expect("fixture is valid utf-8"),
        r#"{ "name": "Joint1" }"#,
        r#"{ "name": "Joint1" },
    { "name": "UnselectedJoint" }"#,
    )
}

#[test]
fn imports_skinned_triangle_with_node_level_binding() -> TestResult<()> {
    let (_report, diagnostics) = import_assets(
        "models/skin.gltf",
        [
            ("models/skin.gltf", skinned_triangle_gltf()),
            ("models/skin.bin", skinned_triangle_bin()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    Ok(())
}

#[test]
fn relation_allocation_failure_precedes_finalize_cancellation() -> TestResult<()> {
    // This fixture reserves one palette maximum and four influence-uniqueness marks.
    for (allocation_bytes, cancel) in [(16, false), (16, true), (32, true)] {
        let control = ImportOperationControl::default().with_progress_observer(
            move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                if event.phase() == ImportProgressPhase::Validate {
                    FAIL_RELATION_ALLOCATION.set(allocation_bytes);
                }
                if event.phase() == ImportProgressPhase::Finalize {
                    assert_eq!(FAIL_RELATION_ALLOCATION.replace(0), 0);
                    if cancel {
                        return ProgressDecision::Cancel;
                    }
                }
                ProgressDecision::Continue
            },
        );
        let (result, _) = import_assets_result_with_control(
            "models/skin.gltf",
            [
                ("models/skin.gltf", skinned_triangle_gltf()),
                ("models/skin.bin", skinned_triangle_bin()),
            ],
            sidecar_options(),
            control,
        )?;
        let failure = expected_error(result)?;
        let ImportCause::Scope(abort) = failure.cause() else {
            panic!("expected the original allocation error, got {failure:?}");
        };
        assert!(
            matches!(
                abort.cause(),
                ScopeAbortCause::SceneAllocation(StoreRuntimeError::BatchAllocationFailed)
            ),
            "unexpected cause: {:?}",
            abort.cause()
        );
        assert_eq!(failure.last_completed().phase(), ImportPhase::DraftBuilt);
        let terminal_control = cancel.then_some(ControlCause::Cancelled {
            origin: CancellationOrigin::Observer,
        });
        assert_eq!(failure.terminal_control_cause(), terminal_control.as_ref());
    }
    Ok(())
}

#[test]
fn skin_direct_origin_keeps_source_ordinal_with_both_joint_orders() -> TestResult<()> {
    for joint_order in ["[1, 3]", "[3, 1]"] {
        let gltf = replace_fixture_fragment(
            String::from_utf8(skinned_triangle_gltf())?,
            r#""joints": [1, 3]"#,
            &format!(r#""joints": {joint_order}"#),
        );
        let (report, diagnostics) = import_assets(
            "models/skin.gltf",
            [
                ("models/skin.gltf", gltf.into_bytes()),
                ("models/skin.bin", skinned_triangle_bin()),
            ],
            sidecar_options(),
        )?;
        assert!(diagnostics.is_empty());
        let scene = report.scene();
        let skin = scene.skins().next().expect("selected skin");
        assert_eq!(skin.joint_count(), 2);
        let source = scene.source_origin(skin.metadata_owner())?.unwrap();
        assert_eq!(source.resource().identity(), "models/skin.gltf");
        assert_eq!(
            structural_locator(source.locator()).map(source_coordinates),
            Some((SourceObjectKind::Skin, None, 0))
        );
        let expected = if joint_order == "[1, 3]" {
            ["Joint0", "Joint1"]
        } else {
            ["Joint1", "Joint0"]
        };
        let names = skin
            .joints()
            .map(|joint| scene.node(joint).unwrap().name().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(names, expected);
    }
    Ok(())
}

#[test]
fn imports_only_the_selected_scenes_referenced_skin() -> TestResult<()> {
    let gltf = replace_fixture_fragment(
        skinned_triangle_with_unselected_joint(),
        r#""scene": 0,
  "scenes": [{ "nodes": [0] }],"#,
        r#""scene": 1,
  "scenes": [{ "nodes": [4] }, { "nodes": [0] }],"#,
    );
    let gltf = replace_fixture_fragment(
        gltf,
        r#"{ "name": "MeshNode", "mesh": 0, "skin": 0 }"#,
        r#"{ "name": "MeshNode", "mesh": 0, "skin": 1 }"#,
    );
    let gltf = replace_fixture_fragment(
        gltf,
        r#""skins": [{ "name": "Skin", "joints": [1, 3], "skeleton": 1, "inverseBindMatrices": 4 }]"#,
        r#""skins": [
    { "name": "UnusedSkin", "joints": [4], "skeleton": 4 },
    { "name": "Skin", "joints": [1, 3], "skeleton": 1, "inverseBindMatrices": 4 }
  ]"#,
    )
    .into_bytes();
    let (_report, diagnostics) = import_assets(
        "models/skin.gltf",
        [
            ("models/skin.gltf", gltf),
            ("models/skin.bin", skinned_triangle_bin()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    Ok(())
}

#[test]
fn selected_skin_rejects_a_joint_outside_the_imported_scene() -> TestResult<()> {
    let gltf = replace_fixture_fragment(
        skinned_triangle_with_unselected_joint(),
        r#""joints": [1, 3]"#,
        r#""joints": [1, 4]"#,
    )
    .into_bytes();
    let mut options = sidecar_options();
    options.limits.max_dependency_references = 0;
    let (result, diagnostics) =
        import_assets_result("models/skin.gltf", [("models/skin.gltf", gltf)], options)?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("joint node 4 outside the imported scene"),
    )?;
    assert!(error.source_scope_record().is_none());
    Ok(())
}

#[test]
fn selected_skin_rejects_a_skeleton_outside_the_imported_scene() -> TestResult<()> {
    let gltf = replace_fixture_fragment(
        skinned_triangle_with_unselected_joint(),
        r#""skeleton": 1"#,
        r#""skeleton": 4"#,
    )
    .into_bytes();
    let mut options = sidecar_options();
    options.limits.max_dependency_references = 0;
    let (result, diagnostics) =
        import_assets_result("models/skin.gltf", [("models/skin.gltf", gltf)], options)?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("skeleton root node 4 outside the imported scene"),
    )?;
    assert!(error.source_scope_record().is_none());
    Ok(())
}

#[test]
fn selected_skin_without_mesh_is_rejected_before_dependency_io() -> TestResult<()> {
    let gltf = String::from_utf8(skinned_triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#"{ "name": "MeshNode", "mesh": 0, "skin": 0 }"#,
            r#"{ "name": "MeshNode", "skin": 0 }"#,
        )
        .into_bytes();
    let mut options = sidecar_options();
    options.limits.max_dependency_references = 0;
    let (result, diagnostics) =
        import_assets_result("models/skin.gltf", [("models/skin.gltf", gltf)], options)?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("declares a skin without a mesh"),
    )?;
    assert!(error.source_scope_record().is_none());
    Ok(())
}

#[test]
fn higher_influence_set_requires_its_weight_partner_before_dependency_io() -> TestResult<()> {
    let gltf = String::from_utf8(skinned_triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#""JOINTS_0": 2, "WEIGHTS_0": 3"#,
            r#""JOINTS_0": 2, "WEIGHTS_0": 3, "JOINTS_1": 2"#,
        )
        .into_bytes();
    let mut options = sidecar_options();
    options.limits.max_dependency_references = 0;
    let (result, diagnostics) =
        import_assets_result("models/skin.gltf", [("models/skin.gltf", gltf)], options)?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("JOINTS and WEIGHTS"),
    )?;
    assert!(error.source_scope_record().is_none());
    Ok(())
}

#[test]
fn skin_without_inverse_bind_matrices_uses_identity_defaults() -> TestResult<()> {
    let (_report, diagnostics) = import_assets(
        "models/skin.gltf",
        [
            (
                "models/skin.gltf",
                skinned_triangle_without_inverse_bind_matrices_gltf(),
            ),
            ("models/skin.bin", skinned_triangle_bin()),
        ],
        sidecar_options(),
    )?;

    assert!(diagnostics.is_empty());
    Ok(())
}

#[test]
fn joint_index_outside_skin_palette_is_invalid_scene() -> TestResult<()> {
    let (result, diagnostics) = import_assets_result(
        "models/skin.gltf",
        [
            ("models/skin.gltf", skinned_triangle_gltf()),
            ("models/skin.bin", skinned_triangle_bin_with_joint_index(2)),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_eq!(
        error.scene_validation_error(),
        Some(&SceneValidationError::PaletteJointOutOfRange {
            instance: 0,
            logical_mesh: 0,
            skin: 0,
            joint_count: 2,
            primitive: 0,
            influence: 0,
            palette_joint: 2,
        })
    );
    let ImportTerminalCause::Failure(terminal) = error.resource_usage().terminal_cause() else {
        panic!("semantic rejection must retain failure evidence");
    };
    assert_eq!(terminal.class(), ImportTerminalFailureClass::Requested);
    assert_eq!(terminal.code(), 0x5343_1104);
    Ok(())
}

#[test]
fn inverse_bind_matrix_count_below_joint_count_is_rejected_before_dependency_io() -> TestResult<()>
{
    let gltf = String::from_utf8(skinned_triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#"{ "bufferView": 4, "componentType": 5126, "count": 2, "type": "MAT4" }"#,
            r#"{ "bufferView": 4, "componentType": 5126, "count": 1, "type": "MAT4" }"#,
        )
        .into_bytes();
    let (result, diagnostics) = import_assets_result(
        "models/skin.gltf",
        [
            ("models/skin.gltf", gltf),
            ("models/skin.bin", skinned_triangle_bin()),
        ],
        common::GltfTestOptions::memory(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("inverse bind matrix count"),
    )?;
    Ok(())
}

#[test]
fn inverse_bind_matrices_accept_exact_or_extra_counts_and_retain_only_joint_rows() -> TestResult<()>
{
    let mut expected = [Mat4::IDENTITY; 2];
    expected[0].cols[3][0] = 2.0;
    expected[1].cols[3][1] = -3.0;
    for extra in [false, true] {
        let mut document: serde_json::Value = serde_json::from_slice(&skinned_triangle_gltf())?;
        let mut bytes = skinned_triangle_bin();
        bytes.truncate(116);
        for matrix in expected {
            bytes.extend(
                matrix
                    .cols
                    .iter()
                    .flatten()
                    .flat_map(|value| value.to_le_bytes()),
            );
        }
        if extra {
            let mut trailing = Mat4::IDENTITY;
            trailing.cols[3][2] = 99.0;
            bytes.extend(
                trailing
                    .cols
                    .iter()
                    .flatten()
                    .flat_map(|value| value.to_le_bytes()),
            );
            document["accessors"][4]["count"] = serde_json::json!(3);
        }
        document["buffers"][0]["byteLength"] = serde_json::json!(bytes.len());
        document["bufferViews"][4]["byteLength"] = serde_json::json!(bytes.len() - 116);
        let (report, diagnostics) = import_assets(
            "models/skin.gltf",
            [
                ("models/skin.gltf", serde_json::to_vec(&document)?),
                ("models/skin.bin", bytes),
            ],
            sidecar_options(),
        )?;
        assert!(diagnostics.is_empty());
        let skin = report.scene().skins().next().expect("selected skin");
        assert_eq!(skin.joint_count(), 2);
        assert_eq!(skin.inverse_bind_matrices().collect::<Vec<_>>(), expected);
    }
    Ok(())
}

#[test]
fn extra_inverse_bind_rows_still_require_a_complete_accessor_source_range() -> TestResult<()> {
    let mut document: serde_json::Value = serde_json::from_slice(&skinned_triangle_gltf())?;
    document["accessors"][4]["count"] = serde_json::json!(3);
    let (result, diagnostics) = import_assets_result(
        "models/skin.gltf",
        [("models/skin.gltf", serde_json::to_vec(&document)?)],
        common::GltfTestOptions::memory(),
    )?;
    let error = expected_error(result)?;
    assert!(diagnostics.is_empty());
    assert_gltf_failure(&error, GltfFailureCode::InvalidAccessor, None)?;
    Ok(())
}

#[test]
fn extra_inverse_bind_rows_do_not_allow_truncated_buffer_bytes() -> TestResult<()> {
    let mut document: serde_json::Value = serde_json::from_slice(&skinned_triangle_gltf())?;
    document["accessors"][4]["count"] = serde_json::json!(3);
    document["bufferViews"][4]["byteLength"] = serde_json::json!(192);
    document["buffers"][0]["byteLength"] = serde_json::json!(308);
    let (result, diagnostics) = import_assets_result(
        "models/skin.gltf",
        [
            ("models/skin.gltf", serde_json::to_vec(&document)?),
            ("models/skin.bin", skinned_triangle_bin()),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;
    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("declares 308 bytes"),
    )?;
    Ok(())
}

#[test]
fn inverse_bind_matrix_type_mismatch_is_parse_error_before_reader() -> TestResult<()> {
    let gltf = String::from_utf8(skinned_triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(
            r#"{ "bufferView": 4, "componentType": 5126, "count": 2, "type": "MAT4" }"#,
            r#"{ "bufferView": 4, "componentType": 5126, "count": 2, "type": "VEC4" }"#,
        )
        .into_bytes();
    let (result, diagnostics) = import_assets_result(
        "models/skin.gltf",
        [
            ("models/skin.gltf", gltf),
            ("models/skin.bin", skinned_triangle_bin()),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("inverseBindMatrices accessor"),
    )?;
    Ok(())
}

#[test]
fn inverse_bind_matrices_reject_projective_rows_and_nonfinite_values() -> TestResult<()> {
    // The MAT4 accessor starts at byte 116; glTF stores its columns consecutively.
    for (column, row, value) in [
        (0, 3, 0.125_f32),
        (1, 3, -0.25),
        (2, 3, 0.5),
        (3, 3, 2.0),
        (1, 0, f32::NAN),
    ] {
        let mut bytes = skinned_triangle_bin();
        let offset = 116 + (column * 4 + row) * 4;
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        let (result, diagnostics) = import_assets_result(
            "models/skin.gltf",
            [
                ("models/skin.gltf", skinned_triangle_gltf()),
                ("models/skin.bin", bytes),
            ],
            sidecar_options(),
        )?;
        let error = expected_error(result)?;
        assert!(diagnostics.is_empty());
        assert_gltf_failure(
            &error,
            GltfFailureCode::InvalidDocument,
            Some("inverse bind matrix 0 must be finite and affine"),
        )?;
    }
    Ok(())
}

#[test]
fn inverse_bind_matrices_preserve_affine_shear_reflection_and_signed_zero() -> TestResult<()> {
    let mut bytes = skinned_triangle_bin();
    for (column, row, value) in [(0, 0, -2.0_f32), (0, 1, 0.25), (1, 3, -0.0)] {
        let offset = 116 + (column * 4 + row) * 4;
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let (report, diagnostics) = import_assets(
        "models/skin.gltf",
        [
            ("models/skin.gltf", skinned_triangle_gltf()),
            ("models/skin.bin", bytes),
        ],
        sidecar_options(),
    )?;
    assert!(diagnostics.is_empty());
    let matrix = report
        .scene()
        .skins()
        .next()
        .expect("authored skin")
        .inverse_bind_matrices()
        .next()
        .expect("first inverse bind");
    assert_eq!(matrix.cols[0][0], -2.0);
    assert_eq!(matrix.cols[0][1], 0.25);
    assert_eq!(matrix.cols[1][3].to_bits(), (-0.0_f32).to_bits());
    Ok(())
}

#[test]
fn joint_and_weight_attributes_must_be_paired() -> TestResult<()> {
    let gltf = String::from_utf8(skinned_triangle_gltf())
        .expect("fixture is valid utf-8")
        .replace(r#", "WEIGHTS_0": 3"#, "")
        .into_bytes();
    let (result, diagnostics) = import_assets_result(
        "models/skin.gltf",
        [
            ("models/skin.gltf", gltf),
            ("models/skin.bin", skinned_triangle_bin()),
        ],
        sidecar_options(),
    )?;
    let error = expected_error(result)?;

    assert!(diagnostics.is_empty());
    assert_gltf_failure(
        &error,
        GltfFailureCode::InvalidDocument,
        Some("JOINTS and WEIGHTS"),
    )?;
    Ok(())
}
