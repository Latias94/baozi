mod common;

use baozi_format_gltf::{FORMAT_ID, GltfImporter};
use baozi_import::authoring::FormatId;
use baozi_import::{
    DetectionFailure, DetectionInconclusive, DetectionOptions, DetectionOutcome, FormatSelection,
    ImportCause, ImportConfigOverlay, ImportOperationControl, ImportPlan, ImportRequest,
    ImportRequestLayer, OptionCompileLimits, ReadConfidence, RegistryBuildLimits, RegistryBuilder,
};
use baozi_io::AssetPath;
use common::{TestResult, data_uri_gltf, detection_outcome, expected_error, triangle_gltf};

#[test]
fn detects_gltf_json() -> TestResult<()> {
    assert_eq!(
        detection_outcome("scene.gltf", triangle_gltf(), 4096)?,
        DetectionOutcome::Match(ReadConfidence::Likely)
    );
    Ok(())
}

#[test]
fn detects_glb_magic() -> TestResult<()> {
    assert_eq!(
        detection_outcome("scene.glb", b"glTF\x02\0\0\0".to_vec(), 4096)?,
        DetectionOutcome::Match(ReadConfidence::Certain)
    );
    Ok(())
}

#[test]
fn glb_magic_requires_all_four_bytes() -> TestResult<()> {
    let bytes = b"glTF\x02\0\0\0".to_vec();
    assert_eq!(
        detection_outcome("scene.mesh", bytes.clone(), 3)?,
        DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted)
    );
    assert_eq!(
        detection_outcome("scene.mesh", bytes, 4)?,
        DetectionOutcome::Match(ReadConfidence::Certain)
    );
    Ok(())
}

#[test]
fn completed_json_signature_survives_a_probe_cut_inside_utf8() -> TestResult<()> {
    let mut bytes = br#"{"asset":{"version":"2.0"},"name":""#.to_vec();
    bytes.extend_from_slice("包".as_bytes());
    bytes.extend_from_slice(br#""}"#);

    let visible_len = (bytes.len() - 3) as u64;
    assert_eq!(
        detection_outcome("scene.mesh", bytes, visible_len)?,
        DetectionOutcome::Match(ReadConfidence::Likely)
    );
    Ok(())
}

#[test]
fn development_probe_limit_bounds_content_detection() -> TestResult<()> {
    assert_eq!(
        detection_outcome("scene.mesh", triangle_gltf(), 1)?,
        DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted)
    );
    assert_eq!(
        detection_outcome("scene.mesh", triangle_gltf(), 4096)?,
        DetectionOutcome::Match(ReadConfidence::Likely)
    );
    Ok(())
}

