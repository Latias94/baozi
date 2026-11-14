mod common;

use baozi_core::{AttributeData, AttributeDomain};
use baozi_format_stl::StlFailureCode;
use baozi_import::{
    DetectionOutcome, ImportCause, ImportDimension, ImportOperationControl, ImportTerminalCause,
    ImportTerminalFailureClass, ReadConfidence, ResourceLimits,
};
use baozi_io::AssetPath;
use common::{
    BinaryFacet, TestImportOutcome, ascii_triangle, binary_stl, expected_stl_failure, import_bytes,
    import_bytes_with_limits, import_plan, scene_snapshot, snapshot_line,
};
use std::error::Error;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

#[test]
fn planned_byte_imports_detach_from_input_and_plan() -> TestResult {
    for (encoding, bytes) in [
        (
            "binary",
            binary_stl(b"binary", &[BinaryFacet::unit_triangle()]),
        ),
        ("ascii", ascii_triangle("detached").into_bytes()),
    ] {
        let report = {
            let plan = import_plan(ResourceLimits::default(), false);
            let source = AssetPath::new(format!("detached-{encoding}.stl"))?;
            let report = TestImportOutcome::new(plan.read_bytes(
                source,
                &bytes,
                ImportOperationControl::default(),
            ))
            .expect("STL caller bytes must import without asset IO");
            drop(plan);
            drop(bytes);
            report
        };

        let snapshot = scene_snapshot(&report)?;
        assert_eq!(snapshot.primitive_index_count(), 0, "{encoding}");
        assert_eq!(snapshot.f32_scalar_count(), 12, "{encoding}");
        let mesh = report.scene().meshes().next().expect("one STL mesh");
        let primitive = mesh.primitives().next().expect("one STL primitive");
        assert!(primitive.indices().is_none(), "{encoding}");
        let AttributeData::DenseF32 { lanes: 3, values } = primitive
            .normals(AttributeDomain::Face)
            .expect("authored facet normals")
            .data()
        else {
            panic!("expected detached dense STL normals");
        };
        assert_eq!(values, &[0.0, 0.0, 1.0]);
        assert!(report.diagnostics().is_empty(), "{encoding}");
        assert!(report.loss_evidence().is_empty(), "{encoding}");
        assert_eq!(report.source().as_str(), format!("detached-{encoding}.stl"));
        assert_eq!(report.ledger().current_live_bytes(), 0, "{encoding}");
    }
    Ok(())
}

#[test]
fn imports_one_triangle_binary_stl_through_session() -> TestResult {
    let bytes = binary_stl(b"binary", &[BinaryFacet::unit_triangle()]);
    let report = import_bytes("triangle.stl", &bytes)?;
    let snapshot = scene_snapshot(&report)?;

    assert_eq!(snapshot.node_count(), 1);
    assert_eq!(snapshot.root_count(), 1);
    assert_eq!(snapshot.logical_mesh_count(), 1);
    assert_eq!(snapshot.primitive_count(), 1);
    assert_eq!(snapshot.attribute_count(), 2);
    assert_eq!(snapshot.primitive_index_count(), 0);
    assert_eq!(snapshot.f32_scalar_count(), 12);
    assert!(snapshot_line(&snapshot, "node[0]").contains(" name=<STL_BINARY> "));
    assert!(snapshot_line(&snapshot, "logical_mesh[0]").contains(" name=<STL_BINARY> "));
    assert!(snapshot_line(&snapshot, "attribute[0]").contains(concat!(
        "values(present,total=9)=[",
        "0x00000000,0x00000000,0x00000000,0x3f800000"
    )));
    assert!(snapshot_line(&snapshot, "attribute[1]").contains(concat!(
        "values(present,total=3)=[",
        "0x00000000,0x00000000,0x3f800000"
    )));
    assert!(report.diagnostics().is_empty());
    assert_eq!(report.ledger().current_live_bytes(), 0);
    assert!(
        report
            .ledger()
            .dimension(ImportDimension::ScratchBytes)
            .expect("STL binary scratch storage")
            .peak_live_bytes()
            > 0
    );
    assert!(
        report
            .ledger()
            .dimension(ImportDimension::CanonicalOutputBytes)
            .expect("STL binary scene storage")
            .peak_live_bytes()
            > 0
    );
    assert_eq!(
        report
            .ledger()
            .dimension(ImportDimension::DecodeWork)
            .expect("binary decode work")
            .attempted(),
        bytes.len() as u64
    );
    Ok(())
}

