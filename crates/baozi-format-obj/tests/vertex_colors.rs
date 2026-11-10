mod common;

use baozi_core::{AttributeData, AttributeDomain, AttributeSemanticRef};
use common::{TestResult, import_bytes};

#[test]
fn rgb_rgba_and_uncolored_vertices_keep_effective_values_and_source_presence() -> TestResult<()> {
    let report = import_bytes(
        "colors.obj",
        b"v 2 4 6 2\nv 1 0 0 0.5 0.25 1\nv 0 1 0 1 0 0 0.25\nf -3 -2 -1\n",
    )?;
    assert!(report.loss_evidence().is_empty());
    assert!(report.diagnostics().is_empty());
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(
        primitive.positions().unwrap().data(),
        AttributeData::DenseF32 {
            lanes: 3,
            values: &[1.0, 2.0, 3.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        }
    );
    assert_eq!(
        primitive
            .attribute(AttributeSemanticRef::Color(0), AttributeDomain::Vertex)
            .unwrap()
            .data(),
        AttributeData::DenseF32 {
            lanes: 4,
            values: &[1.0, 1.0, 1.0, 1.0, 0.5, 0.25, 1.0, 1.0, 1.0, 0.0, 0.0, 0.25]
        }
    );
    let presence = primitive
        .attributes()
        .find(|attribute| {
            attribute.semantic() == AttributeSemanticRef::Custom("obj:color_components")
        })
        .expect("source component count distinguishes fallback, RGB and RGBA");
    assert_eq!(presence.domain(), AttributeDomain::Vertex);
    assert_eq!(
        presence.data(),
        AttributeData::DenseU32 {
            lanes: 1,
            values: &[0, 3, 4]
        }
    );
    Ok(())
}

#[test]
fn colors_follow_source_indices_without_welding_equal_positions() -> TestResult<()> {
    let report = import_bytes(
        "same-position.obj",
        b"v 0 0 0 1 0 0\nv 0 0 0 0 0 1 0.5\np -1 -2 -1\n",
    )?;
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.vertex_count(), 2);
    assert_eq!(primitive.indices(), Some(&[0, 1, 0][..]));
    assert_eq!(
        primitive
            .attribute(AttributeSemanticRef::Color(0), AttributeDomain::Vertex)
            .unwrap()
            .data(),
        AttributeData::DenseF32 {
            lanes: 4,
            values: &[0.0, 0.0, 1.0, 0.5, 1.0, 0.0, 0.0, 1.0]
        }
    );
    Ok(())
}

#[test]
fn late_color_records_backfill_presence_without_rewriting_earlier_references() -> TestResult<()> {
    let report = import_bytes(
        "late-colors.obj",
        b"v 0 0 0\nv 1 0 0\np -1\nv 0 1 0 0.25 0.5 0.75\np -1 -2\nv 0 0 1\np -1\n",
    )?;
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.indices(), Some(&[0, 1, 0, 2][..]));
    assert_eq!(
        primitive
            .attribute(AttributeSemanticRef::Color(0), AttributeDomain::Vertex)
            .unwrap()
            .data(),
        AttributeData::DenseF32 {
            lanes: 4,
            values: &[1.0, 1.0, 1.0, 1.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0, 1.0, 1.0],
        }
    );
    assert_eq!(
        primitive
            .attribute(
                AttributeSemanticRef::Custom("obj:color_components"),
                AttributeDomain::Vertex
            )
            .unwrap()
            .data(),
        AttributeData::DenseU32 {
            lanes: 1,
            values: &[0, 3, 0],
        }
    );
    assert!(report.loss_evidence().is_empty());
    Ok(())
}

#[test]
fn an_unreferenced_color_does_not_invent_an_authored_color_channel() -> TestResult<()> {
    let report = import_bytes(
        "unused-color.obj",
        b"v 9 9 9 1 0 0\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 2 3 4\n",
    )?;
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.attributes().len(), 1);
    assert!(
        primitive
            .attribute(AttributeSemanticRef::Color(0), AttributeDomain::Vertex)
            .is_none()
    );
    assert!(
        primitive
            .attribute(
                AttributeSemanticRef::Custom("obj:color_components"),
                AttributeDomain::Vertex
            )
            .is_none()
    );
    assert!(report.loss_evidence().is_empty());
    Ok(())
}