#[test]
fn escaped_signatures_select_gltf_and_reach_the_parser() -> TestResult<()> {
    let plain = String::from_utf8(data_uri_gltf())?;
    let automatic = FormatSelection::Automatic;
    let forced = FormatSelection::Forced(FormatId::new(FORMAT_ID)?);
    let baseline = gltf_plan(plain.len() as u64, automatic.clone())?.read_bytes(
        AssetPath::new("triangle")?,
        plain.as_bytes(),
        ImportOperationControl::default(),
    )?;
    assert_eq!(
        baseline.selected_detection().outcome(),
        &DetectionOutcome::Match(ReadConfidence::Likely)
    );
    assert!(baseline.diagnostics().is_empty());
    let baseline_scene = baseline.scene();
    let baseline_mesh = baseline_scene.meshes().next().unwrap();
    let expected = baseline_mesh.primitives().next().unwrap();
    let expected_positions = expected.positions().unwrap();

    for (key, escaped) in [
        (r#""asset""#, r#""\u0061sset""#),
        (r#""version""#, r#""\u0076ersion""#),
        (r#""2.0""#, r#""\u0032.0""#),
        (r#""2.0""#, r#""000000000000000000002\u002e0000""#),
    ] {
        let escaped = plain.replacen(key, escaped, 1);
        let complete = escaped.len() as u64;
        for (selection, budget, outcome) in [
            (
                forced.clone(),
                1,
                DetectionOutcome::Inconclusive(DetectionInconclusive::ProbeExhausted),
            ),
            (
                automatic.clone(),
                complete,
                DetectionOutcome::Match(ReadConfidence::Likely),
            ),
        ] {
            let report = gltf_plan(budget, selection)?.read_bytes(
                AssetPath::new("triangle")?,
                escaped.as_bytes(),
                ImportOperationControl::default(),
            )?;
            assert_eq!(
                report.selected_detection().outcome(),
                &outcome,
                "{key} with {budget} probe bytes"
            );
            assert!(report.diagnostics().is_empty());
            let scene = report.scene();
            assert_eq!(scene.mesh_count(), baseline_scene.mesh_count());
            assert_eq!(scene.primitive_count(), baseline_scene.primitive_count());
            let mesh = scene.meshes().next().unwrap();
            let actual = mesh.primitives().next().unwrap();
            assert_eq!(actual.topology(), expected.topology());
            assert_eq!(actual.indices(), expected.indices());
            assert_eq!(actual.vertex_count(), expected.vertex_count());
            let positions = actual.positions().unwrap();
            for vertex in 0..actual.vertex_count() as usize {
                assert_eq!(
                    positions.element(vertex),
                    expected_positions.element(vertex)
                );
            }
        }
    }
    Ok(())
}

#[test]
fn json_signature_requires_the_root_asset_version() -> TestResult<()> {
    for bytes in [
        br#"{"asset":{"version":"1.1","tilesetVersion":"2.0"}}"#.as_slice(),
        br#"{"asset":{"extras":{"version":"2.0"}}}"#,
        br#"{"other":[{"asset":{"version":"2.0"}}]}"#,
        br#"{"asset":{"version":2.0},"other":"2.0"}"#,
        br#"{"asset":{"name":"2.0"},"version":"2.0"}"#,
    ] {
        assert_eq!(
            detection_outcome("manifest", bytes.to_vec(), 4096)?,
            DetectionOutcome::Inconclusive(DetectionInconclusive::InsufficientContentEvidence),
            "{}",
            str::from_utf8(bytes)?
        );
    }
    let gltf = br#"{"extras":[{"asset":{"version":"1.1"}},"escaped \" } ] ,"],"asset":{"extras":{"version":"1.0"},"version":"2.1","minVersion":"2.0"}}"#;
    assert_eq!(
        detection_outcome("scene", gltf.to_vec(), 4096)?,
        DetectionOutcome::Match(ReadConfidence::Likely)
    );
    Ok(())
}

#[test]
fn generic_json_does_not_select_gltf_automatically() -> TestResult<()> {
    let bytes = br#"{"name":"settings","enabled":true}"#;
    let failure = expected_error(
        gltf_plan(bytes.len() as u64, FormatSelection::Automatic)?.read_bytes(
            AssetPath::new("settings.json")?,
            bytes,
            ImportOperationControl::default(),
        ),
    )?;
    assert!(matches!(
        failure.cause(),
        ImportCause::Detection(DetectionFailure::NoSelection {
            had_match: false,
            had_inconclusive: true,
            had_fault: false,
        })
    ));
    assert_eq!(
        failure.detection_evidence()[0].outcome(),
        &DetectionOutcome::Inconclusive(DetectionInconclusive::InsufficientContentEvidence)
    );
    Ok(())
}

#[test]
fn forced_gltf_rejects_contrary_complete_probes() -> TestResult<()> {
    let forced = FormatSelection::Forced(FormatId::new(FORMAT_ID)?);
    for bytes in [b"ply\nformat ascii 1.0\nend_header\n".as_slice(), b"{\xe5"] {
        let failure = expected_error(gltf_plan(bytes.len() as u64, forced.clone())?.read_bytes(
            AssetPath::new("triangle")?,
            bytes,
            ImportOperationControl::default(),
        ))?;
        assert!(matches!(
            failure.cause(),
            ImportCause::Detection(DetectionFailure::ForcedFormatContradiction { format })
                if format.as_str() == FORMAT_ID
        ));
        assert_eq!(
            failure.detection_evidence()[0].outcome(),
            &DetectionOutcome::NoMatch
        );
    }
    Ok(())
}

fn gltf_plan(max_probe_bytes: u64, selection: FormatSelection) -> TestResult<ImportPlan> {
    let mut registry = RegistryBuilder::new();
    registry.register(GltfImporter)?;
    let snapshot = registry.freeze(RegistryBuildLimits::default())?;
    let config = ImportConfigOverlay::default()
        .with_detection_options(DetectionOptions::new(max_probe_bytes)?)
        .with_format_selection(selection);
    Ok(snapshot.plan(
        &ImportRequest::new().with_caller_layer(ImportRequestLayer::new(config)),
        OptionCompileLimits::default(),
    )?)
}
