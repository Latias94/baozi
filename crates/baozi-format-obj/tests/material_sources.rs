mod common;

use baozi_core::{SourceObjectKind, SourceObjectLocatorRef, TextureRole};
use baozi_import::{ResourceKind, ResourceLimits};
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
    assert_eq!(material.binding_count(), 2);
    let source = scene
        .source_origin(material.metadata_owner())?
        .expect("material must identify its MTL definition");
    assert_eq!(source.resource().identity(), "assets/materials/paint.mtl");
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Material,
            index: 2
        }
    );
    for (binding, line) in material.bindings().zip([3, 4]) {
        let source = scene
            .source_origin(binding.metadata_owner())?
            .expect("binding must identify its MTL statement");
        assert_eq!(source.resource().identity(), "assets/materials/paint.mtl");
        assert_eq!(
            source.locator(),
            SourceObjectLocatorRef::Indexed {
                kind: SourceObjectKind::Statement,
                index: line
            }
        );
        assert_eq!(
            scene.source_origin(binding.texture().metadata_owner())?,
            Some(source)
        );
        let sampler = binding.texture().sampler();
        assert!(!sampler.is_implicit_default());
        assert_eq!(scene.source_origin(sampler.metadata_owner())?, Some(source));
    }
    let image = scene.images().next().unwrap();
    assert_eq!(image.encoded_bytes(), b"correct-mtl-relative-image");
    assert!(scene.source_origin(image.metadata_owner())?.is_none());
    assert_eq!(scene.image_count(), 1);
    assert!(
        scene
            .source_identities()
            .all(|source| source.resource().identity() != "assets/textures/shared.png")
    );
    let observations = report.resources();
    assert_eq!(observations.acquired().len(), 3);
    let image_resource = observations
        .acquired()
        .iter()
        .find(|resource| resource.identity().value().as_str() == "assets/textures/shared.png")
        .expect("the MTL-relative image must be acquired");
    assert_eq!(image_resource.kind(), ResourceKind::Dependency);
    assert_eq!(
        image_resource.byte_length(),
        image.encoded_bytes().len() as u64
    );
    // SHA-256 of the complete MTL-relative image, retained as an acquisition observation.
    assert_eq!(
        image_resource.content_digest().as_bytes(),
        [
            0x1b, 0xd3, 0xd7, 0x47, 0x18, 0x16, 0x39, 0x03, 0x61, 0x5a, 0xce, 0x97, 0x07, 0xb2,
            0x05, 0x4c, 0xf1, 0xb3, 0xdc, 0x21, 0x69, 0x7c, 0xe9, 0x4f, 0x74, 0xf0, 0xc1, 0xcf,
            0x57, 0x01, 0x2e, 0x42,
        ]
    );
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
    let source = scene
        .source_origin(material.metadata_owner())?
        .expect("replacement must retain its declaring MTL");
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
        let source = report
            .scene()
            .source_origin(binding.metadata_owner())?
            .expect("binding must retain its declaring origin");
        assert_eq!(source.resource().identity(), path);
    }
    Ok(())
}

#[test]
fn an_undefined_material_has_no_invented_definition_origin() -> TestResult<()> {
    let report = common::import_bytes(
        "undefined.obj",
        b"usemtl missing\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )?;
    let scene = report.scene();
    let material = scene.materials().next().unwrap();
    assert_eq!(material.name(), Some("missing"));
    assert_eq!(material.binding_count(), 0);
    assert!(scene.source_origin(material.metadata_owner())?.is_none());
    assert_eq!(report.diagnostics().len(), 1);
    assert_eq!(
        report.diagnostics()[0].code().as_str(),
        "obj.material_missing"
    );
    assert!(scene.source_identities().all(|source| !matches!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Material,
            ..
        }
    )));
    Ok(())
}