#[test]
fn binary_with_solid_magic_and_arbitrary_bytes_bypasses_ascii_profile() -> TestResult {
    let mut facet = BinaryFacet::unit_triangle();
    facet.attribute = 0xffff;
    let bytes = binary_stl(b"solid\xff\xfe\0binary", &[facet]);
    let report = import_bytes("arbitrary-bytes.stl", &bytes)?;

    let evidence = report.selected_detection();
    assert_eq!(
        evidence.outcome(),
        &DetectionOutcome::Match(ReadConfidence::Certain)
    );
    let snapshot = scene_snapshot(&report)?;
    assert_eq!(snapshot.primitive_count(), 1);
    assert_eq!(snapshot.primitive_index_count(), 0);
    assert_eq!(snapshot.f32_scalar_count(), 16);
    assert!(snapshot_line(&snapshot, "attribute[0]").contains("elements=3"));
    Ok(())
}

#[test]
fn zero_facet_binary_stl_is_typed_format_failure() {
    let bytes = binary_stl(b"binary", &[]);
    let failure = import_bytes_with_limits("empty.stl", &bytes, ResourceLimits::default())
        .expect_err("empty binary STL must fail");

    assert_eq!(
        expected_stl_failure(&failure).code(),
        StlFailureCode::EmptyGeometry.as_str()
    );
}

#[test]
fn declared_count_must_match_file_size() {
    let mut bytes = binary_stl(b"binary", &[BinaryFacet::unit_triangle()]);
    bytes.truncate(bytes.len() - 1);
    let failure = import_bytes_with_limits("truncated.stl", &bytes, ResourceLimits::default())
        .expect_err("truncated binary STL must fail");
    assert!(matches!(
        failure.cause(),
        ImportCause::Format(_) | ImportCause::UnsupportedFormat | ImportCause::Detection(_)
    ));
}

#[test]
fn non_finite_binary_float_reaches_canonical_validation() {
    let mut first_position = [BinaryFacet::unit_triangle(); 1];
    first_position[0].vertices[1][0] = f32::NAN;
    let mut later_position_and_first_normal = [BinaryFacet::unit_triangle(); 12];
    later_position_and_first_normal[3].vertices[1][2] = f32::INFINITY;
    later_position_and_first_normal[0].normal[0] = f32::NAN;
    let mut later_normal = [BinaryFacet::unit_triangle(); 12];
    later_normal[10].normal[2] = f32::NEG_INFINITY;
    for (facets, attribute, scalar) in [
        (first_position.as_slice(), 0, 3),
        (later_position_and_first_normal.as_slice(), 0, 32),
        (later_normal.as_slice(), 1, 32),
    ] {
        let bytes = binary_stl(b"binary", facets);
        let failure = import_bytes_with_limits("nonfinite.stl", &bytes, ResourceLimits::default())
            .expect_err("non-finite geometry must fail validation");

        assert_eq!(
            failure.scene_validation_error(),
            Some(
                &baozi_import::SceneValidationError::NonFiniteAttributeValue { attribute, scalar }
            )
        );
        let ImportTerminalCause::Failure(terminal) = failure.ledger().terminal_cause() else {
            panic!("expected canonical authoring rejection")
        };
        assert_eq!(terminal.class(), ImportTerminalFailureClass::Requested);
        assert_eq!(failure.ledger().current_live_bytes(), 0);
        assert_eq!(failure.ledger().committed_scene_publications(), 0);
    }
}

#[test]
fn face_limit_is_checked_before_binary_allocation() {
    let bytes = binary_stl(b"binary", &[BinaryFacet::unit_triangle()]);
    let mut limits = ResourceLimits::default();
    limits.max_faces = 0;
    let failure =
        import_bytes_with_limits("limited.stl", &bytes, limits).expect_err("face limit must fail");

    assert!(
        matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(),
        baozi_import::ScopeAbortCause::Ledger(baozi_import::LedgerCause::LimitExceeded {
            class: baozi_operation::CounterClass::Attempted, dimension: ImportDimension::Faces, value: 1, limit: 0,
        })))
    );
    for (dimension, attempted) in [
        (ImportDimension::Faces, 1),
        (ImportDimension::Vertices, 0),
        (ImportDimension::Meshes, 0),
    ] {
        let row = failure.ledger().dimension(dimension).unwrap();
        assert_eq!(
            (row.attempted(), row.consumed()),
            (attempted, 0),
            "{dimension:?}"
        );
    }
    assert_eq!(
        failure
            .ledger()
            .dimension(ImportDimension::CanonicalOutputBytes)
            .unwrap()
            .peak_live_bytes(),
        0
    );
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
}

