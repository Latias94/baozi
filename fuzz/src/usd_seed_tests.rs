use baozi::{ImportErrorKind, ImportMode};

use crate::support::read_usd;

#[test]
fn implicit_primitives_and_modern_crates_replay_under_usd_limits() {
    let implicit = [
        include_bytes!("../corpus/usd_import/implicit-cube.usda").as_slice(),
        include_bytes!("../corpus/usd_import/implicit-sphere.usda").as_slice(),
        include_bytes!("../corpus/usd_import/implicit-cylinder.usda").as_slice(),
        include_bytes!("../corpus/usd_import/implicit-cylinder_1.usda").as_slice(),
        include_bytes!("../corpus/usd_import/implicit-cone.usda").as_slice(),
        include_bytes!("../corpus/usd_import/implicit-capsule.usda").as_slice(),
        include_bytes!("../corpus/usd_import/implicit-capsule_1.usda").as_slice(),
    ];
    let crates = [
        include_bytes!("../corpus/usd_import/crate-09.usdc").as_slice(),
        include_bytes!("../corpus/usd_import/crate-10.usdc").as_slice(),
    ];
    let relocates = include_bytes!("../corpus/usd_import/crate-11.usdc");
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        for seed in implicit {
            let report = read_usd(seed, mode).unwrap();
            assert_eq!(report.scene.meshes.len(), 1);
            report.scene.validate().unwrap();
        }
        for seed in crates {
            let result = read_usd(seed, mode);
            if mode == ImportMode::Strict {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("animated property")
                );
            } else {
                let report = result.unwrap();
                assert_eq!(report.diagnostics[0].code, "usd.animation_property");
                report.scene.validate().unwrap();
            }
        }
    }
    assert!(read_usd(relocates, ImportMode::Strict).is_err());
    let report = read_usd(relocates, ImportMode::Lenient).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|entry| entry.code == "usd.composition")
    );
}

#[test]
fn layered_usd_seeds_compose_variants_and_bound_cycles_and_expansion() {
    let livrps = include_bytes!("../corpus/usd_import/livrps.bin");
    let sublayer_cycle = include_bytes!("../corpus/usd_import/cyclic-sublayer.bin");
    let reference_cycle = include_bytes!("../corpus/usd_import/cyclic-reference.bin");
    let diamond = include_bytes!("../corpus/usd_import/diamond-expansion.bin");
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        let report = read_usd(livrps, mode).unwrap();
        assert!(report.diagnostics.is_empty());
        assert_eq!(report.loaded_assets().count(), 3);
        assert_eq!(report.scene.meshes.len(), 1);
        assert!(
            report
                .scene
                .nodes
                .iter()
                .any(|node| node.name.as_deref() == Some("Large"))
        );
        report.scene.validate().unwrap();
        for seed in [sublayer_cycle.as_slice(), reference_cycle.as_slice()] {
            let error = read_usd(seed, mode).unwrap_err();
            assert!(error.to_string().contains("cyclic"), "{error}");
        }
        let error = read_usd(diamond, mode).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }),
            "{error}"
        );
    }
}
