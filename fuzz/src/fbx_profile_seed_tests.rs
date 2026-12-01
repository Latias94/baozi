use baozi::ImportMode;

use crate::support::read_fbx;

#[test]
fn uniform_scale_compensation_seed_builds_two_scale_tracks() {
    let seed = include_bytes!("../corpus/fbx_import/rrs-uniform.fbx");
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = read_fbx(seed, mode).unwrap();
        assert!(report.diagnostics.is_empty());
        report.scene.validate().unwrap();
        assert_eq!(report.scene.animations[0].channels.len(), 2);
    }
}

#[test]
fn modern_fbx_profile_seeds_replay_in_both_modes() {
    macro_rules! seeds {
        ($($name:literal),+ $(,)?) => {
            [$(( $name, include_bytes!(concat!("../corpus/fbx_import/", $name)).as_slice() )),+]
        };
    }
    let cases = seeds![
        "shader-arnold.fbx",
        "shader-max.fbx",
        "shader-stingray.fbx",
        "layer-controls.fbx",
        "layer-weight-accumulation.fbx",
        "curve-extrapolation.fbx",
        "curve-weighted.fbx",
    ];
    for (name, data) in cases {
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            let report = read_fbx(data, mode).unwrap_or_else(|error| panic!("{name}: {error}"));
            report.scene.validate().unwrap();
            assert!(
                report.diagnostics.is_empty(),
                "{name}: {:?}",
                report.diagnostics
            );
        }
    }
}

#[test]
fn arnold_seed_replays_unsupported_lobes_and_colored_opacity() {
    let seed = include_bytes!("../corpus/fbx_import/shader-arnold-loss.fbx");
    assert!(read_fbx(seed, ImportMode::Strict).is_err());
    let report = read_fbx(seed, ImportMode::Lenient).unwrap();
    report.scene.validate().unwrap();
    let codes: Vec<_> = report.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(codes, ["fbx.material_lobe", "fbx.material_opacity"]);
}
