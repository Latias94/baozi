mod common;

use baozi_core::AttributeDomain;
use baozi_import::{
    ConformancePolicy, ImportCause, ImportLossKind, ImportOperationControl, LossPolicy,
    ResourceLimits,
};
use common::{TestResult, expected_failure, expected_success, import_assets_result_with_policies};

const FACE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nvt 0 0\nvt 1 1\nf 1 2 3\n";

#[test]
fn only_the_incomplete_line_element_requires_texcoord_loss_authority() -> TestResult<()> {
    let document = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0.25 0.5\nl 1/1 2/1\nl 2/1 3\nf 1 2 3\n";
    for allow in [false, true] {
        let policy = if allow {
            LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss)
        } else {
            LossPolicy::preserve_or_fail()
        };
        let result = import_assets_result_with_policies(
            "partial-line.obj",
            [("partial-line.obj", document.as_slice())],
            ResourceLimits::default(),
            None,
            ConformancePolicy::Strict,
            policy,
            ImportOperationControl::default(),
        )?;
        if allow {
            let report = expected_success(result);
            assert_eq!(report.scene().mesh_count(), 1);
            assert_eq!(report.scene().primitive_count(), 3);
            let primitives = report
                .scene()
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .collect::<Vec<_>>();
            assert!(
                primitives[0]
                    .texcoords(0, AttributeDomain::Corner)
                    .is_some()
            );
            assert!(
                primitives[1]
                    .texcoords(0, AttributeDomain::Corner)
                    .is_none()
            );
            assert_eq!(report.loss_evidence().len(), 1);
            assert_eq!(
                report.loss_evidence()[0].code().as_str(),
                "obj.partial_texcoord_channel"
            );
            assert_eq!(
                report.diagnostics()[0].object_path(),
                Some("/segments/1/attributes/texcoord")
            );
        } else {
            let failure = expected_failure(result);
            assert_eq!(failure.loss_evidence().len(), 1);
            assert_eq!(
                failure.loss_evidence()[0].code().as_str(),
                "obj.partial_texcoord_channel"
            );
            assert_eq!(failure.ledger().committed_scene_publications(), 0);
        }
    }
    Ok(())
}

#[test]
fn malformed_point_or_line_records_remain_format_errors() -> TestResult<()> {
    for statement in [
        "p",
        "p 0",
        "p 5",
        "p nope",
        "p 1/1",
        "p 1//1",
        "p 1/1/1",
        "l",
        "l 1",
        "l 1 0",
        "l 1 5",
        "l 1/0 2/1",
        "l 1/3 2/1",
        "l 1/ 2/1",
        "l 1//1 2//1",
        "l 1/1/1 2/1/1",
    ] {
        let document = format!("{FACE}{statement}\n");
        for conformance in [
            ConformancePolicy::Strict,
            ConformancePolicy::AllowDeclaredRecovery,
        ] {
            let failure = expected_failure(import_assets_result_with_policies(
                "malformed.obj",
                [("malformed.obj", document.as_bytes())],
                ResourceLimits::default(),
                None,
                conformance,
                LossPolicy::preserve_or_fail()
                    .allow(ImportLossKind::SourceSemanticLoss)
                    .allow(ImportLossKind::FormatRecovery),
                ImportOperationControl::default(),
            )?);
            assert!(
                matches!(failure.cause(), ImportCause::Format(_)),
                "{statement}"
            );
            assert!(failure.loss_evidence().is_empty(), "{statement}");
            assert_eq!(failure.ledger().committed_scene_publications(), 0);
        }
    }
    Ok(())
}
