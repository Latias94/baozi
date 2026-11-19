use baozi_core::{Axis, CameraProjection};
use baozi_format_gltf::GltfFailureCode;
use baozi_import::{FormatFailureDetailValue, SourceScopeEntityKind};
use common::{
    GltfTestOptions, TestResult, assert_gltf_failure, expected_error, glb_with_json, gltf_failure,
    import_assets, import_assets_result,
};
use serde_json::{Value, json};

mod common;

fn camera_document(camera: Value) -> Value {
    json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"camera": 0}],
        "cameras": [camera]
    })
}

fn camera_encodings(document: &Value) -> TestResult<[(&'static str, Vec<u8>); 2]> {
    let json = serde_json::to_vec(document)?;
    let glb = glb_with_json(&json);
    Ok([("camera.gltf", json), ("camera.glb", glb)])
}

#[test]
fn signed_orthographic_magnification_preserves_each_image_axis_reflection() -> TestResult<()> {
    for (xmag, ymag, right, up) in [
        (2.0_f64, 1.0_f64, Axis::PositiveX, Axis::PositiveY),
        (-2.0, 1.0, Axis::NegativeX, Axis::PositiveY),
        (2.0, -1.0, Axis::PositiveX, Axis::NegativeY),
        (-2.0, -1.0, Axis::NegativeX, Axis::NegativeY),
    ] {
        let document = camera_document(json!({
            "type": "orthographic",
            "orthographic": {"xmag": xmag, "ymag": ymag, "znear": 0, "zfar": 10}
        }));
        for (source, bytes) in camera_encodings(&document)? {
            let (report, diagnostics) =
                import_assets(source, [(source, bytes)], GltfTestOptions::memory())?;
            assert!(diagnostics.is_empty());
            assert!(report.loss_evidence().is_empty());
            let CameraProjection::Orthographic(camera) = report
                .scene()
                .cameras()
                .next()
                .expect("selected camera")
                .projection()
            else {
                panic!("orthographic projection must be retained");
            };
            assert_eq!(camera.horizontal_magnification(), xmag.abs());
            assert_eq!(camera.vertical_magnification(), ymag.abs());
            assert_eq!(camera.near(), 0.0);
            assert_eq!(camera.far(), 10.0);
            assert_eq!(camera.axes().right(), right);
            assert_eq!(camera.axes().up(), up);
            assert_eq!(camera.axes().forward(), Axis::NegativeZ);
            let basis = camera.axes().basis_matrix();
            // At node-local (1, 1), the renderer's inverse frame and projection retain 1/xmag, 1/ymag.
            assert_eq!(
                f64::from(basis.cols[0][0]) / camera.horizontal_magnification(),
                1.0 / xmag
            );
            assert_eq!(
                f64::from(basis.cols[1][1]) / camera.vertical_magnification(),
                1.0 / ymag
            );
        }
    }
    Ok(())
}

#[test]
fn schema_valid_large_perspective_fov_is_a_typed_projection_capability_failure() -> TestResult<()> {
    for yfov in [std::f64::consts::PI, 3.25] {
        let document = camera_document(json!({
            "type": "perspective", "perspective": {"yfov": yfov, "znear": 1, "zfar": 10}
        }));
        for (source, bytes) in camera_encodings(&document)? {
            let (result, diagnostics) =
                import_assets_result(source, [(source, bytes)], GltfTestOptions::memory())?;
            let error = expected_error(result)?;
            assert!(diagnostics.is_empty());
            assert_gltf_failure(
                &error,
                GltfFailureCode::UnsupportedFeature,
                Some("camera 0"),
            )?;
            assert!(gltf_failure(&error)?.details().iter().any(|detail| {
                detail.key() == "subject"
                    && matches!(detail.value(), FormatFailureDetailValue::String(value) if value.as_str() == "camera-projection")
            }));
        }
    }
    Ok(())
}

#[test]
fn source_valid_projections_preserve_f64_parameter_bits() -> TestResult<()> {
    let cases = [
        (
            json!({"type": "perspective", "perspective": {"yfov": 1, "znear": 1, "zfar": 1.00000001}}),
            [Some(1.0), None, Some(1.0), Some(1.00000001)],
        ),
        (
            json!({"type": "orthographic", "orthographic": {"xmag": 2, "ymag": 1, "znear": 1, "zfar": 1.00000001}}),
            [Some(2.0), Some(1.0), Some(1.0), Some(1.00000001)],
        ),
        (
            json!({"type": "perspective", "perspective": {"yfov": 1, "znear": 1e-50, "zfar": 10}}),
            [Some(1.0), None, Some(1e-50), Some(10.0)],
        ),
        (
            json!({"type": "perspective", "perspective": {"yfov": 1e-50, "znear": 1, "zfar": 10}}),
            [Some(1e-50), None, Some(1.0), Some(10.0)],
        ),
        (
            json!({"type": "perspective", "perspective": {"yfov": 1, "aspectRatio": 1e-50, "znear": 1, "zfar": 10}}),
            [Some(1.0), Some(1e-50), Some(1.0), Some(10.0)],
        ),
        (
            json!({"type": "orthographic", "orthographic": {"xmag": 1e-50, "ymag": 1, "znear": 0, "zfar": 10}}),
            [Some(1e-50), Some(1.0), Some(0.0), Some(10.0)],
        ),
        (
            json!({"type": "orthographic", "orthographic": {"xmag": 2, "ymag": 1, "znear": 1e-50, "zfar": 10}}),
            [Some(2.0), Some(1.0), Some(1e-50), Some(10.0)],
        ),
        (
            json!({"type": "orthographic", "orthographic": {"xmag": 2, "ymag": 1, "znear": 0, "zfar": 1e-50}}),
            [Some(2.0), Some(1.0), Some(0.0), Some(1e-50)],
        ),
    ];
    for (projection, expected) in cases {
        let document = camera_document(projection);
        let kind = document["cameras"][0]["type"].as_str();
        for (source, bytes) in camera_encodings(&document)? {
            let (report, diagnostics) =
                import_assets(source, [(source, bytes)], GltfTestOptions::memory())?;
            assert!(diagnostics.is_empty());
            assert!(report.loss_evidence().is_empty());
            let camera = report.scene().cameras().next().expect("selected camera");
            let actual = match (kind, camera.projection()) {
                (Some("perspective"), CameraProjection::Perspective(camera)) => [
                    Some(camera.vertical_fov_radians()),
                    camera.aspect_ratio(),
                    Some(camera.near()),
                    camera.far(),
                ],
                (Some("orthographic"), CameraProjection::Orthographic(camera)) => [
                    Some(camera.horizontal_magnification()),
                    Some(camera.vertical_magnification()),
                    Some(camera.near()),
                    Some(camera.far()),
                ],
                _ => panic!("wrong camera projection for {source}: {document}"),
            };
            assert_eq!(
                actual.map(|field| field.map(f64::to_bits)),
                expected.map(|field| field.map(f64::to_bits)),
                "{source}: {document}"
            );
        }
    }
    Ok(())
}

#[test]
fn orthographic_near_preserves_authored_zero_and_positive_subnormals() -> TestResult<()> {
    let tiny = f64::from_bits(1);
    for (near, expected) in [(0.0, 0.0), (-0.0, 0.0), (1e-40, 1e-40), (tiny, tiny)] {
        let document = camera_document(json!({
            "type": "orthographic",
            "orthographic": {"xmag": 2, "ymag": 1, "znear": near, "zfar": 10}
        }));
        for (source, bytes) in camera_encodings(&document)? {
            let (report, diagnostics) =
                import_assets(source, [(source, bytes)], GltfTestOptions::memory())?;
            assert!(diagnostics.is_empty());
            let CameraProjection::Orthographic(camera) =
                report.scene().cameras().next().unwrap().projection()
            else {
                panic!("orthographic projection must be retained");
            };
            assert_eq!(camera.near().to_bits(), expected.to_bits());
            assert_eq!(camera.far(), 10.0);
        }
    }
    Ok(())
}

#[test]
fn schema_invalid_camera_values_remain_invalid_documents() -> TestResult<()> {
    for projection in [
        json!({"type": "orthographic", "orthographic": {"xmag": 0, "ymag": 1, "znear": 0, "zfar": 10}}),
        json!({"type": "orthographic", "orthographic": {"xmag": -0.0, "ymag": 1, "znear": 0, "zfar": 10}}),
        json!({"type": "orthographic", "orthographic": {"xmag": 2, "ymag": 0, "znear": 0, "zfar": 10}}),
        json!({"type": "orthographic", "orthographic": {"xmag": -2, "ymag": 1, "znear": -1, "zfar": 10}}),
        json!({"type": "orthographic", "orthographic": {"xmag": -2, "ymag": 1, "znear": -1e-50, "zfar": 10}}),
        json!({"type": "orthographic", "orthographic": {"xmag": -2, "ymag": 1, "znear": 10, "zfar": 10}}),
        json!({"type": "perspective", "perspective": {"yfov": 0, "znear": 1, "zfar": 10}}),
        json!({"type": "perspective", "perspective": {"yfov": 1, "aspectRatio": 0, "znear": 1, "zfar": 10}}),
        json!({"type": "perspective", "perspective": {"yfov": 3.25, "aspectRatio": 0, "znear": 1, "zfar": 10}}),
        json!({"type": "perspective", "perspective": {"yfov": 3.25, "znear": 0, "zfar": 10}}),
        json!({"type": "perspective", "perspective": {"yfov": 3.25, "znear": 1, "zfar": 1}}),
    ] {
        let document = camera_document(projection);
        for (source, bytes) in camera_encodings(&document)? {
            let (result, diagnostics) =
                import_assets_result(source, [(source, bytes)], GltfTestOptions::memory())?;
            let error = expected_error(result)?;
            assert!(diagnostics.is_empty());
            assert_gltf_failure(&error, GltfFailureCode::InvalidDocument, Some("camera 0"))?;
        }
    }
    Ok(())
}

#[test]
fn omitted_large_fov_camera_remains_a_scope_omission() -> TestResult<()> {
    let mut document = camera_document(json!({
        "type": "perspective", "perspective": {"yfov": 3.25, "znear": 1, "zfar": 10}
    }));
    document["scenes"][0]["nodes"] = json!([]);
    let (report, diagnostics) = import_assets(
        "camera.gltf",
        [("camera.gltf", serde_json::to_vec(&document)?)],
        GltfTestOptions::memory(),
    )?;
    assert!(diagnostics.is_empty());
    assert_eq!(report.scene().camera_count(), 0);
    let counts = report
        .source_scope_record()
        .unwrap()
        .counts(SourceScopeEntityKind::Camera);
    assert_eq!(counts.selected(), 0);
    assert_eq!(counts.omitted(), 1);
    Ok(())
}

#[test]
fn source_scope_records_selected_and_omitted_cameras() -> TestResult<()> {
    let document = br#"{
  "asset": { "version": "2.0", "generator": "baozi-camera-scope-test" },
  "scene": 0,
  "scenes": [{ "nodes": [0] }],
  "nodes": [{ "name": "SelectedCameraNode", "camera": 0 }, { "name": "OmittedCameraNode", "camera": 1 }],
  "cameras": [
    { "name": "Main", "type": "perspective", "perspective": { "yfov": 1.0, "znear": 0.1, "zfar": 100.0 } },
    { "name": "Omitted", "type": "orthographic", "orthographic": { "xmag": 1.0, "ymag": 1.0, "znear": 0.1, "zfar": 100.0 } }
  ]
}"#
    .to_vec();
    let (report, diagnostics) = import_assets(
        "models/cameras.gltf",
        [("models/cameras.gltf", document)],
        GltfTestOptions::memory(),
    )?;

    assert!(diagnostics.is_empty());
    let record = report
        .source_scope_record()
        .expect("camera projection must publish source-scope evidence");
    assert_eq!(record.counts(SourceScopeEntityKind::Camera).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Camera).omitted(), 1);
    Ok(())
}
