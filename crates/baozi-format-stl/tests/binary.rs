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
    assert!(report.resource_usage().peak_live_bytes() > 0);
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
    let bytes = binary_stl(b"binary", &[BinaryFacet::unit_triangle()]);
    let mut trailing = bytes.clone();
    trailing.push(0);
    let mut wrong_count = bytes.clone();
    wrong_count[80..84].copy_from_slice(&u32::MAX.to_le_bytes());
    for malformed in [&bytes[..bytes.len() - 1], &trailing, &wrong_count] {
        let failure =
            import_bytes_with_limits("malformed.stl", malformed, ResourceLimits::default())
                .expect_err("binary STL length must match exactly");
        assert!(matches!(
            failure.cause(),
            ImportCause::Format(_) | ImportCause::UnsupportedFormat | ImportCause::Detection(_)
        ));
    }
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
        let ImportTerminalCause::Failure(terminal) = failure.resource_usage().terminal_cause()
        else {
            panic!("expected canonical authoring rejection")
        };
        assert_eq!(terminal.class(), ImportTerminalFailureClass::Requested);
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
}

#[test]
fn materialise_header_color_maps_to_default_material() -> TestResult {
    let bytes = binary_stl(b"COLOR=\x20\x40\x80\xff", &[BinaryFacet::unit_triangle()]);
    let report = import_bytes("materialise-color.stl", &bytes)?;
    let snapshot = scene_snapshot(&report)?;
    assert!(snapshot_line(&snapshot, "material[0]").contains(concat!(
        "factors(present,total=40)=[",
        "0x00000000,0x00000000,0x00000000,",
        "0x3e008081,0x3e808081,0x3f008081,0x3ff0000000000000"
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
fn binary_facet_budget_is_exact_and_denies_the_batch_before_growth() {
    const SOURCE: &str = "binary-envelope.stl";
    let bytes = binary_stl(b"binary", &[BinaryFacet::unit_triangle(); 2]);
    assert_eq!(bytes.len(), 184);
    let mut exact = ResourceLimits::default();
    exact.max_faces = 2;
    let report = import_bytes_with_limits(SOURCE, &bytes, exact)
        .expect("the exact facet budget must admit the complete binary import");
    assert_eq!(report.scene().mesh_count(), 1);
    let mut below = ResourceLimits::default();
    below.max_faces = 1;
    let failure = import_bytes_with_limits(SOURCE, &bytes, below)
        .expect_err("one face below the batch must fail before growth");
    assert!(
        matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(),
        baozi_import::ScopeAbortCause::Ledger(baozi_import::LedgerCause::LimitExceeded {
            class: baozi_operation::CounterClass::Attempted,
            dimension: ImportDimension::Faces, value: 2, limit: 1,
        })))
    );
}

#[test]
fn binary_columns_fit_their_fixed_output_capacity() {
    const FACETS: usize = 4_097;
    const SOURCE: &str = "fixed-columns.stl";
    let mut facets = vec![BinaryFacet::unit_triangle(); FACETS];
    facets[FACETS - 1].vertices[0][0] = -0.0;
    let bytes = binary_stl(b"binary", &facets);
    let mut limits = ResourceLimits::default();
    limits.max_canonical_payload_bytes = 200 * 1024;
    let report = import_bytes_with_limits(SOURCE, &bytes, limits.clone())
        .expect("the owned columns and their small Scene tables fit within 200 KiB");
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    let AttributeData::DenseF32 { lanes: 3, values } = primitive.positions().unwrap().data() else {
        panic!("expected F32 positions");
    };
    assert_eq!(values.len(), FACETS * 9);
    assert_eq!(values[(FACETS - 1) * 9].to_bits(), (-0.0_f32).to_bits());
    assert_eq!(
        primitive.normals(AttributeDomain::Face).unwrap().len(),
        FACETS
    );
    assert!(primitive.indices().is_none());

    let limit = (FACETS * 9 * size_of::<f32>()) as u64 - 1;
    limits.max_canonical_payload_bytes = limit;
    let failure = import_bytes_with_limits(SOURCE, &bytes, limits)
        .expect_err("a limit below the position column size must still reject");
    assert!(
        matches!(
            failure.cause(),
            ImportCause::Scope(abort) if matches!(abort.cause(),
                baozi_import::ScopeAbortCause::Ledger(baozi_import::LedgerCause::LimitExceeded {
                    class: baozi_operation::CounterClass::Live,
                    dimension: ImportDimension::CanonicalOutputBytes,
                    value,
                    limit: applied_limit,
                }) if *value > limit && *applied_limit == limit)
        ),
        "{failure:?}"
    );
}
