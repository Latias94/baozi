use baozi::{ImportMode, SceneSpace, Vec3};

use crate::{
    motion_import::{read_bvh, read_mjcf, read_urdf},
    support::check_modes,
};

#[test]
fn bvh_seed_keeps_joint_motion_and_recovers_complete_frames() {
    let complete = include_bytes!("../corpus/bvh_import/motion.bvh");
    let truncated = include_bytes!("../corpus/bvh_import/truncated.bvh");
    for input in [complete.as_slice(), truncated] {
        check_modes(input, read_bvh);
    }
    let report = read_bvh(complete, ImportMode::Strict).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.scene.nodes.len(), 3);
    assert_eq!(report.scene.animations[0].duration, 0.25);
    assert_eq!(report.scene.animations[0].channels.len(), 3);
    assert!(read_bvh(truncated, ImportMode::Strict).is_err());
    let report = read_bvh(truncated, ImportMode::Lenient).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.starts_with("bvh."))
    );
    assert_eq!(report.scene.animations[0].duration, 0.125);
}

#[test]
fn urdf_seeds_cover_kinematics_and_nested_assets_in_memory_and_zip() {
    let source = include_bytes!("../corpus/urdf_import/hinge.urdf");
    check_modes(source, read_urdf);
    let report = read_urdf(source, ImportMode::Strict).unwrap();
    assert_eq!(report.scene.meshes.len(), 2);
    assert_eq!(report.scene.space, SceneSpace::BLENDER);
    assert!(
        read_urdf(
            include_bytes!("../corpus/urdf_import/cyclic.urdf"),
            ImportMode::Lenient
        )
        .is_err()
    );
    for data in [
        include_bytes!("../corpus/urdf_import/nested.bundle").as_slice(),
        include_bytes!("../corpus/urdf_import/nested.zip"),
    ] {
        check_modes(data, read_urdf);
        let report = read_urdf(data, ImportMode::Strict).unwrap();
        assert!(
            report
                .loaded_assets()
                .any(|path| path.as_str() == "meshes/triangle.obj")
        );
        assert_eq!(
            report.scene.compute_bounds().unwrap().max,
            Vec3::new(2.0, 2.0, 0.0)
        );
    }
}

#[test]
fn mjcf_seeds_cover_primitives_visuals_includes_and_a_cycle() {
    let source = include_bytes!("../corpus/mjcf_import/arm.mjcf");
    check_modes(source, read_mjcf);
    let report = read_mjcf(source, ImportMode::Strict).unwrap();
    assert_eq!(report.scene.meshes.len(), 2);
    assert_eq!(report.scene.cameras.len(), 1);
    assert_eq!(report.scene.lights.len(), 1);
    assert!(
        read_mjcf(
            include_bytes!("../corpus/mjcf_import/cyclic.bundle"),
            ImportMode::Lenient
        )
        .is_err()
    );
    for data in [
        include_bytes!("../corpus/mjcf_import/included.bundle").as_slice(),
        include_bytes!("../corpus/mjcf_import/included.zip"),
    ] {
        check_modes(data, read_mjcf);
        let report = read_mjcf(data, ImportMode::Strict).unwrap();
        assert!(
            report
                .loaded_assets()
                .any(|path| path.as_str() == "parts/triangle.obj")
        );
        assert_eq!(
            report.scene.compute_bounds().unwrap().max,
            Vec3::new(2.0, 2.0, 0.0)
        );
    }
}

#[test]
fn registry_seeds_disambiguate_xml_even_with_an_extension_hint() {
    use baozi::{Importer, import::ImportErrorKind};

    let importer = Importer::default().with_mode(ImportMode::Strict);
    for (name, data, expected) in [
        (
            "robot.mjcf",
            include_bytes!("../corpus/registry_detection/xml-urdf").as_slice(),
            "urdf",
        ),
        (
            "model.urdf",
            include_bytes!("../corpus/registry_detection/xml-mjcf").as_slice(),
            "mjcf",
        ),
    ] {
        assert_eq!(
            importer.read_bytes(name, &data[10..]).unwrap().format.id,
            expected
        );
    }
    // A complete COLLADA document is required for scene projection. Format selection
    // happens first, so a missing scene is still attributed to the COLLADA importer.
    let data = include_bytes!("../corpus/registry_detection/xml-collada");
    let selected = importer.read_bytes("collada.xml", &data[10..]);
    assert_eq!(
        selected.map_or_else(
            |error| error.format().unwrap().id,
            |report| report.format.id
        ),
        "collada"
    );
    let data = include_bytes!("../corpus/registry_detection/xml-unrelated");
    let error = importer.read_bytes("unknown.xml", &data[10..]).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::UnknownFormat(_)));
}
