mod common;

use baozi_core::{AttributeData, AttributeDomain, TopologyKind};
use common::{TestResult, import_bytes};

#[test]
fn mixed_source_object_retains_ordered_points_lines_and_surfaces() -> TestResult<()> {
    let report = import_bytes("mixed.obj", b"o mixed\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\np -1\nl -3/1 -2/2\nf -3/1 -2/2 -1/3\n")?;
    assert!(report.loss_evidence().is_empty());
    assert!(report.diagnostics().is_empty());
    let scene = report.scene();
    assert_eq!(scene.mesh_count(), 1);
    assert_eq!(scene.mesh_instance_count(), 1);
    let mesh = scene.meshes().next().unwrap();
    assert_eq!(mesh.name(), Some("mixed"));
    let primitives = mesh.primitives().collect::<Vec<_>>();
    assert_eq!(primitives.len(), 3);
    assert_eq!(
        primitives.iter().map(|p| p.topology()).collect::<Vec<_>>(),
        [
            TopologyKind::Points,
            TopologyKind::LineList,
            TopologyKind::TriangleList
        ]
    );
    assert_eq!(primitives[0].indices(), Some(&[0][..]));
    assert_eq!(
        primitives[0].positions().unwrap().data(),
        AttributeData::DenseF32 {
            lanes: 3,
            values: &[0.0, 1.0, 0.0]
        }
    );
    assert_eq!(
        primitives[1]
            .texcoords(0, AttributeDomain::Corner)
            .unwrap()
            .data(),
        AttributeData::DenseF32 {
            lanes: 2,
            values: &[0.0, 0.0, 1.0, 0.0]
        }
    );
    assert_eq!(primitives[2].indices(), Some(&[0, 1, 2][..]));
    Ok(())
}

#[test]
fn independent_line_statements_do_not_gain_a_connecting_edge() -> TestResult<()> {
    let report = import_bytes(
        "lines.obj",
        b"v 0 0 0\nv 1 0 0\nv 2 0 0\nv 3 0 0\nl 1 2\nl 3 4\nl 1 3 4\n",
    )?;
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.topology(), TopologyKind::LineList);
    assert_eq!(primitive.indices(), Some(&[0, 1, 2, 3, 0, 2, 2, 3][..]));
    assert_eq!(primitive.vertex_count(), 4);
    assert_eq!(primitive.corner_count(), 8);
    assert_eq!(primitive.face_count(), 4);
    Ok(())
}

#[test]
fn point_only_sources_and_complete_channel_changes_are_lossless() -> TestResult<()> {
    let points = import_bytes("points.obj", b"v 1 2 3\nv 4 5 6\np -1 1\n")?;
    assert_eq!(
        points
            .scene()
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .topology(),
        TopologyKind::Points
    );
    let report = import_bytes(
        "channels.obj",
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nf 1/1 2/1 3/1\nf 1 2 3\nf 1/1 3/1 2/1\n",
    )?;
    assert!(report.loss_evidence().is_empty());
    assert_eq!(report.scene().mesh_count(), 1);
    let primitives = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .collect::<Vec<_>>();
    assert_eq!(primitives.len(), 3);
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
    assert!(
        primitives[2]
            .texcoords(0, AttributeDomain::Corner)
            .is_some()
    );
    Ok(())
}

#[test]
fn negative_line_references_resolve_each_source_table_at_the_statement() -> TestResult<()> {
    let report = import_bytes(
        "negative-lines.obj",
        b"v 10 0 0\nv 20 0 0\nvt 0.25 0.75\nvt 0.5 1\nvt 0.75 0.125\nl -2/-3 -1/-1\nv 30 0 0\nvt 0.875 0.625\nl -1/-1 1/2\n",
    )?;
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    assert_eq!(primitive.indices(), Some(&[0, 1, 2, 0][..]));
    assert_eq!(
        primitive.positions().unwrap().data(),
        AttributeData::DenseF32 {
            lanes: 3,
            values: &[10.0, 0.0, 0.0, 20.0, 0.0, 0.0, 30.0, 0.0, 0.0],
        }
    );
    assert_eq!(
        primitive
            .texcoords(0, AttributeDomain::Corner)
            .unwrap()
            .data(),
        AttributeData::DenseF32 {
            lanes: 2,
            values: &[0.25, 0.75, 0.75, 0.125, 0.875, 0.625, 0.5, 1.0],
        }
    );
    assert!(report.loss_evidence().is_empty());
    Ok(())
}