#[test]
fn materialise_header_color_maps_to_default_material() -> TestResult {
    let bytes = binary_stl(b"COLOR=\x20\x40\x80\xff", &[BinaryFacet::unit_triangle()]);
    let report = import_bytes("materialise-color.stl", &bytes)?;
    let snapshot = scene_snapshot(&report)?;
    assert!(snapshot_line(&snapshot, "material[0]").contains(concat!(
        "factors(present,total=40)=[",
        "0x00000000,0x00000000,0x00000000,",
        "0x3e008081,0x3e808081,0x3f008081,0x3f800000"
    )));
    Ok(())
}

#[test]
fn binary_facet_colors_are_stored_once_per_face() -> TestResult {
    let mut facet = BinaryFacet::unit_triangle();
    facet.attribute = 0x8000 | (31 << 10);
    let bytes = binary_stl(b"binary", &[facet]);
    let report = import_bytes("colored.stl", &bytes)?;
    let snapshot = scene_snapshot(&report)?;

    assert_eq!(snapshot.attribute_count(), 3);
    assert_eq!(snapshot.f32_scalar_count(), 16);
    assert!(snapshot_line(&snapshot, "attribute[2]").contains(concat!(
        "semantic=color semantic_set=0 domain=face scalar=f32 lanes=4 ",
        "normalization=none payload=dense elements=1 "
    )));
    assert!(snapshot_line(&snapshot, "attribute[2]").contains(concat!(
        "values(present,total=4)=[",
        "0x3f800000,0x00000000,0x00000000,0x3f800000"
    )));
    Ok(())
}

#[test]
fn materialise_facet_color_uses_materialise_channel_order() -> TestResult {
    let mut facet = BinaryFacet::unit_triangle();
    facet.attribute = 0x8000 | 31;
    let bytes = binary_stl(b"COLOR=\x20\x40\x80\xff", &[facet]);
    let report = import_bytes("materialise-facet-color.stl", &bytes)?;
    let snapshot = scene_snapshot(&report)?;

    assert!(snapshot_line(&snapshot, "attribute[2]").contains(concat!(
        "values(present,total=4)=[",
        "0x3f800000,0x00000000,0x00000000,0x3f800000"
    )));
    Ok(())
}

#[test]
fn binary_decode_budget_is_exact_and_denies_the_next_batch_before_growth() {
    let bytes = binary_stl(b"binary", &[BinaryFacet::unit_triangle(); 2]);
    assert_eq!(bytes.len(), 184);
    let mut exact = ResourceLimits::default();
    exact.max_decode_work = 184;
    let report = import_bytes_with_limits("binary-exact-envelope.stl", &bytes, exact)
        .expect("exact binary envelope");
    let row = report
        .ledger()
        .dimension(ImportDimension::DecodeWork)
        .unwrap();
    assert_eq!((row.attempted(), row.consumed()), (184, 0));
    let mut below = ResourceLimits::default();
    below.max_decode_work = 183;
    let failure = import_bytes_with_limits("binary-short-envelope.stl", &bytes, below)
        .expect_err("one-short binary envelope");
    assert!(
        matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(),
        baozi_import::ScopeAbortCause::Ledger(baozi_import::LedgerCause::LimitExceeded {
            class: baozi_operation::CounterClass::Attempted, dimension: ImportDimension::DecodeWork, value: 184, limit: 183,
        })))
    );
    let decode = failure
        .ledger()
        .dimension(ImportDimension::DecodeWork)
        .unwrap();
    assert_eq!((decode.attempted(), decode.consumed()), (184, 0));
    for dimension in [
        ImportDimension::Faces,
        ImportDimension::Vertices,
        ImportDimension::Records,
        ImportDimension::Meshes,
    ] {
        let row = failure.ledger().dimension(dimension).unwrap();
        assert_eq!((row.attempted(), row.consumed()), (0, 0), "{dimension:?}");
    }
    assert_eq!(
        failure
            .ledger()
            .dimension(ImportDimension::CanonicalOutputBytes)
            .unwrap()
            .peak_live_bytes(),
        0
    );
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
}
