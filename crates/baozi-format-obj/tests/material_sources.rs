mod common;

use baozi_core::{SourceObjectKind, SourceObjectLocatorRef, TextureRole, Vec3};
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
    Ok(())
}

#[test]
fn local_material_redefinition_drops_old_roles_and_keeps_new_origin() -> TestResult<()> {
    let report = import_assets(
        "model.obj",
        [
            ("model.obj", b"mtllib materials/paint.mtl\nusemtl paint\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".as_slice()),
            ("materials/paint.mtl", b"newmtl paint\nmap_Kd missing.png\nmap_Ks missing.png\nmap_d missing.png\nbump -bm -2 missing.png\n# replacement\nnewmtl paint\nmap_Ks ../textures/shared.png\n".as_slice()),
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
    assert_eq!(source.resource().identity(), "materials/paint.mtl");
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Material,
            index: 7
        }
    );
    assert_eq!(report.diagnostics().len(), 1);
    assert_eq!(
        report.diagnostics()[0].code().as_str(),
        "obj.mtl_duplicate_material"
    );
    let binding = material.bindings().next().unwrap();
    let source = scene.source_origin(binding.metadata_owner())?.unwrap();
    assert_eq!(source.resource().identity(), "materials/paint.mtl");
    assert_eq!(
        source.locator(),
        SourceObjectLocatorRef::Indexed {
            kind: SourceObjectKind::Statement,
            index: 8,
        }
    );
    Ok(())
}

#[test]
fn local_redefinitions_are_resolved_before_library_search() -> TestResult<()> {
    let first = b"newmtl paint\nKd 0.5 0 0\nmap_d discarded.png\nnewmtl paint\nKd 1 0 0\nmap_Kd image.png\n";
    let second = b"newmtl paint\nKd 0 0 0.5\nnewmtl paint\nKd 0 0 1\nmap_Ks image.png\n";
    for (libraries, selected, diffuse, role, line, image) in [
        (
            "first/paint.mtl second/paint.mtl",
            "first/paint.mtl",
            Vec3::new(1.0, 0.0, 0.0),
            TextureRole::Diffuse,
            4,
            b"first-image".as_slice(),
        ),
        (
            "second/paint.mtl first/paint.mtl",
            "second/paint.mtl",
            Vec3::new(0.0, 0.0, 1.0),
            TextureRole::Specular,
            3,
            b"second-image".as_slice(),
        ),
    ] {
        let obj = format!("mtllib {libraries}\nusemtl paint\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");
        let report = import_assets(
            "model.obj",
            [
                ("model.obj", obj.as_bytes()),
                ("first/paint.mtl", first.as_slice()),
                ("second/paint.mtl", second.as_slice()),
                ("first/image.png", b"first-image".as_slice()),
                ("second/image.png", b"second-image".as_slice()),
            ],
            ResourceLimits::default(),
        )?;
        assert!(report.optional_dependency_evidence().is_empty());
        assert_eq!(report.diagnostics().len(), 2);
        assert!(
            report
                .diagnostics()
                .iter()
                .all(|diagnostic| { diagnostic.code().as_str() == "obj.mtl_duplicate_material" })
        );
        let material = report.scene().materials().next().unwrap();
        assert_eq!(material.factors().legacy().unwrap().diffuse(), diffuse);
        assert_eq!(material.binding_count(), 1);
        assert_eq!(material.alpha_mode(), baozi_core::AlphaMode::Opaque);
        let source = report
            .scene()
            .source_origin(material.metadata_owner())?
            .unwrap();
        assert_eq!(source.resource().identity(), selected);
        assert_eq!(
            source.locator(),
            SourceObjectLocatorRef::Indexed {
                kind: SourceObjectKind::Material,
                index: line,
            }
        );
        let binding = material.bindings().next().unwrap();
        assert_eq!(binding.role(), role);
        assert_eq!(binding.texture().image().encoded_bytes(), image);
        let source = report
            .scene()
            .source_origin(binding.metadata_owner())?
            .unwrap();
        assert_eq!(source.resource().identity(), selected);
        assert_eq!(
            source.locator(),
            SourceObjectLocatorRef::Indexed {
                kind: SourceObjectKind::Statement,
                index: line + 2,
            }
        );
    }
    Ok(())
}

