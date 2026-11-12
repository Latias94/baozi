mod common;

use baozi_core::{MetadataOwnerRef, MetadataValueRef, SourceObjectKind, SourceObjectLocatorRef};
use baozi_import::ResourceLimits;
use common::{TestResult, import_assets, import_bytes};

#[test]
fn repeated_object_names_remain_distinct_source_objects() -> TestResult<()> {
    let report = import_bytes(
        "objects.obj",
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\no same\nf 1 2 3\no same\nf 3 2 1\n",
    )?;
    assert_eq!(report.scene().mesh_count(), 2);
    assert_eq!(report.scene().mesh_instance_count(), 2);
    assert_eq!(
        report
            .scene()
            .meshes()
            .map(|mesh| mesh.name())
            .collect::<Vec<_>>(),
        [Some("same"), Some("same")]
    );
    Ok(())
}

#[test]
fn red_blue_red_stays_ordered_under_one_logical_mesh() -> TestResult<()> {
    let obj = b"mtllib palette.mtl\no shape\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl red\np 1\nusemtl blue\nl 1 2\nusemtl red\nf 1 2 3\n";
    let report = import_assets(
        "materials.obj",
        [
            ("materials.obj", obj.as_slice()),
            (
                "palette.mtl",
                b"newmtl red\nKd 1 0 0\nnewmtl blue\nKd 0 0 1\n".as_slice(),
            ),
        ],
        ResourceLimits::default(),
    )?;
    assert_eq!(report.scene().mesh_count(), 1);
    assert_eq!(report.scene().material_count(), 2);
    let mesh = report.scene().meshes().next().unwrap();
    assert_eq!(
        mesh.primitives()
            .map(|primitive| primitive.authored_material().unwrap().name().unwrap())
            .collect::<Vec<_>>(),
        ["red", "blue", "red"]
    );
    Ok(())
}

#[test]
fn group_memberships_are_metadata_and_do_not_split_geometry() -> TestResult<()> {
    let report = import_bytes("groups.obj", b"o shape\nv 0 0 0\nv 1 0 0\nv 0 1 0\ng front shared\nf 1 2 3\ng back shared\nf 3 2 1\ng\nf 2 1 3\n")?;
    assert_eq!(report.scene().mesh_count(), 1);
    assert_eq!(report.scene().primitive_count(), 1);
    let primitive = report
        .scene()
        .meshes()
        .next()
        .unwrap()
        .primitives()
        .next()
        .unwrap();
    let metadata = report
        .scene()
        .metadata_entries()
        .filter(|entry| entry.owner() == MetadataOwnerRef::Entity(primitive.metadata_owner()))
        .map(|entry| (entry.key(), entry.value()))
        .collect::<Vec<_>>();
    assert!(metadata.contains(&("obj:group0_names", MetadataValueRef::String("front shared"))));
    assert!(metadata.contains(&("obj:group1_names", MetadataValueRef::String("back shared"))));
    assert!(metadata.contains(&("obj:group2_names", MetadataValueRef::String(""))));
    assert!(metadata.contains(&("obj:group2_start", MetadataValueRef::U64(2))));
    Ok(())
}

#[test]
fn alternating_materials_do_not_merge_nonadjacent_surface_partitions() -> TestResult<()> {
    let report = import_assets(
        "ordered.obj",
        [
            ("ordered.obj", b"mtllib palette.mtl\no shape\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl red\nf 1 2 3\nusemtl blue\nf 2 3 1\nusemtl red\nf 3 1 2\n".as_slice()),
            ("palette.mtl", b"newmtl red\nKd 1 0 0\nnewmtl blue\nKd 0 0 1\n".as_slice()),
        ],
        ResourceLimits::default(),
    )?;
    let mesh = report.scene().meshes().next().unwrap();
    assert_eq!(report.scene().mesh_count(), 1);
    assert_eq!(
        mesh.primitives()
            .map(|primitive| primitive.authored_material().unwrap().name().unwrap())
            .collect::<Vec<_>>(),
        ["red", "blue", "red"]
    );
    assert!(
        mesh.primitives()
            .all(|primitive| primitive.face_count() == 1)
    );
    Ok(())
}

#[test]
fn unused_object_declarations_do_not_renumber_source_identity() -> TestResult<()> {
    let report = import_bytes(
        "ordinals.obj",
        b"v 0 0 0\no unused\no same\np 1\no same\np -1\n",
    )?;
    let ordinals = report
        .scene()
        .meshes()
        .map(|mesh| {
            report
                .scene()
                .metadata_entries()
                .find(|entry| {
                    entry.owner() == MetadataOwnerRef::Entity(mesh.metadata_owner())
                        && entry.key() == "obj:ordinal"
                })
                .unwrap()
                .value()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        ordinals,
        [MetadataValueRef::U64(1), MetadataValueRef::U64(2)]
    );
    for (mesh, ordinal) in report.scene().meshes().zip([1, 2]) {
        let source = report
            .scene()
            .source_origin(mesh.metadata_owner())?
            .expect("a source object retains its exact source identity");
        assert!(
            matches!(source.locator(), SourceObjectLocatorRef::Indexed { kind: SourceObjectKind::Mesh, index } if index == ordinal)
        );
        assert_eq!(source.format(), baozi_format_obj::FORMAT_ID);
        let primitive = mesh.primitives().next().unwrap();
        let primitive_source = report
            .scene()
            .source_origin(primitive.metadata_owner())?
            .expect("an object's draw partitions retain its source identity");
        assert_eq!(primitive_source.index(), source.index());
        for attribute in primitive.attributes() {
            assert!(
                report
                    .scene()
                    .source_origin(attribute.metadata_owner())?
                    .is_none()
            );
        }
    }
    assert_eq!(report.scene().mesh_instance_count(), 2);
    for owner in report
        .scene()
        .nodes()
        .map(|node| node.metadata_owner())
        .chain(
            report
                .scene()
                .mesh_instances()
                .map(|instance| instance.metadata_owner()),
        )
    {
        assert!(report.scene().source_origin(owner)?.is_none());
    }
    Ok(())
}
