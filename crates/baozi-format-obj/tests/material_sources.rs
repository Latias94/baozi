mod common;

use baozi_core::{ProvenanceKindRef, SourceObjectKind, SourceObjectLocatorRef, TextureRole};
use baozi_import::ResourceLimits;
use common::{TestResult, import_assets};

#[test]
fn materials_and_bindings_retain_declaring_mtl_and_exact_statements() -> TestResult<()> {
    let report = import_assets(
        "assets/models/model.obj",
        [
            ("assets/models/model.obj", b"mtllib ../materials/paint.mtl\nusemtl paint\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".as_slice()),
            ("assets/materials/paint.mtl", b"# definition starts after this comment\nnewmtl paint\nmap_Kd ../textures/shared.png\nbump -bm 0.25 ../textures/shared.png\n".as_slice()),
            ("assets/textures/shared.png", b"correct-mtl-relative-image".as_slice()),
            ("assets/models/textures/shared.png", b"incorrect-obj-relative-image".as_slice()),
        ],
        ResourceLimits::default(),
    )?;
    let scene = report.scene();
    let material = scene.materials().next().unwrap();
    let ProvenanceKindRef::Source(source) = scene
        .owner_provenance(material.metadata_owner())?
        .next()
        .unwrap()
        .kind()
    else {
        panic!("material must identify its MTL definition");
    };
    assert_eq!(source.resource().identity(), "assets/materials/paint.mtl");
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Material,
            index: 2
        }
    );
    for (binding, line) in material.bindings().zip([3, 4]) {
        let ProvenanceKindRef::Source(source) = scene
            .owner_provenance(binding.metadata_owner())?
            .next()
            .unwrap()
            .kind()
        else {
            panic!("binding must identify its MTL statement");
        };
        assert_eq!(source.resource().identity(), "assets/materials/paint.mtl");
        assert_eq!(
            source.locator(),
            SourceObjectLocatorRef::Indexed {
                kind: SourceObjectKind::Statement,
                index: line
            }
        );
    }
    let image = scene.images().next().unwrap();
    assert_eq!(image.encoded_bytes(), b"correct-mtl-relative-image");
    let ProvenanceKindRef::Source(source) = scene
        .owner_provenance(image.metadata_owner())?
        .next()
        .unwrap()
        .kind()
    else {
        panic!("image must identify its acquired resource");
    };
    assert_eq!(source.resource().identity(), "assets/textures/shared.png");
    Ok(())
}

#[test]
fn last_material_definition_drops_all_old_roles_and_keeps_the_new_origin() -> TestResult<()> {
    let report = import_assets(
        "model.obj",
        [
            ("model.obj", b"mtllib old/paint.mtl new/paint.mtl\nusemtl paint\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".as_slice()),
            ("old/paint.mtl", b"newmtl paint\nmap_Kd missing.png\nmap_Ks missing.png\nmap_d missing.png\nbump -bm -2 missing.png\n".as_slice()),
            ("new/paint.mtl", b"# replacement\nnewmtl paint\nmap_Ks ../textures/shared.png\n".as_slice()),
            ("textures/shared.png", b"new-specular".as_slice()),
        ],
        ResourceLimits::default(),
    )?;
    let scene = report.scene();
    let material = scene.materials().next().unwrap();
    assert_eq!(material.binding_count(), 1);
    assert_eq!(
        material.bindings().next().unwrap().role(),
        TextureRole::Specular
    );
    assert_eq!(scene.image_count(), 1);
    assert!(report.optional_dependency_evidence().is_empty());
    assert!(
        !scene
            .metadata_entries()
            .any(|entry| matches!(entry.key(), "obj:map_kd" | "obj:map_d" | "obj:bump"))
    );
    let ProvenanceKindRef::Source(source) = scene
        .owner_provenance(material.metadata_owner())?
        .next()
        .unwrap()
        .kind()
    else {
        panic!("replacement must retain its declaring MTL");
    };
    assert_eq!(source.resource().identity(), "new/paint.mtl");
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Material,
            index: 2
        }
    );
    assert_eq!(report.diagnostics().len(), 1);
    assert_eq!(
        report.diagnostics()[0].code().as_str(),
        "obj.mtl_duplicate_material"
    );
    Ok(())
}

#[test]
fn equal_relative_spellings_in_distinct_mtl_origins_do_not_merge_resources() -> TestResult<()> {
    let report = import_assets(
        "model.obj",
        [
            ("model.obj", b"mtllib left/paint.mtl right/paint.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl left\nf 1 2 3\nusemtl right\nf 1 2 3\n".as_slice()),
            ("left/paint.mtl", b"newmtl left\nmap_d image.png\n".as_slice()),
            ("right/paint.mtl", b"newmtl right\nbump image.png\n".as_slice()),
            ("left/image.png", b"equal-bytes-distinct-source-resources".as_slice()),
            ("right/image.png", b"equal-bytes-distinct-source-resources".as_slice()),
        ],
        ResourceLimits::default(),
    )?;
    assert_eq!(report.scene().image_count(), 2);
    let bindings = report
        .scene()
        .materials()
        .map(|material| material.bindings().next().unwrap())
        .collect::<Vec<_>>();
    assert_ne!(
        bindings[0].texture().image().id(),
        bindings[1].texture().image().id()
    );
    for (binding, path) in bindings
        .into_iter()
        .zip(["left/paint.mtl", "right/paint.mtl"])
    {
        let ProvenanceKindRef::Source(source) = report
            .scene()
            .owner_provenance(binding.metadata_owner())?
            .next()
            .unwrap()
            .kind()
        else {
            panic!("binding must retain its declaring origin");
        };
        assert_eq!(source.resource().identity(), path);
    }
    Ok(())
}