#[test]
fn listed_library_search_selects_the_first_match_and_its_texture_origin() -> TestResult<()> {
    let first = b"# first library\nnewmtl paint\nKd 1 0 0\nmap_Kd image.png\n";
    let second = b"newmtl paint\nKd 0 0 1\nmap_Kd image.png\n";
    let no_match = b"newmtl other\nmap_d never-acquired.png\n";
    for (libraries, first_bytes, selected, diffuse, material_line, map_line, image) in [
        (
            "mtllib first/paint.mtl second/paint.mtl",
            first.as_slice(),
            "first/paint.mtl",
            Vec3::new(1.0, 0.0, 0.0),
            2,
            4,
            b"first-image".as_slice(),
        ),
        (
            "mtllib second/paint.mtl first/paint.mtl",
            first.as_slice(),
            "second/paint.mtl",
            Vec3::new(0.0, 0.0, 1.0),
            1,
            3,
            b"second-image".as_slice(),
        ),
        (
            "mtllib first/paint.mtl second/paint.mtl",
            no_match.as_slice(),
            "second/paint.mtl",
            Vec3::new(0.0, 0.0, 1.0),
            1,
            3,
            b"second-image".as_slice(),
        ),
        (
            "mtllib first/paint.mtl\nmtllib second/paint.mtl",
            first.as_slice(),
            "first/paint.mtl",
            Vec3::new(1.0, 0.0, 0.0),
            2,
            4,
            b"first-image".as_slice(),
        ),
    ] {
        let obj = format!("{libraries}\nusemtl paint\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n");
        let report = import_assets(
            "model.obj",
            [
                ("model.obj", obj.as_bytes()),
                ("first/paint.mtl", first_bytes),
                ("second/paint.mtl", second.as_slice()),
                ("first/image.png", b"first-image".as_slice()),
                ("second/image.png", b"second-image".as_slice()),
            ],
            ResourceLimits::default(),
        )?;
        let scene = report.scene();
        assert!(report.diagnostics().is_empty(), "{libraries}");
        assert!(report.optional_dependency_evidence().is_empty());
        assert_eq!(scene.material_count(), 1);
        assert_eq!(scene.image_count(), 1);
        assert_eq!(report.resources().acquired().len(), 4);
        let material = scene.materials().next().unwrap();
        assert_eq!(material.factors().legacy().unwrap().diffuse(), diffuse);
        let source = scene.source_origin(material.metadata_owner())?.unwrap();
        assert_eq!(source.resource().identity(), selected);
        assert_eq!(
            source.locator(),
            SourceObjectLocatorRef::Indexed {
                kind: SourceObjectKind::Material,
                index: material_line,
            }
        );
        assert_eq!(material.binding_count(), 1);
        let binding = material.bindings().next().unwrap();
        assert_eq!(binding.role(), TextureRole::Diffuse);
        assert_eq!(binding.texture().image().encoded_bytes(), image);
        let source = scene.source_origin(binding.metadata_owner())?.unwrap();
        assert_eq!(source.resource().identity(), selected);
        assert_eq!(
            source.locator(),
            SourceObjectLocatorRef::Indexed {
                kind: SourceObjectKind::Statement,
                index: map_line,
            }
        );
        assert_eq!(
            scene.source_origin(binding.texture().metadata_owner())?,
            Some(source)
        );
        assert_eq!(
            scene.source_origin(binding.texture().sampler().metadata_owner())?,
            Some(source)
        );
    }
    Ok(())
}

#[test]
fn repeated_missing_materials_have_one_placeholder_and_diagnostic_per_name() -> TestResult<()> {
    let mut obj = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl unused\n");
    for _ in 0..8 {
        obj.push_str("usemtl missing_red\nf 1 2 3\nusemtl missing_blue\nf 1 2 3\n");
    }
    let report = common::import_bytes("missing.obj", obj.as_bytes())?;
    assert_eq!(report.scene().material_count(), 2);
    assert_eq!(report.scene().primitive_count(), 16);
    assert_eq!(report.diagnostics().len(), 2);
    assert!(
        report
            .diagnostics()
            .iter()
            .all(|diagnostic| diagnostic.code().as_str() == "obj.material_missing")
    );
    assert_eq!(
        report
            .scene()
            .materials()
            .map(|material| material.name())
            .collect::<Vec<_>>(),
        [Some("missing_red"), Some("missing_blue")]
    );
    for material in report.scene().materials() {
        assert!(
            report
                .scene()
                .source_origin(material.metadata_owner())?
                .is_none()
        );
    }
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
